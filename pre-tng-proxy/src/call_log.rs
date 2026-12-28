//! Client-local call metadata persistence with a single background writer.
use jiff::ZonedDateTime;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, hash_map::Entry},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::call_observer::ObservedResponse;
use tokio::sync::oneshot;

const NEW_RECORD_QUEUE_LIMIT: usize = 1024;
pub const DEFAULT_RETENTION_DAYS: u32 = 30;
pub const MIN_RETENTION_DAYS: u32 = 7;
/// Upper bound for the saved retention; far beyond realistic use but still bounded.
pub const MAX_RETENTION_DAYS: u32 = 3650;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const CLEANUP_BATCH: usize = 500;
const ESTIMATED_FIRST_CHUNK_TOKENS: i64 = 1;
const OUTPUT_USAGE_UNAVAILABLE: &str = "output_usage_unavailable";
const OUTPUT_INTERVAL_UNAVAILABLE: &str = "output_interval_unavailable";
const OUTPUT_BEFORE_RETRY: &str = "output_before_retry";

#[derive(Clone, Debug)]
pub struct CallStart {
    pub model: Option<String>,
    pub api_path: String,
    pub stream: bool,
    pub started_at_ms: i64,
}

#[derive(Clone, Debug)]
pub struct CallUpdate {
    pub id: String,
    pub status: String,
    pub finished_at_ms: i64,
    pub http_status: Option<u16>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub observation: CallObservation,
}

/// Monotonic offsets used for TTFT and for estimating the output rate.
#[derive(Clone, Debug, Default)]
pub struct CallObservation {
    /// Offset from the first attempt, including retry waits when applicable.
    pub first_content_ms: Option<i64>,
    pub first_output_ms: Option<i64>,
    pub last_output_ms: Option<i64>,
}

