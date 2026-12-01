//! Collect a single request per Agent model round. Transport observations stay in memory.
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use tokio::sync::oneshot;

use crate::{
    call_log::{CallLog, CallStart, CallUpdate},
    call_observer::ObservedResponse,
};

#[derive(Default)]
pub(crate) struct AgentSends(Mutex<HashMap<String, oneshot::Sender<ProxySample>>>);

impl AgentSends {
    pub(crate) fn claim(&self, token: &str) -> Option<oneshot::Sender<ProxySample>> {
        self.0.lock().unwrap().remove(token)
    }
}

pub(crate) struct ProxySample {
    pub started: Option<Instant>,
    pub response: ObservedResponse,
}

struct Send {
    token: String,
    observation: oneshot::Receiver<ProxySample>,
}

#[derive(Default)]
struct State {
    current: Option<Round>,
    retry_pending: bool,
}

struct Round {
    id: String,
    started: Instant,
    sends: Vec<Send>,
    outcome: Option<(&'static str, Instant, i64)>,
}

pub struct AgentRunCallLog {
    log: CallLog,
    state: Mutex<State>,
}

impl AgentRunCallLog {
    pub fn new(log: CallLog) -> Self {
        Self {
            log,
            state: Mutex::new(State::default()),
        }
    }

    pub fn source_marker(&self) -> String {
        self.log.agent_source_marker()
    }

    /// Registers an opaque proxy observation token. The token never enters SQLite.
    pub fn begin_send(&self, model: Option<&str>) -> Option<String> {
        let token = CallLog::allocate_call_id().ok()?;
        let (tx, observation) = oneshot::channel();
        let mut state = self.state.lock().unwrap();
        let retry = std::mem::take(&mut state.retry_pending);
        if !retry || state.current.is_none() {
            if let Some(previous) = state.current.take() {
                self.settle(previous, false);
            }
            let id = CallLog::allocate_call_id().ok()?;
            let now = Instant::now();
            self.log
                .start_client(CallStart {
                    id: id.clone(),
                    model: model.map(|value| value.chars().take(256).collect()),
                    protocol: "chat_completions".into(),
                    stream: true,
                    started_at_ms: wall_ms(),
                })
                .ok()?;
            state.current = Some(Round {
                id,
                started: now,
                sends: Vec::new(),
                outcome: None,
            });
        }
        let current = state.current.as_mut()?;
        current.outcome = None;
        self.log
            .agent_sends
            .0
            .lock()
            .unwrap()
            .insert(token.clone(), tx);
        current.sends.push(Send {
            token: token.clone(),
            observation,
        });
        Some(token)
    }

    pub fn note_outcome(&self, outcome: &'static str) {
        if let Some(current) = self.state.lock().unwrap().current.as_mut() {
            current.outcome = Some((outcome, Instant::now(), wall_ms()));
        }
    }

    pub fn note_retry(&self) {
        self.state.lock().unwrap().retry_pending = true;
    }

    pub fn finish(&self, cancelled: bool) {
        let mut state = self.state.lock().unwrap();
        if let Some(round) = state.current.take() {
            let incomplete = round
                .outcome
                .is_none_or(|(status, _, _)| status == "cancelled")
                || state.retry_pending;
            self.settle(round, cancelled && incomplete);
        }
    }

    fn settle(&self, round: Round, cancelled: bool) {
        let (status, ended, finished_at_ms) = if cancelled {
            ("cancelled", Instant::now(), wall_ms())
        } else {
            round
                .outcome
                .unwrap_or_else(|| ("unknown", Instant::now(), wall_ms()))
        };
        let log = self.log.clone();
        // Removing unclaimed tokens prevents a late request from creating another row.
        let observations = round
            .sends
            .into_iter()
            .map(|send| {
                let claimed = log.agent_sends.claim(&send.token).is_none();
                (claimed, send.observation)
            })
            .collect::<Vec<_>>();
        tokio::spawn(async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
            let mut samples = Vec::with_capacity(observations.len());
            for (claimed, observation) in observations {
                let response = if claimed {
                    tokio::time::timeout_at(deadline, observation)
                        .await
                        .ok()
                        .and_then(Result::ok)
                } else {
                    None
                };
                samples.push((claimed, response));
            }

            let proxy_seen = samples.iter().any(|(seen, _)| *seen);
            let started = samples
                .first()
                .and_then(|(_, sample)| sample.as_ref()?.started);
            let ttft_ms = started.and_then(|started| earliest_output(&samples, started));
            let prior_output =
                samples[..samples.len().saturating_sub(1)]
                    .iter()
                    .any(|(seen, sample)| {
                        *seen
                            && sample.as_ref().is_none_or(|sample| {
                                !sample.response.timing_observed
                                    || sample.response.first_output_ms.is_some()
                            })
                    });
            let last = samples
                .pop()
                .and_then(|(_, sample)| sample)
                .map(|sample| sample.response);
            if proxy_seen {
                let _ = log.mark_proxy_seen(round.id.clone());
            }
            let _ = log.finish_agent_round(
                CallUpdate {
                    id: round.id,
                    status: if status == "success" {
                        last.as_ref()
                            .map_or("unknown", |response| response.status.as_str())
                            .into()
                    } else {
                        status.into()
                    },
                    finished_at_ms,
                    duration_ms: ms(
                        ended.saturating_duration_since(started.unwrap_or(round.started))
                    ),
                    http_status: last.as_ref().and_then(|response| response.http_status),
                    upstream_request_id: last
                        .as_ref()
                        .and_then(|response| response.upstream_request_id.clone()),
                    upstream_response_id: last
                        .as_ref()
                        .and_then(|response| response.upstream_response_id.clone()),
                    input_tokens: last.as_ref().and_then(|response| response.input_tokens),
                    output_tokens: last.as_ref().and_then(|response| response.output_tokens),
                    input_token_source: last.as_ref().and_then(|response| {
                        response.input_tokens.map(|_| "upstream_usage".into())
                    }),
                    output_token_source: last.as_ref().and_then(|response| {
                        response.output_tokens.map(|_| "upstream_usage".into())
                    }),
                    error_code: if status == "failure" && last.is_none() {
                        Some("client_request_failed".into())
                    } else {
                        last.as_ref()
                            .filter(|_| status != "cancelled")
                            .and_then(|response| response.error_code.clone())
                    },
                    error_message: if status == "failure" && last.is_none() {
                        Some("请求未取得可用的代理响应".into())
                    } else {
                        last.as_ref()
                            .filter(|_| status != "cancelled")
                            .and_then(|response| response.error_message.clone())
                    },
                },
                ttft_ms,
                last,
                prior_output,
            );
        });
    }
}

fn earliest_output(samples: &[(bool, Option<ProxySample>)], started: Instant) -> Option<i64> {
    for (seen, sample) in samples {
        if !seen {
            continue;
        }
        let sample = sample.as_ref()?;
        if !sample.response.timing_observed {
            return None;
        }
        if let Some(first) = sample.response.first_output_ms {
            let first = sample
                .started?
                .checked_add(Duration::from_millis(first.try_into().ok()?))?;
            return first.checked_duration_since(started).map(ms);
        }
    }
    None
}

fn ms(duration: Duration) -> i64 {
    duration.as_millis().min(i64::MAX as u128) as i64
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(ms)
        .unwrap_or(0)
}
