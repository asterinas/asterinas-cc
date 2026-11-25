//! Client-local, bounded and asynchronous call metadata persistence.
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender, TrySendError},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{agent_call_log::AgentSends, call_observer::ObservedResponse};

const QUEUE_SIZE: usize = 1024;
const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const CLEANUP_BATCH: usize = 500;
const CLEANUP_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug)]
pub struct CallStart {
    pub id: String,
    pub model: Option<String>,
    pub protocol: String,
    pub stream: bool,
    pub started_at_ms: i64,
}

#[derive(Clone, Debug)]
pub struct CallUpdate {
    pub id: String,
    pub status: String,
    pub finished_at_ms: i64,
    pub duration_ms: i64,
    pub http_status: Option<u16>,
    pub upstream_request_id: Option<String>,
    pub upstream_response_id: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub input_token_source: Option<String>,
    pub output_token_source: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CallRecord {
    pub rate: RateResult,
    pub ttft_ms: Option<i64>,
    pub id: String,
    pub source: Option<String>,
    pub model: Option<String>,
    pub protocol: String,
    pub stream: bool,
    pub started_at_ms: i64,
    pub status: String,
    pub finished_at_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub http_status: Option<u16>,
    pub upstream_request_id: Option<String>,
    pub upstream_response_id: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub input_token_source: Option<String>,
    pub output_token_source: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub proxy_seen: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct RateResult {
    pub tps: Option<f64>,
    pub itl_ms_per_token: Option<f64>,
    pub reason: Option<String>,
    pub first_chunk_estimated: bool,
}

fn calculate_rate(
    status: &str,
    stream: bool,
    output_issue: Option<&str>,
    output_evidence: bool,
    first: Option<i64>,
    last: Option<i64>,
    tokens: Option<i64>,
    reasoning: Option<i64>,
) -> RateResult {
    let unavailable = |reason: &str| RateResult {
        tps: None,
        itl_ms_per_token: None,
        reason: Some(reason.into()),
        first_chunk_estimated: false,
    };
    if !stream {
        return unavailable("not_stream");
    }
    if status != "success" {
        return unavailable("not_success");
    }
    if let Some(reason) = output_issue {
        return unavailable(reason);
    }
    let Some(tokens) = tokens else {
        return unavailable("missing_usage");
    };
    if !output_evidence {
        return unavailable("output_evidence_missing");
    }
    match reasoning {
        None => return unavailable("reasoning_breakdown_missing"),
        Some(0) => {}
        Some(_) => return unavailable("reasoning_unverified"),
    }
    let (Some(first), Some(last)) = (first, last) else {
        return unavailable("missing_output_timing");
    };
    if first < 0 || last <= first {
        return unavailable("insufficient_output_interval");
    }
    if tokens <= 1 {
        return unavailable("insufficient_output_tokens");
    }
    let elapsed = (last - first) as f64;
    RateResult {
        tps: Some((tokens - 1) as f64 * 1000.0 / elapsed),
        itl_ms_per_token: Some(elapsed / (tokens - 1) as f64),
        reason: None,
        first_chunk_estimated: true,
    }
}
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CallFilter {
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub model: Option<String>,
    pub model_exact: Option<bool>,
    pub status: Option<String>,
    pub list_model: Option<String>,
    pub list_query: Option<String>,
    pub stream: Option<bool>,
    pub request_id: Option<String>,
    pub offset: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CallPage {
    pub items: Vec<CallRecord>,
    pub total: u64,
    pub window_total: u64,
    pub window_success: u64,
    pub window_failure: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MetricPercentiles {
    pub samples: u64,
    pub p50: Option<f64>,
    pub p95: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PerformanceBucket {
    pub rate_excluded: std::collections::BTreeMap<String, u64>,
    pub start_ms: i64,
    pub success: u64,
    pub failure: u64,
    pub cancelled: u64,
    pub running: u64,
    pub unknown: u64,
    pub success_rate: Option<f64>,
    pub ttft: MetricPercentiles,
    pub proxy_tps: MetricPercentiles,
    pub proxy_itl: MetricPercentiles,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PerformanceSummary {
    pub rate_excluded: std::collections::BTreeMap<String, u64>,
    pub success: u64,
    pub failure: u64,
    pub cancelled: u64,
    pub running: u64,
    pub unknown: u64,
    pub success_rate: Option<f64>,
    pub ttft: MetricPercentiles,
    pub proxy_tps: MetricPercentiles,
    pub proxy_itl: MetricPercentiles,
    pub buckets: Vec<PerformanceBucket>,
}

fn percentiles(values: &mut [f64]) -> MetricPercentiles {
    values.sort_unstable_by(f64::total_cmp);
    let len = values.len();
    let percentile =
        |numerator: usize| (len > 0).then(|| values[(len * numerator).div_ceil(100) - 1]);
    MetricPercentiles {
        samples: len as u64,
        p50: percentile(50),
        p95: percentile(95),
    }
}
fn success_rate(success: u64, failure: u64) -> Option<f64> {
    (success + failure > 0).then(|| 100.0 * success as f64 / (success + failure) as f64)
}

#[derive(Clone, Debug, Serialize)]
pub struct CollectionStatus {
    pub write_failures: u64,
    pub dropped_events: u64,
}

#[derive(Default)]
struct Counters {
    failures: AtomicU64,
    dropped: AtomicU64,
}

enum Command {
    Start(CallStart, &'static str),
    StartClient(CallStart),
    ProxySeen(String),
    FinishUnseen(String, String, i64),
    RequestMeta(String, Option<String>, bool, i64),
    Cancelled(String, i64),
    Finish(CallUpdate),
    FinishAgent(CallUpdate, Option<i64>, Option<ObservedResponse>, bool),
    OutputObservation(
        String,
        Option<i64>,
        Option<i64>,
        bool,
        Option<i64>,
        Option<String>,
    ),
    Flush(mpsc::Sender<()>),
}

#[derive(Clone)]
pub struct CallLog {
    path: PathBuf,
    tx: SyncSender<Command>,
    counters: Arc<Counters>,
    source_marker: Arc<str>,
    pub(crate) agent_sends: Arc<AgentSends>,
}

fn connect(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| format!("无法打开调用日志数据库: {e}"))?;
    conn.busy_timeout(Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

impl CallLog {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| "无法生成客户端日志采集标识".to_string())?;
        let source_marker: Arc<str> = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            .into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Create with restrictive permissions; existing files retain their permissions.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .mode(0o600)
                .open(&path)
                .map_err(|e| e.to_string())?;
        }
        let conn = connect(&path)?;
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        recover_dead_calls(&conn)?;
        let (tx, rx) = mpsc::sync_channel(QUEUE_SIZE);
        let counters = Arc::new(Counters::default());
        let thread_counters = counters.clone();
        std::thread::Builder::new().name("call-log-writer".into()).spawn(move || {
            let mut next_cleanup = Instant::now();
            loop {
                if Instant::now() >= next_cleanup {
                    let delay = match clean_expired_calls(&conn) {
                        Ok(count) if count == CLEANUP_BATCH => Duration::from_secs(1),
                        Ok(_) => CLEANUP_INTERVAL,
                        Err(_) => {
                            thread_counters.failures.fetch_add(1, Ordering::Relaxed);
                            Duration::from_secs(60)
                        }
                    };
                    next_cleanup = Instant::now() + delay;
                }
                let command = match rx.recv_timeout(next_cleanup.saturating_duration_since(Instant::now())) {
                    Ok(command) => command,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let result = match command {
                    Command::Start(c, source) => conn.execute("INSERT OR IGNORE INTO calls (id,model,protocol,stream,started_at_ms,status,owner_pid,source) VALUES (?1,?2,?3,?4,?5,'running',?6,?7)", params![c.id,c.model,c.protocol,c.stream,c.started_at_ms,std::process::id(),source]).map(|_| ()),
                    Command::StartClient(c) => conn.execute("INSERT OR IGNORE INTO calls (id,model,protocol,stream,started_at_ms,status,owner_pid,proxy_seen,source) VALUES (?1,?2,?3,?4,?5,'running',?6,0,'client_ui')",params![c.id,c.model,c.protocol,c.stream,c.started_at_ms,std::process::id()]).map(|_| ()),
                    Command::ProxySeen(id) => conn.execute("UPDATE calls SET proxy_seen=1 WHERE id=?1",[id]).map(|_| ()),
                    Command::FinishUnseen(id,status,at) => conn.execute("UPDATE calls SET status=?2,finished_at_ms=?3,duration_ms=MAX(0,?3-started_at_ms),error_code=CASE WHEN ?2='failure' THEN 'client_request_failed' ELSE NULL END,error_message=CASE WHEN ?2='failure' THEN '请求未到达本地代理' ELSE NULL END WHERE id=?1 AND proxy_seen=0 AND status='running'",params![id,status,at]).map(|_| ()),
                    Command::Cancelled(id, at) => conn.execute("UPDATE calls SET status='cancelled',finished_at_ms=?2,duration_ms=MAX(0,?2-started_at_ms),error_code=NULL,error_message=NULL WHERE id=?1 AND status!='cancelled'",params![id,at]).map(|_| ()),
                    Command::RequestMeta(id,model,stream,started_at_ms) => conn.execute("UPDATE calls SET model=?2, stream=?3, started_at_ms=MIN(started_at_ms,?4) WHERE id=?1",params![id,model,stream,started_at_ms]).and_then(|n| if n == 1 { Ok(()) } else { Err(rusqlite::Error::QueryReturnedNoRows) }),
                    Command::Finish(c) => conn.execute("UPDATE calls SET status=CASE WHEN status='cancelled' THEN status ELSE ?2 END, finished_at_ms=CASE WHEN status='cancelled' THEN finished_at_ms ELSE ?3 END, duration_ms=CASE WHEN status='cancelled' THEN duration_ms ELSE ?4 END, http_status=?5, input_tokens=?6, output_tokens=?7, error_code=CASE WHEN status='cancelled' THEN NULL ELSE ?8 END, error_message=CASE WHEN status='cancelled' THEN NULL ELSE ?9 END, upstream_request_id=?10, upstream_response_id=?11, input_token_source=?12, output_token_source=?13 WHERE id=?1",params![c.id,c.status,c.finished_at_ms,c.duration_ms,c.http_status,c.input_tokens,c.output_tokens,c.error_code,c.error_message,c.upstream_request_id,c.upstream_response_id,c.input_token_source,c.output_token_source]).and_then(|n| if n == 1 { Ok(()) } else { Err(rusqlite::Error::QueryReturnedNoRows) }),
                    Command::FinishAgent(call, ttft, observation, prior_output) => {
                        let first = observation.as_ref().and_then(|response| response.first_output_ms);
                        let last = observation.as_ref().and_then(|response| response.last_output_ms);
                        let reasoning = observation.as_ref().and_then(|response| response.output_reasoning_tokens);
                        let reliable = observation.as_ref().is_some_and(|response| response.timing_observed);
                        let issue = if prior_output {
                            Some("prior_output_unverified")
                        } else {
                            observation.as_ref().and_then(|response| response.rate_output_issue.as_deref())
                        };
                        conn.execute(
                            "UPDATE calls SET status=?2,finished_at_ms=?3,duration_ms=?4,http_status=?5,input_tokens=?6,output_tokens=?7,error_code=?8,error_message=?9,upstream_request_id=?10,upstream_response_id=?11,input_token_source=?12,output_token_source=?13,ttft_ms=?14,proxy_first_output_ms=?15,proxy_last_output_ms=?16,output_reasoning_tokens=?17,proxy_timing_observed=?18,rate_output_issue=?19 WHERE id=?1",
                            params![call.id,call.status,call.finished_at_ms,call.duration_ms,call.http_status,call.input_tokens,call.output_tokens,call.error_code,call.error_message,call.upstream_request_id,call.upstream_response_id,call.input_token_source,call.output_token_source,ttft,first,last,reasoning,reliable,issue],
                        ).and_then(|n| if n == 1 { Ok(()) } else { Err(rusqlite::Error::QueryReturnedNoRows) })
                    },
                    Command::OutputObservation(id,first,last,complete,reasoning,issue) => conn.execute("UPDATE calls SET proxy_first_output_ms=?2, ttft_ms=?2, proxy_last_output_ms=?3, proxy_timing_observed=?4, output_reasoning_tokens=?5, rate_output_issue=?6 WHERE id=?1",params![id,first,last,complete,reasoning,issue]).and_then(|n| if n == 1 { Ok(()) } else { Err(rusqlite::Error::QueryReturnedNoRows) }),
                    Command::Flush(done) => { let _ = done.send(()); Ok(()) },
                };
                if result.is_err() { thread_counters.failures.fetch_add(1, Ordering::Relaxed); }
            }
        }).map_err(|e| e.to_string())?;
        Ok(Self {
            path,
            tx,
            counters,
            source_marker,
            agent_sends: Arc::new(AgentSends::default()),
        })
    }
    pub fn allocate_call_id() -> Result<String, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "无法生成调用标识".to_string())?;
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
    /// Marks requests from this desktop process. Stripped before upstream forwarding.
    pub fn source_marker(&self) -> &str {
        &self.source_marker
    }
    pub(crate) fn agent_source_marker(&self) -> String {
        format!("agent:{}", self.source_marker())
    }

    pub(crate) fn is_agent_source(&self, source: &str) -> bool {
        source.strip_prefix("agent:") == Some(self.source_marker())
    }

    pub(crate) fn finish_agent_round(
        &self,
        call: CallUpdate,
        ttft_ms: Option<i64>,
        observation: Option<ObservedResponse>,
        prior_output: bool,
    ) -> Result<(), String> {
        self.enqueue(Command::FinishAgent(
            call,
            ttft_ms,
            observation,
            prior_output,
        ))
    }
    fn enqueue(&self, event: Command) -> Result<(), String> {
        self.tx.try_send(event).map_err(|e| {
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            match e {
                TrySendError::Full(_) => "日志采集队列已满",
                TrySendError::Disconnected(_) => "日志写入线程已停止",
            }
            .to_string()
        })
    }
    pub fn start(&self, call: CallStart) -> Result<(), String> {
        self.enqueue(Command::Start(call, "client_ui"))
    }
    pub(crate) fn start_external(&self, call: CallStart) -> Result<(), String> {
        self.enqueue(Command::Start(call, "external_proxy"))
    }
    pub fn start_client(&self, call: CallStart) -> Result<(), String> {
        self.enqueue(Command::StartClient(call))
    }
    pub fn mark_proxy_seen(&self, id: String) -> Result<(), String> {
        self.enqueue(Command::ProxySeen(id))
    }
    pub fn finish_unseen(&self, id: String, status: &str) -> Result<(), String> {
        if !matches!(status, "success" | "failure" | "cancelled" | "unknown") {
            return Err("无效的请求状态".into());
        }
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis()
            .min(i64::MAX as u128) as i64;
        self.enqueue(Command::FinishUnseen(id, status.to_string(), at))
    }
    pub fn set_request(
        &self,
        id: String,
        model: Option<String>,
        stream: bool,
        started_at_ms: i64,
    ) -> Result<(), String> {
        self.enqueue(Command::RequestMeta(id, model, stream, started_at_ms))
    }
    pub fn mark_cancelled(&self, id: String) -> Result<(), String> {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis()
            .min(i64::MAX as u128) as i64;
        self.enqueue(Command::Cancelled(id, at))
    }
    pub fn finish(&self, call: CallUpdate) -> Result<(), String> {
        self.enqueue(Command::Finish(call))
    }
    pub fn set_output_observation(
        &self,
        id: String,
        first: Option<i64>,
        last: Option<i64>,
        complete: bool,
        reasoning: Option<i64>,
        issue: Option<String>,
    ) -> Result<(), String> {
        self.enqueue(Command::OutputObservation(
            id, first, last, complete, reasoning, issue,
        ))
    }
    pub fn flush(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .try_send(Command::Flush(tx))
            .map_err(|_| "日志写入队列繁忙或线程已停止".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "等待日志写入超时".to_string())
    }
    pub fn status(&self) -> CollectionStatus {
        CollectionStatus {
            write_failures: self.counters.failures.load(Ordering::Relaxed),
            dropped_events: self.counters.dropped.load(Ordering::Relaxed),
        }
    }
    pub fn get(&self, id: &str) -> Result<Option<CallRecord>, String> {
        let conn = connect(&self.path)?;
        conn.query_row(
            &format!("SELECT {COLUMNS} FROM calls WHERE id=?1"),
            [id],
            read_row,
        )
        .optional()
        .map_err(|e| e.to_string())
    }
    /// Local proxy observations; list-only filters intentionally do not affect this summary.
    pub fn performance(
        &self,
        filter: &CallFilter,
        bucket_ms: i64,
    ) -> Result<PerformanceSummary, String> {
        let conn = connect(&self.path)?;
        let mut predicates = Vec::new();
        let mut values = Vec::<Value>::new();
        if let Some(v) = filter.from_ms {
            predicates.push("started_at_ms >= ?");
            values.push(v.into());
        }
        if let Some(v) = filter.to_ms {
            predicates.push("started_at_ms < ?");
            values.push(v.into());
        }
        if let Some(v) = filter.model.as_deref().filter(|v| !v.is_empty()) {
            predicates.push(if filter.model_exact == Some(true) {
                "model = ?"
            } else {
                "instr(coalesce(model,''), ?) > 0"
            });
            values.push(v.to_owned().into());
        }
        if let Some(v) = filter.stream {
            predicates.push("stream = ?");
            values.push((v as i64).into());
        }
        let clause = if predicates.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", predicates.join(" AND "))
        };
        let mut statement = conn
            .prepare(&format!("SELECT {COLUMNS} FROM calls{clause}"))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(params_from_iter(values.iter()), read_row)
            .map_err(|e| e.to_string())?;
        let width = bucket_ms.clamp(60_000, 7 * 24 * 60 * 60 * 1000);
        let mut buckets = std::collections::BTreeMap::<
            i64,
            (PerformanceBucket, Vec<f64>, Vec<f64>, Vec<f64>),
        >::new();
        let mut all_times = Vec::new();
        let mut all_tps = Vec::new();
        let mut all_itl = Vec::new();
        let mut result = PerformanceSummary::default();
        for row in rows {
            let row = row.map_err(|e| e.to_string())?;
            let key = row.started_at_ms.div_euclid(width) * width;
            let (bucket, times, tps, itl) = buckets.entry(key).or_insert_with(|| {
                (
                    PerformanceBucket {
                        start_ms: key,
                        ..Default::default()
                    },
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                )
            });
            match row.status.as_str() {
                "success" => {
                    result.success += 1;
                    bucket.success += 1;
                }
                "failure" => {
                    result.failure += 1;
                    bucket.failure += 1;
                }
                "interrupted" if row.error_code.as_deref() != Some("process_stopped") => {
                    result.failure += 1;
                    bucket.failure += 1;
                }
                "cancelled" => {
                    result.cancelled += 1;
                    bucket.cancelled += 1;
                }
                "running" => {
                    result.running += 1;
                    bucket.running += 1;
                }
                _ => {
                    result.unknown += 1;
                    bucket.unknown += 1;
                }
            }
            let rate = row.rate;
            if let Some(reason) = &rate.reason {
                *result.rate_excluded.entry(reason.clone()).or_default() += 1;
                *bucket.rate_excluded.entry(reason.clone()).or_default() += 1;
            }
            if row.status == "success" && row.stream {
                if let Some(value) = row.ttft_ms {
                    all_times.push(value as f64);
                    times.push(value as f64);
                }
                if let (Some(speed), Some(latency)) = (rate.tps, rate.itl_ms_per_token) {
                    all_tps.push(speed);
                    tps.push(speed);
                    all_itl.push(latency);
                    itl.push(latency);
                }
            }
        }
        result.success_rate = success_rate(result.success, result.failure);
        result.ttft = percentiles(&mut all_times);
        result.proxy_tps = percentiles(&mut all_tps);
        result.proxy_itl = percentiles(&mut all_itl);
        result.buckets = buckets
            .into_values()
            .map(|(mut bucket, mut times, mut tps, mut itl)| {
                bucket.success_rate = success_rate(bucket.success, bucket.failure);
                bucket.ttft = percentiles(&mut times);
                bucket.proxy_tps = percentiles(&mut tps);
                bucket.proxy_itl = percentiles(&mut itl);
                bucket
            })
            .collect();
        Ok(result)
    }

    pub fn list_models(&self) -> Result<Vec<String>, String> {
        let conn = connect(&self.path)?;
        let mut stmt = conn.prepare("SELECT DISTINCT model FROM calls WHERE model IS NOT NULL AND model != '' ORDER BY model").map_err(|e| e.to_string())?;
        let result = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(result)
    }

    pub fn list(&self, filter: &CallFilter) -> Result<CallPage, String> {
        let conn = connect(&self.path)?;
        let mut predicates = Vec::new();
        let mut values = Vec::<Value>::new();
        if let Some(v) = filter.from_ms {
            predicates.push("started_at_ms >= ?");
            values.push(v.into());
        }
        if let Some(v) = filter.to_ms {
            predicates.push("started_at_ms < ?");
            values.push(v.into());
        }
        if let Some(v) = filter.model.as_deref().filter(|v| !v.is_empty()) {
            predicates.push(if filter.model_exact == Some(true) {
                "model = ?"
            } else {
                "instr(coalesce(model,''), ?) > 0"
            });
            values.push(v.to_owned().into());
        }
        if let Some(v) = filter.stream {
            predicates.push("stream = ?");
            values.push((v as i64).into());
        }
        let window_clause = if predicates.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", predicates.join(" AND "))
        };
        let (window_total, window_success, window_failure) = conn.query_row(
            &format!("SELECT COUNT(*), COUNT(CASE WHEN status='success' THEN 1 END), COUNT(CASE WHEN status='failure' OR (status='interrupted' AND COALESCE(error_code,'')!='process_stopped') THEN 1 END) FROM calls{window_clause}"),
            params_from_iter(values.iter()),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).map_err(|e| e.to_string())?;
        if let Some(v) = filter.list_model.as_deref().filter(|v| !v.is_empty()) {
            predicates.push("instr(coalesce(model,''), ?) > 0");
            values.push(v.to_owned().into());
        }
        if let Some(v) = filter.list_query.as_deref().filter(|v| !v.is_empty()) {
            predicates.push("(instr(id, ?) > 0 OR instr(coalesce(model,''), ?) > 0)");
            values.push(v.to_owned().into());
            values.push(v.to_owned().into());
        }
        if let Some(v) = filter.status.as_deref().filter(|v| !v.is_empty()) {
            if v == "failure" {
                predicates.push("(status='failure' OR (status='interrupted' AND COALESCE(error_code,'')!='process_stopped'))");
            } else {
                predicates.push("status = ?");
                values.push(v.to_owned().into());
            }
        }
        if let Some(v) = filter.request_id.as_deref().filter(|v| !v.is_empty()) {
            predicates.push("instr(id, ?) > 0");
            values.push(v.to_owned().into());
        }
        let clause = if predicates.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", predicates.join(" AND "))
        };
        let total = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM calls{clause}"),
                params_from_iter(values.iter()),
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        values.push(i64::from(filter.limit.unwrap_or(20).clamp(1, 100)).into());
        values.push(i64::from(filter.offset.unwrap_or(0)).into());
        let sql = format!(
            "SELECT {COLUMNS} FROM calls{clause} ORDER BY started_at_ms DESC, id DESC LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let items = stmt
            .query_map(params_from_iter(values.iter()), read_row)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(CallPage {
            items,
            total,
            window_total,
            window_success,
            window_failure,
        })
    }
}
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS calls (
    id TEXT PRIMARY KEY NOT NULL, model TEXT, protocol TEXT NOT NULL, stream INTEGER NOT NULL,
    started_at_ms INTEGER NOT NULL, status TEXT NOT NULL, finished_at_ms INTEGER,
    duration_ms INTEGER, http_status INTEGER, input_tokens INTEGER, output_tokens INTEGER,
    error_code TEXT, error_message TEXT, owner_pid INTEGER, upstream_request_id TEXT,
    upstream_response_id TEXT, proxy_seen INTEGER NOT NULL DEFAULT 1, source TEXT,
    input_token_source TEXT, output_token_source TEXT,
    proxy_first_output_ms INTEGER, proxy_last_output_ms INTEGER, output_reasoning_tokens INTEGER,
    proxy_timing_observed INTEGER, rate_output_issue TEXT, ttft_ms INTEGER
);
CREATE INDEX IF NOT EXISTS request_time_idx ON calls(started_at_ms DESC);
CREATE INDEX IF NOT EXISTS request_model_time_idx ON calls(model, started_at_ms DESC);
CREATE INDEX IF NOT EXISTS request_status_time_idx ON calls(status, started_at_ms DESC);
";

const COLUMNS: &str = "id,model,protocol,stream,started_at_ms,status,finished_at_ms,duration_ms,http_status,input_tokens,output_tokens,error_code,error_message,upstream_request_id,upstream_response_id,source,input_token_source,output_token_source,proxy_first_output_ms,proxy_last_output_ms,output_reasoning_tokens,proxy_timing_observed,rate_output_issue,proxy_seen,owner_pid,ttft_ms";

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CallRecord> {
    let status: String = row.get(5)?;
    let stream: bool = row.get(3)?;
    let first: Option<i64> = row.get(18)?;
    let issue: Option<String> = row.get(22)?;
    let rate = calculate_rate(
        &status,
        stream,
        issue.as_deref(),
        row.get::<_, Option<bool>>(21)?.unwrap_or(false),
        first,
        row.get(19)?,
        row.get(10)?,
        row.get(20)?,
    );
    Ok(CallRecord {
        rate,
        ttft_ms: row
            .get::<_, Option<i64>>(25)?
            .filter(|value| stream && *value >= 0),
        id: row.get(0)?,
        source: row.get(15)?,
        model: row.get(1)?,
        protocol: row.get(2)?,
        stream,
        started_at_ms: row.get(4)?,
        status,
        finished_at_ms: row.get(6)?,
        duration_ms: row.get(7)?,
        http_status: row.get(8)?,
        input_tokens: row.get(9)?,
        output_tokens: row.get(10)?,
        input_token_source: row.get(16)?,
        output_token_source: row.get(17)?,
        error_code: row.get(11)?,
        error_message: row.get(12)?,
        upstream_request_id: row.get(13)?,
        upstream_response_id: row.get(14)?,
        proxy_seen: row.get(23)?,
    })
}

// Delete only a bounded batch on the writer thread, keeping the proxy independent of SQLite.
fn clean_expired_calls(conn: &Connection) -> Result<usize, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis()
        .min(i64::MAX as u128) as i64;
    conn.execute(
        "DELETE FROM calls WHERE rowid IN (SELECT rowid FROM calls WHERE status != 'running' AND COALESCE(finished_at_ms, started_at_ms) < ?1 ORDER BY COALESCE(finished_at_ms, started_at_ms) LIMIT ?2)",
        params![now.saturating_sub(RETENTION_MS), CLEANUP_BATCH as i64],
    ).map_err(|e| e.to_string())
}

/// Recover only owners proven dead; a PID belonging to a live process is left untouched.
fn recover_dead_calls(conn: &Connection) -> Result<(), String> {
    let owners = {
        let mut statement = conn.prepare("SELECT DISTINCT owner_pid FROM calls WHERE status='running' AND owner_pid IS NOT NULL").map_err(|e|e.to_string())?;
        let rows = statement
            .query_map([], |r| r.get::<_, u32>(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    for pid in owners {
        if process_is_definitely_dead(pid) {
            conn.execute("UPDATE calls SET status='interrupted',error_code='process_stopped',error_message='客户端进程结束，结果未知' WHERE status='running' AND owner_pid=?1",[pid]).map_err(|e|e.to_string())?;
        }
    }
    Ok(())
}
#[cfg(unix)]
fn process_is_definitely_dead(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    // kill(pid, 0) queries process existence; it does not send a signal.
    unsafe {
        libc::kill(pid as i32, 0) == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    }
}
#[cfg(windows)]
fn process_is_definitely_dead(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE},
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() == ERROR_INVALID_PARAMETER;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        ok != 0 && code != STILL_ACTIVE as u32
    }
}
#[cfg(not(any(unix, windows)))]
fn process_is_definitely_dead(_: u32) -> bool {
    false
}
