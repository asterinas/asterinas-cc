//! 对话模式、Agent 模式与模型清单命令。

use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex};

use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tokio::sync::oneshot;

use confidential_inference_agent::runner::{AgentRunConfig, AgentRunRequest, EventSink};
use confidential_inference_agent::{
    AgentEffort, AgentMessage as AgentRunMessage, AgentRole, AgentToolCall, AgentToolCallFunction,
    AgentToolCallKind,
};
use confidential_inference_chat::{
    InferenceDelta, InferenceDeltaKind, InferenceEvent, InferenceMessage, InferenceRole,
    InferenceStreamOutcome, ReasoningSelection,
    send_inference_stream_tracked as send_chat_inference_stream,
};
use confidential_inference_core::ModelDescriptor;
use confidential_inference_core::call_log::{AgentCall, CallLog, ClientSend};

use crate::state::{
    AppState, cancel_inference_request, register_inference_cancellation,
    remove_inference_cancellation,
};

/// 让推理 future 与取消信号竞争。主动停止时先登记取消，再结束推理 future 并关闭连接。
async fn race_inference_stream_with_cancellation<F>(
    mut cancellation: oneshot::Receiver<()>,
    inference: F,
    tracking: Option<ClientSend>,
) -> Result<InferenceStreamOutcome, String>
where
    F: Future<Output = Result<InferenceStreamOutcome, String>>,
{
    tokio::pin!(inference);
    tokio::select! {
        outcome = &mut inference => outcome,
        Ok(()) = &mut cancellation => {
            if let Some(send) = tracking {
                send.cancel().await;
            }
            Ok(InferenceStreamOutcome::Stopped)
        }
    }
}

/// 对话模式 delta → 统一事件（对话模式只发 reasoning/content 子集）。
fn chat_event_for_delta(delta: InferenceDelta) -> InferenceEvent {
    match delta.kind {
        InferenceDeltaKind::Reasoning => InferenceEvent::ReasoningDelta { text: delta.text },
        InferenceDeltaKind::Content => InferenceEvent::ContentDelta { text: delta.text },
    }
}

/// 中性消息 → Agent 运行器消息（机械转换：role/content/tool_calls/tool_call_id 一一对应，
/// 不拍平、不改写）。
fn to_agent_message(message: &InferenceMessage) -> AgentRunMessage {
    AgentRunMessage {
        role: match message.role {
            InferenceRole::User => AgentRole::User,
            InferenceRole::Assistant => AgentRole::Assistant,
            InferenceRole::Tool => AgentRole::Tool,
        },
        content: message.content.clone(),
        tool_calls: message.tool_calls.as_ref().map(|calls| {
            calls
                .iter()
                .map(|call| AgentToolCall {
                    id: call.id.clone(),
                    kind: AgentToolCallKind::Function,
                    function: AgentToolCallFunction {
                        name: call.function.name.clone(),
                        arguments: call.function.arguments.clone(),
                    },
                })
                .collect()
        }),
        tool_call_id: message.tool_call_id.clone(),
    }
}

/// Agent 运行器消息 → 中性消息。
fn from_agent_message(message: &AgentRunMessage) -> InferenceMessage {
    InferenceMessage {
        role: match message.role {
            AgentRole::User => InferenceRole::User,
            AgentRole::Assistant => InferenceRole::Assistant,
            AgentRole::Tool => InferenceRole::Tool,
        },
        content: message.content.clone(),
        tool_calls: message.tool_calls.as_ref().map(|calls| {
            calls
                .iter()
                .map(|call| confidential_inference_chat::ToolCall {
                    id: call.id.clone(),
                    kind: confidential_inference_chat::ToolCallKind::Function,
                    function: confidential_inference_chat::ToolCallFunction {
                        name: call.function.name.clone(),
                        arguments: call.function.arguments.clone(),
                    },
                })
                .collect()
        }),
        tool_call_id: message.tool_call_id.clone(),
    }
}