impl From<&ObservedResponse> for CallObservation {
    fn from(response: &ObservedResponse) -> Self {
        Self {
            first_content_ms: response.first_output_ms,
            first_output_ms: response.first_output_ms,
            last_output_ms: response.last_output_ms,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CallRecord {
    pub rate: RateResult,
    pub ttft_ms: Option<i64>,
    pub id: String,
    pub source: Option<String>,
    pub model: Option<String>,
    pub api_path: String,
    pub stream: bool,
    pub started_at_ms: i64,
    pub status: String,
    pub finished_at_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub http_status: Option<u16>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RateResult {
    pub tps: Option<f64>,
    pub itl_ms_per_token: Option<f64>,
    pub reason: Option<String>,
    pub first_chunk_estimated: bool,
}

fn rate_inputs(
    first: Option<i64>,
    last: Option<i64>,
    tokens: Option<i64>,
) -> Result<(f64, f64), &'static str> {
    let tokens = tokens
        .filter(|&tokens| tokens > ESTIMATED_FIRST_CHUNK_TOKENS)
        .ok_or(OUTPUT_USAGE_UNAVAILABLE)?;
    let (Some(first), Some(last)) = (first, last) else {
        return Err(OUTPUT_INTERVAL_UNAVAILABLE);
    };
    if first < 0 || last <= first {
        return Err(OUTPUT_INTERVAL_UNAVAILABLE);
    }
    Ok((
        (last - first) as f64,
        (tokens - ESTIMATED_FIRST_CHUNK_TOKENS) as f64,
    ))
}

fn read_rate(
    stream: bool,
    status: &str,
    first: Option<i64>,
    last: Option<i64>,
    tokens: Option<i64>,
    output_before_retry: bool,
) -> RateResult {
    let inputs = if !stream {
        Err("not_stream")
    } else if status != "success" {
        Err("not_success")
    } else if output_before_retry {
        Err(OUTPUT_BEFORE_RETRY)
    } else {
        rate_inputs(first, last, tokens)
    };
    match inputs {
        Ok((elapsed, tokens)) => RateResult {
            tps: Some(tokens * 1000.0 / elapsed),
            itl_ms_per_token: Some(elapsed / tokens),
            reason: None,
            first_chunk_estimated: true,
        },
        Err(reason) => RateResult {
            tps: None,
            itl_ms_per_token: None,
            reason: Some(reason.into()),
            first_chunk_estimated: false,
        },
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
    queued: AtomicUsize,
}

enum Command {
    Reserve(
        CallStart,
        &'static str,
        mpsc::Sender<Result<String, String>>,
    ),
    Cancelled(String, i64),
    Finish(CallUpdate, bool),
    SetRetentionDays(Option<u32>, mpsc::Sender<()>),
    Flush(mpsc::Sender<()>),
}

#[derive(Clone)]
pub struct CallLog {
    path: PathBuf,
    tx: mpsc::Sender<Command>,
    counters: Arc<Counters>,
    source_marker: Arc<str>,
    pub(crate) client_sends: Arc<SendTokens<TrackedSend>>,
}

pub(crate) struct TrackedSend {
    pub(crate) started: oneshot::Sender<String>,
    pub(crate) agent_call: Option<(AgentCall, usize)>,
}

/// One model turn, shared by its initial request and automatic retries.
#[derive(Clone, Default)]
pub struct AgentCall(Arc<Mutex<AgentCallState>>);

#[derive(Default)]
struct AgentCallState {
    record: Option<AgentCallRecord>,
    last_send: usize,
    ended: bool,
    ended_without_proxy_ms: Option<i64>,
    /// The round was cancelled while its row id was still being reserved.
    cancelled_before_id: bool,
}

struct AgentCallRecord {
    /// Row id; `None` only while the first attempt reserves it outside the lock.
    id: Option<String>,
    started: Instant,
    attempts: Vec<AgentAttemptResult>,
}

struct AgentAttemptResult {
    send: usize,
    started_after_ms: i64,
    update: Option<CallUpdate>,
}

impl AgentCall {
    fn expect_send(&self) -> usize {
        let mut state = self.0.lock().unwrap();
        state.last_send += 1;
        state.last_send
    }

    pub fn is_ended(&self) -> bool {
        self.0.lock().unwrap().ended
    }

    pub(crate) fn begin_attempt(
        &self,
        log: &CallLog,
        call: CallStart,
        received_at: Instant,
        send: usize,
    ) -> Result<(String, AgentAttempt), String> {
        // Phase 1: claim the attempt slot under the lock, and note whether the row still
        // needs an id. Reserving here would block the proxy's finish path on SQLite.
        let (index, needs_reserve) = {
            let mut state = self.0.lock().unwrap();
            if state.ended {
                return Err("Agent 模型调用已结束".into());
            }
            if state.record.is_none() {
                state.record = Some(AgentCallRecord {
                    id: None,
                    started: received_at,
                    attempts: Vec::new(),
                });
            }
            let record = state.record.as_mut().unwrap();
            let index = record.attempts.len();
            let started_after_ms = received_at
                .saturating_duration_since(record.started)
                .as_millis()
                .min(i64::MAX as u128) as i64;
            record.attempts.push(AgentAttemptResult {
                send,
                started_after_ms,
                update: None,
            });
            (index, record.id.is_none())
        };

        // Phase 2: reserve the row with the lock released.
        let reserved = if needs_reserve {
            Some(log.reserve_client(call)?)
        } else {
            None
        };

        // Phase 3: publish the id, or release it if the round already settled.
        let mut state = self.0.lock().unwrap();
        if state.record.is_none() {
            drop(state);
            if let Some(id) = reserved {
                // The round settled while reserving; keep the row from staying running.
                let _ = log.mark_cancelled(id);
            }
            return Err("Agent 模型调用已结束".into());
        }
        if let Some(id) = reserved {
            if state.cancelled_before_id {
                let _ = log.mark_cancelled(id.clone());
            }
            state.record.as_mut().unwrap().id = Some(id);
        }
        let id = state
            .record
            .as_ref()
            .and_then(|record| record.id.clone())
            .expect("record id is published before it is returned");
        state.finish_if_ready(log);
        Ok((
            id,
            AgentAttempt {
                call: self.clone(),
                index,
            },
        ))
    }

    pub fn end(&self, log: &CallLog, cancelled: bool) {
        let mut state = self.0.lock().unwrap();
        if state.ended {
            return;
        }
        state.ended = true;
        let last_send = state.last_send;
        let record_id = state.record.as_ref().and_then(|record| record.id.clone());
        let last_send_reached_proxy = state.record.as_ref().is_some_and(|record| {
            record
                .attempts
                .iter()
                .any(|attempt| attempt.send == last_send)
        });
        if state.record.is_some() {
            if cancelled {
                match record_id {
                    Some(id) => {
                        let _ = log.mark_cancelled(id);
                    }
                    // The id is still being reserved; mark it once it lands.
                    None => state.cancelled_before_id = true,
                }
            } else if !last_send_reached_proxy {
                // The last retry can fail without reaching the proxy.
                state.ended_without_proxy_ms = current_epoch_ms().ok();
            }
        }
        state.finish_if_ready(log);
    }
}

pub(crate) struct AgentAttempt {
    call: AgentCall,
    index: usize,
}

impl AgentAttempt {
    pub(crate) fn finish(self, log: &CallLog, update: CallUpdate) {
        let mut state = self.call.0.lock().unwrap();
        if let Some(record) = &mut state.record {
            record.attempts[self.index].update = Some(update);
            state.finish_if_ready(log);
        }
    }
}

impl AgentCallState {
    fn finish_if_ready(&mut self, log: &CallLog) {
        let Some(record) = self.record.as_ref() else {
            return;
        };
        // Wait for the first attempt to publish its row id before settling the round.
        if record.id.is_none()
            || !self.ended
            || record
                .attempts
                .iter()
                .any(|attempt| attempt.update.is_none())
        {
            return;
        }

        let mut record = self.record.take().unwrap();
        record.attempts.sort_unstable_by_key(|attempt| attempt.send);
        let last = record.attempts.pop().unwrap();
        let earlier_content = record
            .attempts
            .into_iter()
            .filter_map(|attempt| {
                let elapsed = attempt.update?.observation.first_content_ms?;
                Some(attempt.started_after_ms.saturating_add(elapsed))
            })
            .min();

        let mut update = last.update.unwrap();
        if let Some(ended_at) = self.ended_without_proxy_ms {
            update.finished_at_ms = update.finished_at_ms.max(ended_at);
        }
        let final_content = update
            .observation
            .first_content_ms
            .map(|elapsed| last.started_after_ms.saturating_add(elapsed));
        update.observation.first_content_ms =
            earlier_content.into_iter().chain(final_content).min();
        // Only the final attempt supplies usage and rate timestamps.
        let _ = log.enqueue(Command::Finish(update, earlier_content.is_some()));
    }
}

/// Identifies one UI request so an explicit stop can update its proxy record.
pub struct ClientSend {
    log: CallLog,
    token: String,
    started: Option<oneshot::Receiver<String>>,
}

impl ClientSend {
    pub fn token(&self) -> &str {
        &self.token
    }

    pub async fn cancel(mut self) {
        let started = self.started.take().unwrap();
        if self.log.client_sends.release(&self.token)
            && let Ok(id) = started.await
        {
            let _ = self.log.mark_cancelled(id);
        }
    }
}

impl Drop for ClientSend {
    fn drop(&mut self) {
        if self.started.is_some() {
            self.log.client_sends.release(&self.token);
        }
    }
}

// Keep claimed tokens occupied until their sender settles, preventing late reuse.
pub(crate) struct SendTokens<T>(Mutex<HashMap<String, Option<T>>>);

impl<T> Default for SendTokens<T> {
    fn default() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
}

impl<T> SendTokens<T> {
    pub(crate) fn register(&self, value: T) -> Option<String> {
        self.register_with(value, CallLog::allocate_send_token)
    }

    fn register_with(
        &self,
        value: T,
        mut next_token: impl FnMut() -> Result<String, String>,
    ) -> Option<String> {
        let mut tokens = self.0.lock().unwrap();
        for _ in 0..4 {
            let token = next_token().ok()?;
            if let Entry::Vacant(entry) = tokens.entry(token.clone()) {
                entry.insert(Some(value));
                return Some(token);
            }
        }
        None
    }

    pub(crate) fn claim(&self, token: &str) -> Option<T> {
        self.0.lock().unwrap().get_mut(token)?.take()
    }

    pub(crate) fn release(&self, token: &str) -> bool {
        matches!(self.0.lock().unwrap().remove(token), Some(None))
    }
}

#[cfg(test)]
mod send_token_tests {
    use super::SendTokens;

    #[test]
    fn collision_does_not_replace_an_unsettled_token() {
        let tokens = SendTokens::default();
        assert_eq!(
            tokens.register_with(1, || Ok("first".into())).as_deref(),
            Some("first")
        );
        assert_eq!(tokens.claim("first"), Some(1));
        let mut candidates = ["first", "second"].into_iter();
        assert_eq!(
            tokens
                .register_with(2, || Ok(candidates.next().unwrap().into()))
                .as_deref(),
            Some("second")
        );
        assert_eq!(tokens.claim("first"), None);
        assert_eq!(tokens.claim("second"), Some(2));
        assert!(tokens.release("first"));
    }
}

#[cfg(test)]
mod retention_bounds_tests {
    use super::{MAX_RETENTION_DAYS, MIN_RETENTION_DAYS, validate_retention_days};

    #[test]
    fn retention_days_must_stay_within_the_supported_range() {
        assert!(validate_retention_days(MIN_RETENTION_DAYS - 1).is_err());
        assert!(validate_retention_days(MIN_RETENTION_DAYS).is_ok());
        assert!(validate_retention_days(MAX_RETENTION_DAYS).is_ok());
        assert!(validate_retention_days(MAX_RETENTION_DAYS + 1).is_err());
    }
}

#[cfg(test)]
mod agent_call_tests {
    use super::{
        AgentAttemptResult, AgentCall, AgentCallRecord, Arc, CallLog, CallObservation, CallUpdate,
        Command, Counters, Duration, Instant, RecvTimeoutError, SendTokens, mpsc,
    };

    fn test_log() -> (CallLog, mpsc::Receiver<Command>) {
        let (tx, commands) = mpsc::channel();
        (
            CallLog {
                path: Default::default(),
                tx,
                counters: Arc::new(Counters::default()),
                source_marker: Arc::from("test"),
                client_sends: Arc::new(SendTokens::default()),
            },
            commands,
        )
    }

    fn finished_update(id: &str) -> CallUpdate {
        CallUpdate {
            id: id.to_string(),
            status: "success".into(),
            finished_at_ms: 1,
            http_status: Some(200),
            input_tokens: None,
            output_tokens: None,
            error_code: None,
            error_message: None,
            observation: CallObservation::default(),
        }
    }

    #[test]
    fn ended_round_without_a_row_id_does_not_settle() {
        let (log, commands) = test_log();
        let call = AgentCall::default();
        let mut state = call.0.lock().unwrap();
        state.record = Some(AgentCallRecord {
            id: None,
            started: Instant::now(),
            attempts: vec![AgentAttemptResult {
                send: 1,
                started_after_ms: 0,
                update: Some(finished_update("1")),
            }],
        });
        state.last_send = 1;
        state.ended = true;
        state.finish_if_ready(&log);
        assert!(matches!(
            commands.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Timeout)
        ));

        // Publishing the id lets the round settle on the next pass.
        state.record.as_mut().unwrap().id = Some("1".into());
        state.finish_if_ready(&log);
        drop(state);
        assert!(matches!(
            commands.recv_timeout(Duration::from_secs(1)).unwrap(),
            Command::Finish(_, false)
        ));
    }

    #[test]
    fn cancelling_before_the_row_id_lands_defers_the_mark() {
        let (log, commands) = test_log();
        let call = AgentCall::default();
        {
            let mut state = call.0.lock().unwrap();
            state.record = Some(AgentCallRecord {
                id: None,
                started: Instant::now(),
                attempts: vec![AgentAttemptResult {
                    send: 1,
                    started_after_ms: 0,
                    update: None,
                }],
            });
            state.last_send = 1;
        }
        call.end(&log, true);
        assert!(call.0.lock().unwrap().cancelled_before_id);
        assert!(matches!(
            commands.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Timeout)
        ));
    }
}

fn connect(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| format!("无法打开调用日志数据库: {e}"))?;
    conn.busy_timeout(Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

impl CallLog {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        Self::open_with_retention_days(path, Some(DEFAULT_RETENTION_DAYS))
    }

    pub fn open_with_retention_days(
        path: impl AsRef<Path>,
        mut retention_days: Option<u32>,
    ) -> Result<Self, String> {
        if let Some(days) = retention_days {
            validate_retention_days(days)?;
        }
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
                // Explicitly keep an existing database instead of truncating it.
                .truncate(false)
                .mode(0o600)
                .open(&path)
                .map_err(|e| e.to_string())?;
        }
        let mut conn = connect(&path)?;
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        migrate_output_fields(&mut conn).map_err(|e| e.to_string())?;
        recover_dead_calls(&conn)?;
        let (tx, rx) = mpsc::channel();
        let counters = Arc::new(Counters::default());
        let thread_counters = counters.clone();
        std::thread::Builder::new().name("call-log-writer".into()).spawn(move || {
            let mut next_cleanup = Instant::now();
            loop {
                if let Some(days) = retention_days
                    && Instant::now() >= next_cleanup
                {
                    let delay = match clean_expired_calls(&conn, days) {
                        Ok(count) if count == CLEANUP_BATCH => Duration::from_secs(1),
                        Ok(_) => delay_until_next_local_hour(&ZonedDateTime::now()),
                        Err(_) => {
                            thread_counters.failures.fetch_add(1, Ordering::Relaxed);
                            Duration::from_secs(60)
                        }
                    };
                    next_cleanup = Instant::now() + delay;
                }
                let pending_command = if retention_days.is_some() {
                    rx.recv_timeout(next_cleanup.saturating_duration_since(Instant::now()))
                } else {
                    rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                };
                let command = match pending_command {
                    Ok(command) => command,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                thread_counters.queued.fetch_sub(1, Ordering::Relaxed);
                let result = match command {
                    Command::Cancelled(id, at) => conn.execute(
                        "UPDATE calls SET status='cancelled',finished_at_epoch_ms=?2,error_code=NULL,error_message=NULL
                         WHERE id=?1 AND status='running'",
                        params![id,at],
                    ).map(|_| ()),
                    Command::Finish(call, output_before_retry) => {
                        write_finished_call(&conn, call, output_before_retry)
                    },
                    Command::Reserve(call, source, done) => {
                        let result = reserve_row(&conn, call, source);
                        if result.is_err() {
                            thread_counters.failures.fetch_add(1, Ordering::Relaxed);
                        }
                        let _ = done.send(result);
                        Ok(())
                    },
                    Command::SetRetentionDays(days, applied) => {
                        if let Some(days) = days
                            && retention_days.is_none_or(|previous| days < previous)
                        {
                            next_cleanup = Instant::now();
                        }
                        retention_days = days;
                        let _ = applied.send(());
                        Ok(())
                    },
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
            client_sends: Arc::new(SendTokens::default()),
        })
    }
    fn allocate_send_token() -> Result<String, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| "无法生成调用标识".to_string())?;
        Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
    /// Marks requests from this desktop process. Stripped before upstream forwarding.
    pub fn source_marker(&self) -> &str {
        &self.source_marker
    }
    fn enqueue(&self, event: Command) -> Result<(), String> {
        // Limit new records under pressure. Already recorded calls can still submit
        // their terminal events in order, ahead of any later flush.
        let queued = self.counters.queued.fetch_add(1, Ordering::Relaxed);
        if queued >= NEW_RECORD_QUEUE_LIMIT && matches!(&event, Command::Reserve(..)) {
            self.counters.queued.fetch_sub(1, Ordering::Relaxed);
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            return Err("日志采集队列已满".into());
        }
        self.tx.send(event).map_err(|_| {
            self.counters.queued.fetch_sub(1, Ordering::Relaxed);
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            "日志写入线程已停止".to_string()
        })
    }
    pub(crate) fn reserve(&self, call: CallStart, source: &'static str) -> Result<String, String> {
        let (done, result) = mpsc::channel();
        self.enqueue(Command::Reserve(call, source, done))?;
        result
            .recv()
            .map_err(|_| "日志写入线程已停止".to_string())?
    }
    pub fn reserve_client(&self, call: CallStart) -> Result<String, String> {
        self.reserve(call, "client_ui")
    }

    pub fn register_client_send(&self) -> Option<ClientSend> {
        self.register_send(None)
    }

    pub fn register_agent_send(&self, call: AgentCall) -> Option<ClientSend> {
        let send = call.expect_send();
        self.register_send(Some((call, send)))
    }

    fn register_send(&self, agent_call: Option<(AgentCall, usize)>) -> Option<ClientSend> {
        let (started, received) = oneshot::channel();
        Some(ClientSend {
            log: self.clone(),
            token: self.client_sends.register(TrackedSend {
                started,
                agent_call,
            })?,
            started: Some(received),
        })
    }
    pub fn mark_cancelled(&self, id: String) -> Result<(), String> {
        let at = current_epoch_ms().map_err(|e| e.to_string())?;
        self.enqueue(Command::Cancelled(id, at))
    }
    pub fn finish(&self, call: CallUpdate) -> Result<(), String> {
        self.enqueue(Command::Finish(call, false))
    }
    pub fn set_retention_days(&self, days: Option<u32>) -> Result<(), String> {
        if let Some(days) = days {
            validate_retention_days(days)?;
        }
        let (applied, result) = mpsc::channel();
        self.enqueue(Command::SetRetentionDays(days, applied))?;
        result
            .recv()
            .map_err(|_| "日志清理设置未应用，日志写入线程已停止".to_string())
    }

    pub fn flush(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.enqueue(Command::Flush(tx))?;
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
            predicates.push("started_at_epoch_ms >= ?");
            values.push(v.into());
        }
        if let Some(v) = filter.to_ms {
            predicates.push("started_at_epoch_ms < ?");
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
            predicates.push("is_stream = ?");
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
        let alignment = filter.to_ms.unwrap_or(0).rem_euclid(width);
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
            let offset = (row.started_at_ms.rem_euclid(width) - alignment).rem_euclid(width);
            let key = row.started_at_ms.saturating_sub(offset);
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
            predicates.push("started_at_epoch_ms >= ?");
            values.push(v.into());
        }
        if let Some(v) = filter.to_ms {
            predicates.push("started_at_epoch_ms < ?");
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
            predicates.push("is_stream = ?");
            values.push((v as i64).into());
        }
        let window_clause = if predicates.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", predicates.join(" AND "))
        };
        let (window_total, window_success, window_failure): (i64, i64, i64) = conn.query_row(
            &format!("SELECT COUNT(*), COUNT(CASE WHEN status='success' THEN 1 END), COUNT(CASE WHEN status='failure' OR (status='interrupted' AND COALESCE(error_code,'')!='process_stopped') THEN 1 END) FROM calls{window_clause}"),
            params_from_iter(values.iter()),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).map_err(|e| e.to_string())?;
        let window_total = u64::try_from(window_total).unwrap_or_default();
        let window_success = u64::try_from(window_success).unwrap_or_default();
        let window_failure = u64::try_from(window_failure).unwrap_or_default();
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
        let total: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM calls{clause}"),
                params_from_iter(values.iter()),
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let total = u64::try_from(total).unwrap_or_default();
        values.push(i64::from(filter.limit.unwrap_or(20).clamp(1, 100)).into());
        values.push(i64::from(filter.offset.unwrap_or(0)).into());
        let sql = format!(
            "SELECT {COLUMNS} FROM calls{clause} ORDER BY started_at_epoch_ms DESC, id DESC LIMIT ? OFFSET ?"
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
fn reserve_row(conn: &Connection, call: CallStart, source: &str) -> Result<String, String> {
    conn.execute(
        "INSERT INTO calls (model,api_path,is_stream,started_at_epoch_ms,status,owner_pid,source)
         VALUES (?1,?2,?3,?4,'running',?5,?6)",
        params![
            call.model,
            call.api_path,
            call.stream,
            call.started_at_ms,
            std::process::id(),
            source
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid().to_string())
}

fn write_finished_call(
    conn: &Connection,
    call: CallUpdate,
    output_before_retry: bool,
) -> rusqlite::Result<()> {
    let observation = &call.observation;
    // The call may have expired while the request was still running.
    conn.execute(
        "UPDATE calls SET
            status=CASE WHEN status='cancelled' THEN status ELSE ?2 END,
            finished_at_epoch_ms=CASE WHEN status='cancelled' THEN finished_at_epoch_ms ELSE ?3 END,
            http_status=?4, input_tokens=?5, output_tokens=?6,
            error_code=CASE WHEN status='cancelled' OR ?2='cancelled' THEN NULL ELSE ?7 END,
            error_message=CASE WHEN status='cancelled' OR ?2='cancelled' THEN NULL ELSE ?8 END,
            first_output_elapsed_ms=?9, last_output_elapsed_ms=?10,
            ttft_elapsed_ms=?11, output_before_retry=?12
         WHERE id=?1",
        params![
            call.id,
            call.status,
            call.finished_at_ms,
            call.http_status,
            call.input_tokens,
            call.output_tokens,
            call.error_code,
            call.error_message,
            observation.first_output_ms,
            observation.last_output_ms,
            observation.first_content_ms,
            output_before_retry,
        ],
    )
    .map(|_| ())
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS calls (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT,
    model TEXT,
    api_path TEXT NOT NULL,
    is_stream INTEGER NOT NULL CHECK (is_stream IN (0, 1)),
    started_at_epoch_ms INTEGER NOT NULL,
    finished_at_epoch_ms INTEGER,
    status TEXT NOT NULL,
    http_status INTEGER,
    input_tokens INTEGER,
    output_tokens INTEGER,
    first_output_elapsed_ms INTEGER,
    last_output_elapsed_ms INTEGER,
    ttft_elapsed_ms INTEGER,
    output_before_retry INTEGER NOT NULL DEFAULT 0,
    error_code TEXT,
    error_message TEXT,
    owner_pid INTEGER
);
CREATE INDEX IF NOT EXISTS idx_calls_started_at_epoch_ms ON calls(started_at_epoch_ms DESC);
CREATE INDEX IF NOT EXISTS idx_calls_model_started_at_epoch_ms ON calls(model, started_at_epoch_ms DESC);
CREATE INDEX IF NOT EXISTS idx_calls_status_started_at_epoch_ms ON calls(status, started_at_epoch_ms DESC);
";

fn migrate_output_fields(conn: &mut Connection) -> rusqlite::Result<()> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let has_column = |name: &str| {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('calls') WHERE name=?1)",
            [name],
            |row| row.get::<_, bool>(0),
        )
    };
    if !has_column("ttft_elapsed_ms")? {
        tx.execute_batch(
            "ALTER TABLE calls ADD COLUMN ttft_elapsed_ms INTEGER;
             UPDATE calls SET ttft_elapsed_ms=first_output_elapsed_ms;",
        )?;
    }
    if !has_column("output_before_retry")? {
        tx.execute_batch(
            "ALTER TABLE calls ADD COLUMN output_before_retry INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    tx.commit()
}

const COLUMNS: &str = "id,source,model,api_path,is_stream,started_at_epoch_ms,finished_at_epoch_ms,\
                       status,http_status,input_tokens,output_tokens,first_output_elapsed_ms,\
                       last_output_elapsed_ms,ttft_elapsed_ms,output_before_retry,error_code,error_message";

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CallRecord> {
    let status: String = row.get("status")?;
    let stream: bool = row.get("is_stream")?;
    let first_output_ms: Option<i64> = row.get("first_output_elapsed_ms")?;
    let output_tokens = row.get("output_tokens")?;
    let rate = read_rate(
        stream,
        &status,
        first_output_ms,
        row.get("last_output_elapsed_ms")?,
        output_tokens,
        row.get("output_before_retry")?,
    );
    let started_at_ms: i64 = row.get("started_at_epoch_ms")?;
    let finished_at_ms: Option<i64> = row.get("finished_at_epoch_ms")?;
    let duration_ms = finished_at_ms
        .and_then(|finished| finished.checked_sub(started_at_ms))
        .filter(|duration| *duration >= 0);
    let ttft_ms: Option<i64> = row.get("ttft_elapsed_ms")?;
    Ok(CallRecord {
        rate,
        ttft_ms: ttft_ms.filter(|value| stream && *value >= 0),
        id: row.get::<_, i64>("id")?.to_string(),
        source: row.get("source")?,
        model: row.get("model")?,
        api_path: row.get("api_path")?,
        stream,
        started_at_ms,
        status,
        finished_at_ms,
        duration_ms,
        http_status: row.get("http_status")?,
        input_tokens: row.get("input_tokens")?,
        output_tokens,
        error_code: row.get("error_code")?,
        error_message: row.get("error_message")?,
    })
}

pub fn validate_retention_days(days: u32) -> Result<(), String> {
    if days < MIN_RETENTION_DAYS {
        return Err(format!("调用日志最少保留 {MIN_RETENTION_DAYS} 天"));
    }
    if days > MAX_RETENTION_DAYS {
        return Err(format!("调用日志最多保留 {MAX_RETENTION_DAYS} 天"));
    }
    Ok(())
}

fn delay_until_next_local_hour(now: &ZonedDateTime) -> Duration {
    let hour = Duration::from_secs(3600);
    let elapsed_in_hour = |local: &ZonedDateTime| {
        Duration::new(
            local.minute() as u64 * 60 + local.second() as u64,
            local.subsec_nanosecond() as u32,
        )
    };
    let zone = now.time_zone();
    let mut delay = hour - elapsed_in_hour(now);
    // A clock transition can skip or repeat the candidate local hour.
    for transition in zone.following(now.timestamp()) {
        let timestamp = transition.timestamp();
        let until_transition = timestamp.duration_since(now.timestamp()).unsigned_abs();
        if until_transition > delay {
            break;
        }
        let elapsed = elapsed_in_hour(&timestamp.to_zoned_datetime(zone.clone()));
        if elapsed.is_zero() {
            return until_transition;
        }
        delay = until_transition + (hour - elapsed);
    }
    delay
}

#[cfg(test)]
mod cleanup_schedule_tests {
    use super::{Arc, CallLog, Counters, Duration, SendTokens, delay_until_next_local_hour, mpsc};

    #[test]
    fn changing_retention_waits_until_the_writer_handles_the_command() {
        let (tx, commands) = mpsc::channel();
        let log = CallLog {
            path: Default::default(),
            tx,
            counters: Arc::new(Counters::default()),
            source_marker: Arc::from("test"),
            client_sends: Arc::new(SendTokens::default()),
        };
        let (result, results) = mpsc::channel();
        let change = std::thread::spawn(move || {
            result.send(log.set_retention_days(None)).unwrap();
        });
        let command = commands.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            results.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));

        drop(command);
        assert!(
            results
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .is_err()
        );
        change.join().unwrap();
    }

    #[test]
    fn cleanup_schedule_waits_for_the_next_local_hour() {
        for (now, expected) in [
            (
                "2026-12-04T14:58:37.250+08:00[Asia/Shanghai]",
                Duration::from_millis(82_750),
            ),
            (
                "2026-12-04T15:00:00+08:00[Asia/Shanghai]",
                Duration::from_secs(3600),
            ),
            (
                "2026-12-04T14:45:00+05:45[Asia/Kathmandu]",
                Duration::from_secs(900),
            ),
        ] {
            let now = now.parse().unwrap();
            assert_eq!(delay_until_next_local_hour(&now), expected);
        }
    }

    #[test]
    fn cleanup_schedule_accounts_for_local_clock_transitions() {
        for (now, expected_minutes) in [
            ("2026-03-08T01:50:00-05:00[America/New_York]", 10),
            ("2026-11-01T01:50:00-04:00[America/New_York]", 10),
            ("2026-10-04T01:50:00+10:30[Australia/Lord_Howe]", 40),
        ] {
            let now = now.parse().unwrap();
            assert_eq!(
                delay_until_next_local_hour(&now),
                Duration::from_secs(expected_minutes * 60)
            );
        }
    }
}

fn current_epoch_ms() -> Result<i64, std::time::SystemTimeError> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(now.as_millis().min(i64::MAX as u128) as i64)
}

// Delete only a bounded batch on the writer thread, keeping the proxy independent of SQLite.
fn clean_expired_calls(conn: &Connection, retention_days: u32) -> Result<usize, String> {
    let now = current_epoch_ms().map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM calls WHERE rowid IN (SELECT rowid FROM calls WHERE started_at_epoch_ms < ?1 ORDER BY started_at_epoch_ms LIMIT ?2)",
        params![now.saturating_sub(i64::from(retention_days) * DAY_MS), CLEANUP_BATCH as i64],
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
            conn.execute(
                "UPDATE calls SET status='unknown',error_code=NULL,error_message='客户端进程结束，结果未知'
                 WHERE status='running' AND owner_pid=?1",
                [pid],
            ).map_err(|e|e.to_string())?;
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
