use confidential_inference_core::call_observer::ResponseObserver;

fn chunked(events: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:X}\r\n{}\r\n0\r\n\r\n", events.len(), events).into_bytes()
}
fn observe(
    protocol: &str,
    wire: &[u8],
) -> confidential_inference_core::call_observer::ObservedResponse {
    let mut o = ResponseObserver::new(protocol, true);
    for slice in wire.chunks(7) {
        o.feed(slice);
    }
    o.finish(true)
}
#[test]
fn observes_split_chat_events_without_counting_chunks() {
    let data = "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":3}}\n\ndata: [DONE]\n\n";
    let got = observe("chat_completions", &chunked(data));
    assert_eq!(got.status, "success");
    assert_eq!((got.input_tokens, got.output_tokens), (Some(10), Some(3)));
}
#[test]
fn events_from_one_read_share_the_same_output_time() {
    let delta = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n\n";
    let data = format!(
        "{}data: {{\"choices\":[],\"usage\":{{\"completion_tokens\":2048}}}}\n\ndata: [DONE]\n\n",
        delta.repeat(2048),
    );
    let mut observer = ResponseObserver::new("chat_completions", true);
    observer.feed(&chunked(&data));
    let result = observer.finish(true);
    assert_eq!(result.status, "success");
    assert_eq!(result.output_tokens, Some(2048));
    assert!(result.first_output_ms.is_some());
    assert_eq!(result.first_output_ms, result.last_output_ms);
}

#[test]
fn observes_messages_usage_and_completion() {
    let data = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":8,\"cache_read_input_tokens\":2}}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":4}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let got = observe("messages", &chunked(data));
    assert_eq!(got.status, "success");
    assert_eq!((got.input_tokens, got.output_tokens), (Some(10), Some(4)));
}
#[test]
fn observes_responses_completed_usage() {
    let data = "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":7,\"output_tokens\":2}}}\n\n";
    let got = observe("responses", &chunked(data));
    assert_eq!(got.status, "success");
    assert_eq!((got.input_tokens, got.output_tokens), (Some(7), Some(2)));
}
#[test]
fn truncated_stream_is_not_success_even_with_http_200() {
    let got = observe("chat_completions", &chunked("data: {\"choices\":[]}\n\n"));
    assert_eq!(got.http_status, Some(200));
    assert_eq!(got.status, "interrupted");
    assert_eq!(got.output_tokens, None);
    assert_eq!(
        got.error_code.as_deref(),
        Some("client_response_delivery_failed")
    );
    assert_eq!(got.error_message.as_deref(), Some("响应未完整返回"));
}
#[test]
fn normal_json_response_and_http_error_are_classified() {
    let body = "{\"choices\":[{\"message\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":2}}";
    let wire = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let mut o = ResponseObserver::new("chat_completions", false);
    o.feed(wire.as_bytes());
    let result = o.finish(true);
    assert_eq!(
        (
            result.status.as_str(),
            result.input_tokens,
            result.output_tokens
        ),
        ("success", Some(4), Some(2))
    );
    let mut o = ResponseObserver::new("messages", true);
    o.feed(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
    assert_eq!(o.finish(true).status, "failure");
}

#[test]
fn incomplete_or_non_json_non_stream_is_not_success() {
    for body in ["not-json", "{\"status\":\"failed\"}"] {
        let wire = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut o = ResponseObserver::new("responses", false);
        o.feed(wire.as_bytes());
        assert_ne!(o.finish(true).status, "success");
    }
}

#[test]
fn protocol_error_event_does_not_count_as_success_even_with_terminal_marker() {
    let data = "event: error\ndata: {\"type\":\"error\",\"error\":{\"code\":\"provider_unavailable\",\"message\":\"private content\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let got = observe("messages", &chunked(data));
    assert_eq!(got.status, "failure");
    assert_eq!(got.error_code.as_deref(), Some("provider_unavailable"));
    assert_eq!(got.error_message.as_deref(), Some("private content"));

    let responses = "event: response.failed\ndata: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"ServerError\",\"message\":\"private content\"}}}\n\n";
    let got = observe("responses", &chunked(responses));
    assert_eq!(got.status, "failure");
    assert_eq!(got.error_code.as_deref(), Some("ServerError"));
    assert_eq!(got.error_message.as_deref(), Some("private content"));
}