/// Agent 模式思考参数：`None` 表示“默认（不传）”，只接受显式离散档位。
fn to_agent_effort(reasoning: Option<&ReasoningSelection>) -> Result<Option<AgentEffort>, String> {
    match reasoning {
        None => Ok(None),
        Some(ReasoningSelection::Discrete { value }) => match value.as_str() {
            "none" => Ok(Some(AgentEffort::None)),
            "minimal" => Ok(Some(AgentEffort::Minimal)),
            "low" => Ok(Some(AgentEffort::Low)),
            "medium" => Ok(Some(AgentEffort::Medium)),
            "high" => Ok(Some(AgentEffort::High)),
            "xhigh" => Ok(Some(AgentEffort::Xhigh)),
            "max" => Ok(Some(AgentEffort::Max)),
            other => Err(format!("Agent 模式不支持思考档位: {other}")),
        },
        Some(ReasoningSelection::Toggle { .. } | ReasoningSelection::Float { .. }) => {
            Err("Agent 模式不支持该思考参数".to_string())
        }
    }
}

/// Agent 模式命令结果：`stopped` 为 true 时 `messages` 必为空（停止的消息不进入上下文）。
#[derive(serde::Serialize)]
pub(crate) struct AgentRunResult {
    stopped: bool,
    messages: Vec<InferenceMessage>,
}

/// 通过 客户端 反代对外端点发送流式多轮推理请求（对话模式）。模型身份只按 `body.model`
/// 经反代生成 path；body 恒含 `"stream": true` 与思考强度且**不**发 `x-model`。
///
/// 一次调用只发一次请求；reasoning/content 增量与 `[DONE]` 经统一 [`InferenceEvent`]
/// 通道推送。失败时返回既有格式的脱敏诊断并同时推送 `Error` 事件。
#[allow(clippy::too_many_arguments)] // Flat parameters preserve the typed Tauri IPC contract.
async fn run_send_inference_stream(
    state: &AppState,
    request_id: String,
    port: u16,
    model: String,
    api_key: String,
    messages: Vec<InferenceMessage>,
    system_prompt: Option<String>,
    reasoning: Option<ReasoningSelection>,
    on_event: Channel<InferenceEvent>,
) -> Result<InferenceStreamOutcome, String> {
    let cancellation =
        register_inference_cancellation(&state.inference_cancellations, &request_id)?;
    let log = state.call_log.as_ref().ok().cloned();
    let tracking = log.as_ref().and_then(CallLog::register_client_send);
    let send_token = tracking.as_ref().map(|send| send.token().to_owned());
    let outcome = race_inference_stream_with_cancellation(
        cancellation,
        send_chat_inference_stream(
            port,
            &model,
            &api_key,
            &messages,
            system_prompt.as_deref(),
            reasoning,
            log.as_ref().map(|log| log.source_marker()),
            send_token.as_deref(),
            |delta| {
                let _ = on_event.send(chat_event_for_delta(delta));
            },
        ),
        tracking,
    )
    .await;
    remove_inference_cancellation(&state.inference_cancellations, &request_id);
    match &outcome {
        Ok(InferenceStreamOutcome::Completed) => {
            let _ = on_event.send(InferenceEvent::Done);
        }
        Ok(InferenceStreamOutcome::Stopped) => {}
        Err(message) => {
            let _ = on_event.send(InferenceEvent::Error {
                message: message.clone(),
            });
        }
    }
    outcome
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Flat parameters preserve the typed Tauri IPC contract.
pub(crate) async fn send_inference_stream(
    state: State<'_, AppState>,
    request_id: String,
    port: u16,
    model: String,
    api_key: String,
    messages: Vec<InferenceMessage>,
    system_prompt: Option<String>,
    reasoning: Option<ReasoningSelection>,
    on_event: Channel<InferenceEvent>,
) -> Result<InferenceStreamOutcome, String> {
    run_send_inference_stream(
        &state,
        request_id,
        port,
        model,
        api_key,
        messages,
        system_prompt,
        reasoning,
        on_event,
    )
    .await
}

/// Track a model round until its final response or cancellation.
pub async fn run_logged_agent_turn(
    config: AgentRunConfig,
    request: AgentRunRequest,
    cancellation: tokio::sync::oneshot::Receiver<()>,
    sink: EventSink,
    log: Option<CallLog>,
) -> Result<confidential_inference_agent::runner::AgentRunOutcome, String> {
    use confidential_inference_agent::runner::AgentCallTracking;
    let active_send = Arc::new(StdMutex::new(None));
    let active_call = Arc::new(StdMutex::new(None::<AgentCall>));
    let tracking = log.as_ref().map(|log| {
        let sending = active_send.clone();
        let completed = active_send.clone();
        let sending_call = active_call.clone();
        let completed_call = active_call.clone();
        let sending_log = log.clone();
        let completed_log = log.clone();
        Arc::new(AgentCallTracking {
            source: log.source_marker().to_owned(),
            on_send: Box::new(move || {
                let call = sending_call
                    .lock()
                    .unwrap()
                    .get_or_insert_with(AgentCall::default)
                    .clone();
                let mut send = sending.lock().unwrap();
                *send = sending_log.register_agent_send(call);
                send.as_ref().map(|send| send.token().to_owned())
            }),
            on_response_end: Box::new(move || drop(completed.lock().unwrap().take())),
            on_round_complete: Box::new(move || {
                let mut slot = completed_call.lock().unwrap();
                if let Some(call) = slot.as_ref().filter(|call| !call.is_ended()) {
                    call.end(&completed_log, false);
                    slot.take();
                }
            }),
        })
    });
    let (abort, abort_signal) = oneshot::channel();
    let agent = confidential_inference_agent::runner::run_agent_turn_tracked(
        config,
        request,
        abort_signal,
        sink,
        tracking,
    );
    tokio::pin!(agent);
    let result = tokio::select! {
        result = &mut agent => result,
        Ok(()) = cancellation => {
            if let Some(log) = &log {
                // Keep the ended group in the slot until the harness observes the abort.
                active_call
                    .lock()
                    .unwrap()
                    .get_or_insert_with(AgentCall::default)
                    .end(log, true);
            }
            let _ = abort.send(());
            agent.await
        }
    };
    // An exhausted retry policy leaves the last failed model round to settle here.
    if let (Some(log), Some(call)) = (&log, active_call.lock().unwrap().take()) {
        call.end(log, false);
    }
    result
}

/// Agent 模式：单次发送内驱动"模型 ↔ 工具"多轮循环，事件经统一通道推送。
///
/// `messages` 与对话模式同形，最后一条必须是本轮用户输入（其余为既有上下文）；命令层
/// 拆出 prompt 与 context 后做机械转换。取消复用既有 `request_id` 注册表。
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Flat parameters preserve the typed Tauri IPC contract.
pub(crate) async fn run_agent_message(
    state: State<'_, AppState>,
    request_id: String,
    port: u16,
    model: String,
    api_key: String,
    messages: Vec<InferenceMessage>,
    system_prompt: Option<String>,
    reasoning: Option<ReasoningSelection>,
    on_event: Channel<confidential_inference_agent::InferenceEvent>,
) -> Result<AgentRunResult, String> {
    let Some((prompt, context)) = messages.split_last() else {
        return Err("Agent 模式至少需要一条用户消息".to_string());
    };
    if prompt.role != InferenceRole::User {
        return Err("Agent 模式本轮输入必须是 user 消息".to_string());
    }
    let effort = to_agent_effort(reasoning.as_ref())?;
    let cancellation =
        register_inference_cancellation(&state.inference_cancellations, &request_id)?;
    let sink: EventSink = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    let result = run_logged_agent_turn(
        AgentRunConfig {
            port,
            model_id: model,
            api_key,
            system_prompt,
            effort,
        },
        AgentRunRequest {
            context: context.iter().map(to_agent_message).collect(),
            prompt: to_agent_message(prompt),
        },
        cancellation,
        sink,
        state.call_log.as_ref().ok().cloned(),
    )
    .await;
    remove_inference_cancellation(&state.inference_cancellations, &request_id);
    let outcome = result?;
    Ok(AgentRunResult {
        stopped: outcome.stopped,
        messages: outcome.messages.iter().map(from_agent_message).collect(),
    })
}

/// 按 request_id 请求停止进行中的推理流（对话模式断开 SSE，Agent 模式中止 harness 循环）。
/// 无活跃请求时返回 false，不报错（幂等）。
#[tauri::command]
pub(crate) fn stop_inference_stream(
    state: State<'_, AppState>,
    request_id: String,
) -> Result<bool, String> {
    Ok(cancel_inference_request(
        &state.inference_cancellations,
        &request_id,
    ))
}

/// 直接从 capi origin 获取模型清单：不经过反代，也不要求 TNG 在运行。
///
/// 配置里还没有可用入口时返回 `None`，由前端按「未配置」处理。
#[tauri::command]
pub(crate) async fn discover_models(
    app: AppHandle,
    config_json: String,
) -> Result<Option<Vec<ModelDescriptor>>, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("取 app_data_dir 失败: {e}"))?;
    confidential_inference_core::discover_models(&config_json, &dir).await
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex as StdMutex};

    use confidential_inference_agent::AgentMessage as AgentRunMessage;
    use confidential_inference_chat::{ToolCall, ToolCallFunction, ToolCallKind};
    use confidential_inference_core::{CacheSaltHandle, CacheSaltPolicy};
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};
    use tauri::ipc::{Channel, InvokeResponseBody};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::oneshot;

    use super::{
        InferenceDelta, InferenceDeltaKind, InferenceEvent, InferenceMessage, InferenceRole,
        InferenceStreamOutcome, ReasoningSelection, chat_event_for_delta, from_agent_message,
        race_inference_stream_with_cancellation, run_send_inference_stream, to_agent_effort,
        to_agent_message,
    };
    use crate::state::{cancel_inference_request, test_state};
    use crate::test_support::test_dir;

    async fn read_http_request_safely(stream: &mut tokio::net::TcpStream) -> Vec<u8> {
        let mut buf = Vec::new();
        let header_end = loop {
            let mut tmp = [0u8; 1024];
            let n = stream.read(&mut tmp).await.unwrap();
            if n == 0 {
                break buf.len();
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]);
        let content_length = head
            .lines()
            .skip(1)
            .filter_map(|line| {
                let line = line.trim_end_matches('\r');
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .next()
            .unwrap_or(0);
        let body_start = header_end + 4;
        while buf.len() < body_start + content_length {
            let mut tmp = [0u8; 1024];
            let n = stream.read(&mut tmp).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        buf
    }

    /// 起一个只接受一条推理请求的最小 SSE 服务，返回端口与收到的原始请求。
    async fn spawn_one_sse_server() -> (u16, Arc<StdMutex<Vec<u8>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_http_request_safely(&mut stream).await;
            *seen2.lock().unwrap() = request;
            let body = "data: [DONE]\n\n";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
        });
        (port, seen)
    }

    /// 收集 `Channel<T>` 推给前端的消息，供单测断言事件序列。
    fn channel_collecting<T: serde::Serialize + DeserializeOwned + Send + 'static>()
    -> (Channel<T>, Arc<StdMutex<Vec<T>>>) {
        let captured: Arc<StdMutex<Vec<T>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink = captured.clone();
        let channel = Channel::<T>::new(move |body| {
            if let InvokeResponseBody::Json(json) = body
                && let Ok(value) = serde_json::from_str::<T>(&json)
            {
                sink.lock().unwrap().push(value);
            }
            Ok(())
        });
        (channel, captured)
    }

    /// 起一个只接受一条请求、按脚本返回 SSE 帧（自动补 `data: [DONE]`）的服务。
    async fn spawn_scripted_sse_server(frames: Vec<&'static str>) -> (u16, Arc<StdMutex<Vec<u8>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_http_request_safely(&mut stream).await;
            *seen2.lock().unwrap() = request;
            let mut body = String::new();
            for frame in frames {
                body.push_str(&format!("data: {frame}\n\n"));
            }
            body.push_str("data: [DONE]\n\n");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
        });
        (port, seen)
    }

    #[tokio::test]
    async fn inference_command_round_trips_system_prompt_and_none_without_injection() {
        let identity_prompt = "  命令层身份提示\n保留空白  ";
        for (request_id, system_prompt) in [
            ("with-identity", Some(identity_prompt)),
            ("without-identity", None),
        ] {
            let (port, seen) = spawn_one_sse_server().await;
            let state = test_state();
            let messages = vec![InferenceMessage::new(InferenceRole::User, "第一轮")];
            let channel = Channel::<InferenceEvent>::new(|_| Ok(()));
            run_send_inference_stream(
                &state,
                request_id.to_string(),
                port,
                "command-model".to_string(),
                "command-key".to_string(),
                messages,
                system_prompt.map(str::to_string),
                None,
                channel,
            )
            .await
            .unwrap();

            let request = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
            let body =
                serde_json::from_str::<Value>(request.split_once("\r\n\r\n").unwrap().1).unwrap();
            if let Some(prompt) = system_prompt {
                assert_eq!(body["messages"][0]["role"], json!("system"));
                assert_eq!(body["messages"][0]["content"], json!(prompt));
                assert_eq!(body["messages"][1]["role"], json!("user"));
            } else {
                assert!(
                    !body["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|message| message["role"] == json!("system"))
                );
                assert_eq!(body["messages"][0]["role"], json!("user"));
            }
        }
    }

    #[tokio::test]
    async fn raced_inference_stream_returns_stopped_on_cancellation() {
        let (sender, receiver) = oneshot::channel();
        sender.send(()).unwrap();
        let outcome = race_inference_stream_with_cancellation(
            receiver,
            std::future::pending::<Result<InferenceStreamOutcome, String>>(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(outcome, InferenceStreamOutcome::Stopped);
    }

    #[tokio::test]
    async fn raced_inference_stream_preserves_normal_completion() {
        let (_sender, receiver) = oneshot::channel::<()>();
        let outcome = race_inference_stream_with_cancellation(
            receiver,
            async { Ok(InferenceStreamOutcome::Completed) },
            None,
        )
        .await
        .unwrap();
        assert_eq!(outcome, InferenceStreamOutcome::Completed);
    }

    #[tokio::test]
    async fn chat_mode_emits_unified_events_and_sends_exactly_one_request() {
        let (port, seen) = spawn_scripted_sse_server(vec![
            r#"{"choices":[{"delta":{"reasoning":"先想一下"},"finish_reason":null}]}"#,
            r#"{"choices":[{"delta":{"content":"你好"},"finish_reason":null}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ])
        .await;
        let state = test_state();
        let (channel, events) = channel_collecting::<InferenceEvent>();
        let outcome = run_send_inference_stream(
            &state,
            "chat-1".to_string(),
            port,
            "command-model".to_string(),
            "command-key".to_string(),
            vec![InferenceMessage::new(InferenceRole::User, "hi")],
            None,
            Some(ReasoningSelection::Discrete {
                value: "high".to_string(),
            }),
            channel,
        )
        .await
        .unwrap();
        assert_eq!(outcome, InferenceStreamOutcome::Completed);
        assert_eq!(
            events.lock().unwrap().clone(),
            vec![
                InferenceEvent::ReasoningDelta {
                    text: "先想一下".to_string()
                },
                InferenceEvent::ContentDelta {
                    text: "你好".to_string()
                },
                InferenceEvent::Done,
            ]
        );

        let request = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert_eq!(head.matches("POST /v1/chat/completions").count(), 1);
        assert!(!head.to_lowercase().contains("x-model"));
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["stream"], json!(true));
        assert_eq!(body["reasoning_effort"], json!("high"));
    }

    #[tokio::test]
    async fn chat_failure_before_proxy_has_no_call_record() {
        let path = test_dir("chat-no-proxy").join("calls.sqlite");
        let log = confidential_inference_core::call_log::CallLog::open(&path).unwrap();
        let mut state = test_state();
        state.call_log = Ok(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let channel = Channel::<InferenceEvent>::new(|_| Ok(()));
        let error = run_send_inference_stream(
            &state,
            "chat-no-proxy".into(),
            port,
            "model-a".into(),
            "secret-api-key".into(),
            vec![InferenceMessage::new(InferenceRole::User, "private prompt")],
            None,
            None,
            channel,
        )
        .await
        .unwrap_err();
        assert!(!error.contains(log.source_marker()));
        assert!(!error.contains("secret-api-key"));
        log.flush().unwrap();
        let page = log
            .list(&confidential_inference_core::call_log::CallFilter::default())
            .unwrap();
        assert_eq!(page.total, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn user_cancellation_is_retained_even_when_proxy_finishes_later() {
        use confidential_inference_core::{
            call_log::{CallFilter, CallLog},
            proxy::{ProxyRoute, start_proxy_with_log},
        };
        let log = CallLog::open(test_dir("chat-cancel").join("calls.sqlite")).unwrap();
        let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let (ready, ready_rx) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = upstream.accept().await.unwrap();
            let _ = read_http_request_safely(&mut stream).await;
            let _ = ready.send(());
            let _ = release_rx.await;
            let body = r#"{"code":"UpstreamUnavailable","message":"Service unavailable"}"#;
            let response = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
        });
        let reserve = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = reserve.local_addr().unwrap().port();
        drop(reserve);
        let proxy = start_proxy_with_log(
            vec![ProxyRoute {
                out_host: "127.0.0.1".into(),
                out_port: port,
                internal_port: upstream_port,
                remote_host: "example.invalid".into(),
                models_origin: None,
                models_ca_files: Vec::new(),
            }],
            Arc::new(CacheSaltHandle::new(CacheSaltPolicy::ignore())),
            Some(log.clone()),
        )
        .await
        .unwrap();
        let mut state = test_state();
        state.call_log = Ok(log.clone());
        let task_state = state.clone();
        let channel = Channel::<InferenceEvent>::new(|_| Ok(()));
        let task = tokio::spawn(async move {
            run_send_inference_stream(
                &task_state,
                "chat-cancel".into(),
                port,
                "model-a".into(),
                "secret".into(),
                vec![InferenceMessage::new(InferenceRole::User, "hello")],
                None,
                None,
                channel,
            )
            .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), ready_rx)
            .await
            .unwrap()
            .unwrap();
        assert!(cancel_inference_request(
            &state.inference_cancellations,
            "chat-cancel"
        ));
        assert_eq!(
            task.await.unwrap().unwrap(),
            InferenceStreamOutcome::Stopped
        );
        log.flush().unwrap();
        let page = log.list(&CallFilter::default()).unwrap();
        assert_eq!(page.total, 1);
        let cancelled = &page.items[0];
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(cancelled.error_code, None);
        assert_eq!(cancelled.error_message, None);
        let _ = release.send(());
        server.await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        log.flush().unwrap();
        let row = log.get(&cancelled.id).unwrap().unwrap();
        assert_eq!(row.status, "cancelled");
        assert_eq!(row.finished_at_ms, cancelled.finished_at_ms);
        assert_eq!((row.error_code, row.error_message), (None, None));
        proxy.stop().await;
    }

    #[test]
    fn chat_delta_maps_to_unified_events() {
        assert_eq!(
            chat_event_for_delta(InferenceDelta {
                kind: InferenceDeltaKind::Reasoning,
                text: "r".to_string()
            }),
            InferenceEvent::ReasoningDelta {
                text: "r".to_string()
            }
        );
        assert_eq!(
            chat_event_for_delta(InferenceDelta {
                kind: InferenceDeltaKind::Content,
                text: "c".to_string()
            }),
            InferenceEvent::ContentDelta {
                text: "c".to_string()
            }
        );
    }

    #[test]
    fn agent_message_conversion_round_trips_without_distortion() {
        let messages = vec![
            InferenceMessage::new(InferenceRole::User, "  问题  "),
            InferenceMessage::new(InferenceRole::Assistant, "").with_tool_calls(vec![ToolCall {
                id: "call_1".to_string(),
                kind: ToolCallKind::Function,
                function: ToolCallFunction {
                    name: "read".to_string(),
                    arguments: "{\"path\":\"/tmp/a\"}".to_string(),
                },
            }]),
            InferenceMessage::new(InferenceRole::Tool, "输出\n第二行").with_tool_call_id("call_1"),
            InferenceMessage::new(InferenceRole::Assistant, "答案"),
        ];
        let agent: Vec<AgentRunMessage> = messages.iter().map(to_agent_message).collect();
        let back: Vec<InferenceMessage> = agent.iter().map(from_agent_message).collect();
        assert_eq!(back, messages);
    }

    #[test]
    fn both_modes_share_one_inference_event_json_shape() {
        let cases = [
            (
                InferenceEvent::TurnStart { turn: 2 },
                confidential_inference_agent::InferenceEvent::TurnStart { turn: 2 },
            ),
            (
                InferenceEvent::ReasoningDelta {
                    text: "r".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ReasoningDelta {
                    text: "r".to_string(),
                },
            ),
            (
                InferenceEvent::ContentDelta {
                    text: "c".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ContentDelta {
                    text: "c".to_string(),
                },
            ),
            (
                InferenceEvent::ToolStart {
                    id: "call_1".to_string(),
                    name: "read".to_string(),
                    arguments: "{}".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ToolStart {
                    id: "call_1".to_string(),
                    name: "read".to_string(),
                    arguments: "{}".to_string(),
                },
            ),
            (
                InferenceEvent::ToolEnd {
                    id: "call_1".to_string(),
                    status: confidential_inference_chat::ToolStatus::Cancelled,
                    summary: "s".to_string(),
                },
                confidential_inference_agent::InferenceEvent::ToolEnd {
                    id: "call_1".to_string(),
                    status: confidential_inference_agent::ToolStatus::Cancelled,
                    summary: "s".to_string(),
                },
            ),
            (
                InferenceEvent::Notice {
                    message: "n".to_string(),
                },
                confidential_inference_agent::InferenceEvent::Notice {
                    message: "n".to_string(),
                },
            ),
            (
                InferenceEvent::Done,
                confidential_inference_agent::InferenceEvent::Done,
            ),
            (
                InferenceEvent::Error {
                    message: "e".to_string(),
                },
                confidential_inference_agent::InferenceEvent::Error {
                    message: "e".to_string(),
                },
            ),
        ];
        for (chat, agent) in cases {
            assert_eq!(
                serde_json::to_value(&chat).unwrap(),
                serde_json::to_value(&agent).unwrap(),
                "两种模式的 InferenceEvent JSON 形状必须一致"
            );
        }
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "none".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::None)
        );
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "minimal".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::Minimal)
        );
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "low".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::Low)
        );
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "medium".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::Medium)
        );
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "high".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::High)
        );
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "xhigh".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::Xhigh)
        );
        assert_eq!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "max".to_string()
            }))
            .unwrap(),
            Some(confidential_inference_agent::AgentEffort::Max)
        );
        assert_eq!(to_agent_effort(None).unwrap(), None);
        assert!(
            to_agent_effort(Some(&ReasoningSelection::Toggle {
                key: "enable_thinking".to_string(),
                enabled: true
            }))
            .is_err()
        );
        assert!(
            to_agent_effort(Some(&ReasoningSelection::Float {
                key: "reasoning_effort".to_string(),
                value: 0.5
            }))
            .is_err()
        );
        assert!(
            to_agent_effort(Some(&ReasoningSelection::Discrete {
                value: "extreme".to_string()
            }))
            .is_err()
        );
    }
}