#[test]
fn unsupported_response_encoding_reports_a_local_failure() {
    let mut o = ResponseObserver::new("chat_completions", false);
    o.feed(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 4\r\n\r\ndata");
    let got = o.finish(true);
    assert_eq!(got.status, "failure");
    assert_eq!(
        got.error_code.as_deref(),
        Some("client_response_delivery_failed")
    );
    assert_eq!(got.error_message.as_deref(), Some("响应无法解析"));
}

#[test]
fn messages_start_zero_is_not_actual_output_usage_when_interrupted() {
    let start = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg-123\",\"usage\":{\"input_tokens\":4,\"output_tokens\":0}}}\n\n";
    let got = observe("messages", &chunked(start));
    assert_eq!(got.input_tokens, Some(4));
    assert_eq!(got.output_tokens, None);
    assert_eq!(got.status, "interrupted");
}

#[test]
fn captures_structured_error_from_json_when_stream_was_requested() {
    let body =
        r#"{"error":{"type":"BadRequestError","code":400,"message":"Invalid request options"}}"#;
    let wire = format!(
        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let mut o = ResponseObserver::new("chat_completions", true);
    for chunk in wire.as_bytes().chunks(5) {
        o.feed(chunk);
    }
    let got = o.finish(true);
    assert_eq!(got.status, "failure");
    assert_eq!(got.error_code.as_deref(), Some("400"));
    assert_eq!(
        got.error_message.as_deref(),
        Some("Invalid request options")
    );
}

#[test]
fn keeps_error_codes_as_received_for_all_protocols() {
    let cases = [
        (
            r#"{"code":"HttpCipherTextBadResponse","message":"upstream detail (401 Unauthorized): private content"}"#,
            Some("HttpCipherTextBadResponse"),
        ),
        (
            r#"{"code":"NewGatewayError","message":"private content"}"#,
            Some("NewGatewayError"),
        ),
        (
            r#"{"error":{"code":"invalid_api_key","message":"private content"}}"#,
            Some("invalid_api_key"),
        ),
        (
            r#"{"error":{"code":"模型不可用 / 503"}}"#,
            Some("模型不可用 / 503"),
        ),
        (r#"{"error":{"code":""}}"#, None),
        (r#"{"message":"private content"}"#, None),
    ];
    for protocol in ["chat_completions", "responses", "messages"] {
        for (body, expected) in cases {
            let wire = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let mut observer = ResponseObserver::new(protocol, true);
            for chunk in wire.as_bytes().chunks(7) {
                observer.feed(chunk);
            }
            let got = observer.finish(true);
            assert_eq!(got.http_status, Some(502));
            assert_eq!(got.status, "failure");
            assert_eq!(got.error_code.as_deref(), expected);
            let expected_message = serde_json::from_str::<serde_json::Value>(body).unwrap();
            assert_eq!(
                got.error_message.as_deref(),
                expected_message
                    .pointer("/error/message")
                    .or_else(|| expected_message.get("message"))
                    .and_then(|v| v.as_str())
            );
        }
    }
}

#[test]
fn error_message_preserves_line_breaks_and_full_text() {
    let message = format!(
        "  Validation rejected\n{}  ",
        "Diagnostic detail. ".repeat(40)
    );
    let body = serde_json::json!({"code": "InvalidRequest", "message": message});
    let body = body.to_string();
    let wire = format!(
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut observer = ResponseObserver::new("chat_completions", true);
    observer.feed(wire.as_bytes());
    let result = observer.finish(true);
    assert_eq!(result.error_code.as_deref(), Some("InvalidRequest"));
    assert_eq!(result.error_message.as_deref(), Some(message.as_str()));
}

#[test]
fn completed_chat_stream_without_usage_is_success_with_unknown_tokens() {
    let data = "data: {\"id\":\"chatcmpl-example\",\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let got = observe("chat_completions", &chunked(data));
    assert_eq!(got.status, "success");
    assert_eq!((got.input_tokens, got.output_tokens), (None, None));
}

#[test]
fn observes_non_streaming_messages_and_responses_from_gateway_shapes() {
    let cases = [
        (
            "messages",
            r#"{"id":"msg-1","type":"message","stop_reason":"end_turn","usage":{"input_tokens":5,"output_tokens":3}}"#,
        ),
        (
            "responses",
            r#"{"id":"resp-1","status":"completed","usage":{"input_tokens":5,"output_tokens":3}}"#,
        ),
    ];
    for (protocol, body) in cases {
        let wire = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut o = ResponseObserver::new(protocol, false);
        for piece in wire.as_bytes().chunks(3) {
            o.feed(piece);
        }
        let got = o.finish(true);
        assert_eq!(got.status, "success");
        assert_eq!((got.input_tokens, got.output_tokens), (Some(5), Some(3)));
    }
}

#[test]
fn informational_response_does_not_replace_final_http_status() {
    let body = r#"{"choices":[{"finish_reason":"stop"}]}"#;
    let wire = format!(
        "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let mut o = ResponseObserver::new("chat_completions", false);
    for slice in wire.as_bytes().chunks(7) {
        o.feed(slice);
    }
    let result = o.finish(true);
    assert_eq!(
        (result.http_status, result.status.as_str()),
        (Some(200), "success")
    );
}

#[test]
fn message_delta_keeps_previously_reported_cache_usage() {
    let data = "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":8,\"cache_read_input_tokens\":2}}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"input_tokens\":8,\"output_tokens\":4}}\n\ndata: {\"type\":\"message_stop\"}\n\n";
    let got = observe("messages", &chunked(data));
    assert_eq!((got.input_tokens, got.output_tokens), (Some(10), Some(4)));
}

#[test]
fn responses_output_limit_is_a_terminal_response() {
    let body = r#"{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":3,"output_tokens":4}}"#;
    let wire = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let mut o = ResponseObserver::new("responses", false);
    o.feed(wire.as_bytes());
    assert_eq!(o.finish(true).status, "success");
    let data = "data: {\"type\":\"response.incomplete\",\"response\":{\"status\":\"incomplete\",\"incomplete_details\":{\"reason\":\"max_output_tokens\"},\"usage\":{\"input_tokens\":3,\"output_tokens\":4}}}\n\n";
    let result = observe("responses", &chunked(data));
    assert_eq!(
        (result.status.as_str(), result.output_tokens),
        ("success", Some(4))
    );
}

#[test]
fn records_only_real_stream_text_or_reasoning_as_proxy_output() {
    let empty = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(empty.first_output_ms, None);
    assert_eq!(empty.last_output_ms, None);
    let value = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\"thinking\"}}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"answer\"}}]}\n\ndata: [DONE]\n\n",
        ),
    );
    assert!(value.first_output_ms.is_some());
    assert!(value.last_output_ms >= value.first_output_ms);
}

#[test]
fn detects_effective_output_for_responses_and_messages_without_counting_metadata() {
    for (protocol, events) in [
        (
            "responses",
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"visible\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":2,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n",
        ),
        (
            "messages",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"visible\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
    ] {
        let result = observe(protocol, &chunked(events));
        assert_eq!(result.status, "success");
        assert!(
            result.first_output_ms.is_some(),
            "{protocol} output was not observed"
        );
        assert!(result.last_output_ms.is_some());
    }
    let role_only = observe(
        "messages",
        &chunked(
            "data: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
    );
    assert_eq!(role_only.first_output_ms, None);
}

#[test]
fn responses_multiple_output_items_do_not_mix_token_speed() {
    let events = "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"a\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"delta\":\"b\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":3,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n";
    let got = observe("responses", &chunked(events));
    assert!(got.first_output_ms.is_some());
    assert_eq!(got.last_output_ms, None);
}

#[test]
fn http_failure_body_does_not_create_output_timings() {
    for (status, body) in [
        (503, ""),
        (503, "service temporarily unavailable"),
        (429, "rate limited"),
    ] {
        let response = format!(
            "HTTP/1.1 {status} Error\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut observer = ResponseObserver::new("chat_completions", true);
        observer.feed(response.as_bytes());
        let got = observer.finish(true);
        assert_eq!(got.status, "failure");
        assert_eq!(got.first_output_ms, None);
        assert_eq!(got.last_output_ms, None);
    }
}

#[test]
fn three_protocols_preserve_usage_evidence_and_report_specific_output_issues() {
    let chat = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\"thought\",\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":2}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(chat.output_tokens, Some(3));
    assert!(chat.last_output_ms.is_some());
    let responses = observe(
        "responses",
        &chunked(
            "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"reasoning\",\"encrypted_content\":\"opaque\"}}\n\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"delta\":\"hi\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":3,\"output_tokens_details\":{\"reasoning_tokens\":2}}}}\n\n",
        ),
    );
    assert_eq!(responses.output_tokens, Some(3));
    assert!(responses.last_output_ms.is_some());
    let messages = observe(
        "messages",
        &chunked(
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"hi\"}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
    );
    assert_eq!(messages.output_tokens, Some(3));
    assert!(messages.last_output_ms.is_some());
    let tool = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(tool.first_output_ms, None);
    assert_eq!(tool.last_output_ms, None);
    let audio = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"audio\":{\"data\":\"opaque\"}}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert!(audio.first_output_ms.is_some());
    assert_eq!(audio.last_output_ms, None);
    let custom_tool = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"custom\":{\"input\":\"opaque\"}}]}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(custom_tool.output_tokens, Some(3));
    assert!(custom_tool.first_output_ms.is_some());
    assert_eq!(custom_tool.last_output_ms, custom_tool.first_output_ms);
    let redacted = observe(
        "messages",
        &chunked(
            "data: {\"type\":\"content_block_start\",\"content_block\":{\"type\":\"redacted_thinking\",\"data\":\"opaque\"}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
    );
    assert_eq!(redacted.output_tokens, Some(3));
    assert_eq!(redacted.first_output_ms, None);
    assert_eq!(redacted.last_output_ms, None);
}

#[test]
fn unverifiable_choice_and_content_shapes_are_reported() {
    for event in [
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"hi\"}]}}]}\n\n",
    ] {
        let events = format!(
            "{event}data: {{\"choices\":[],\"usage\":{{\"completion_tokens\":3,\"completion_tokens_details\":{{\"reasoning_tokens\":0}}}}}}\n\ndata: [DONE]\n\n"
        );
        let response = observe("chat_completions", &chunked(&events));
        assert_eq!(response.last_output_ms, None);
        assert_eq!(response.output_tokens, Some(3));
    }
}

#[test]
fn response_item_identity_change_cannot_be_mixed_even_with_same_index() {
    let events = "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"one\",\"delta\":\"a\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"two\",\"delta\":\"b\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":3,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n";
    let result = observe("responses", &chunked(events));
    assert!(result.first_output_ms.is_some());
    assert_eq!(result.last_output_ms, None);
    assert_eq!(result.output_tokens, Some(3));
}

#[test]
fn latest_output_total_is_kept_when_reasoning_details_disappear() {
    let events = "data: {\"choices\":[],\"usage\":{\"completion_tokens\":2,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":5,\"completion_tokens_details\":null}}\n\ndata: [DONE]\n\n";
    let result = observe("chat_completions", &chunked(events));
    assert_eq!(result.output_tokens, Some(5));
}

#[test]
fn output_usage_before_last_visible_delta_is_kept_for_rate() {
    let events = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"b\"}}]}\n\ndata: [DONE]\n\n";
    let result = observe("chat_completions", &chunked(events));
    assert_eq!(result.status, "success");
    assert_eq!(result.output_tokens, Some(3));
    assert!(result.last_output_ms.is_some());
}

#[test]
fn only_text_and_thinking_are_timed_in_all_three_streaming_protocols() {
    for (protocol, metadata, delta, content, terminal) in [
        (
            "chat_completions",
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"name":"check","arguments":""}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"正文"}}]}"#,
            "[DONE]",
        ),
        (
            "responses",
            r#"{"type":"response.output_item.added","item":{"type":"function_call","arguments":""}}"#,
            r#"{"type":"response.function_call_arguments.delta","output_index":0,"delta":"{}"}"#,
            r#"{"type":"response.reasoning_text.delta","output_index":0,"delta":"思考"}"#,
            r#"{"type":"response.completed"}"#,
        ),
        (
            "messages",
            r#"{"type":"content_block_start","content_block":{"type":"tool_use","input":{}}}"#,
            r#"{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{}"}}"#,
            r#"{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"思考"}}"#,
            r#"{"type":"message_stop"}"#,
        ),
    ] {
        let without_arguments = observe(
            protocol,
            &chunked(&format!("data: {metadata}\n\ndata: {terminal}\n\n")),
        );
        assert_eq!(without_arguments.first_output_ms, None, "{protocol}");
        let result = observe(
            protocol,
            &chunked(&format!(
                "data: {metadata}\n\ndata: {delta}\n\ndata: {terminal}\n\n"
            )),
        );
        assert_eq!(result.status, "success", "{protocol}");
        assert_eq!(result.first_output_ms, None, "{protocol}");
        assert_eq!(result.last_output_ms, None, "{protocol}");

        let mut mixed = ResponseObserver::new(protocol, true);
        mixed.feed(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n");
        mixed.feed(format!("data: {metadata}\n\ndata: {delta}\n\n").as_bytes());
        std::thread::sleep(std::time::Duration::from_millis(2));
        mixed.feed(format!("data: {content}\n\n").as_bytes());
        std::thread::sleep(std::time::Duration::from_millis(2));
        mixed.feed(format!("data: {delta}\n\ndata: {terminal}\n\n").as_bytes());

        let with_content = mixed.finish(true);
        assert_eq!(with_content.status, "success", "{protocol}");
        assert!(
            with_content.first_output_ms.is_some_and(|ms| ms >= 2),
            "{protocol}: tool parameters must not start timing",
        );
        assert_eq!(
            with_content.first_output_ms, with_content.last_output_ms,
            "{protocol}: tool parameters must not extend the timed interval",
        );
    }
}
