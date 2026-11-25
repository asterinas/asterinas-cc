use tngui_core::call_observer::ResponseObserver;

fn chunked(events: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:X}\r\n{}\r\n0\r\n\r\n", events.len(), events).into_bytes()
}
fn observe(protocol: &str, wire: &[u8]) -> tngui_core::call_observer::ObservedResponse {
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
    let data = "event: error\ndata: {\"type\":\"error\",\"error\":{\"message\":\"private content\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let got = observe("messages", &chunked(data));
    assert_eq!(got.status, "failure");
    assert!(!got.error_message.unwrap().contains("private content"));
}

#[test]
fn keeps_safe_upstream_request_id_without_copying_untrusted_header_text() {
    let mut o = ResponseObserver::new("chat_completions", false);
    let body = r#"{"choices":[{"finish_reason":"stop"}]}"#;
    let wire = format!(
        "HTTP/1.1 200 OK\r\nX-Request-Id: req-abc_123\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    o.feed(wire.as_bytes());
    assert_eq!(
        o.finish(true).upstream_request_id.as_deref(),
        Some("req-abc_123")
    );
    let mut o = ResponseObserver::new("chat_completions", false);
    let wire = format!(
        "HTTP/1.1 200 OK\r\nX-Request-Id: secret with spaces\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    o.feed(wire.as_bytes());
    assert_eq!(o.finish(true).upstream_request_id, None);
}

#[test]
fn compressed_or_oversized_response_is_reported_as_unknown() {
    let mut o = ResponseObserver::new("chat_completions", false);
    o.feed(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 4\r\n\r\ndata");
    assert_eq!(o.finish(true).status, "unknown");
}

#[test]
fn upstream_request_id_never_echoes_a_request_credential() {
    let mut o = ResponseObserver::new("chat_completions", false);
    o.protect_credentials(vec!["sk-secret-123".into()]);
    let body = r#"{"choices":[{"finish_reason":"stop"}]}"#;
    let wire = format!(
        "HTTP/1.1 200 OK\r\nX-Request-Id: sk-secret-123\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    o.feed(wire.as_bytes());
    assert_eq!(o.finish(true).upstream_request_id, None);
}

#[test]
fn records_response_ids_from_all_three_stream_protocols() {
    let chat = "data: {\"id\":\"chatcmpl-123\",\"choices\":[{\"delta\":{}}]}\n\ndata: [DONE]\n\n";
    let messages = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg-123\",\"usage\":{\"input_tokens\":4,\"output_tokens\":0}}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let responses = "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp-123\",\"usage\":{\"input_tokens\":4,\"output_tokens\":2}}}\n\n";
    for (protocol, data, expected) in [
        ("chat_completions", chat, "chatcmpl-123"),
        ("messages", messages, "msg-123"),
        ("responses", responses, "resp-123"),
    ] {
        assert_eq!(
            observe(protocol, &chunked(data))
                .upstream_response_id
                .as_deref(),
            Some(expected)
        );
    }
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
fn captures_safe_structured_error_from_json_when_stream_was_requested() {
    let body = r#"{"error":{"type":"BadRequestError","code":400,"message":"private prompt must not be stored"}}"#;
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
    let message = got.error_message.unwrap();
    assert!(message.contains("BadRequestError"));
    assert!(!message.contains("private prompt"));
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
            "data: {\"choices\":[{\"delta\":{\"reasoning\":\"thinking\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"answer\"}}]}\n\ndata: [DONE]\n\n",
        ),
    );
    assert!(value.first_output_ms.is_some());
    assert!(value.last_output_ms >= value.first_output_ms);
}

#[test]
fn captures_explicit_reasoning_usage_without_inventing_missing_values() {
    let known = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(known.output_reasoning_tokens, Some(0));
    let absent = observe(
        "chat_completions",
        &chunked("data: {\"choices\":[],\"usage\":{\"completion_tokens\":3}}\n\ndata: [DONE]\n\n"),
    );
    assert_eq!(absent.output_reasoning_tokens, None);
}

#[test]
fn tool_output_cannot_be_counted_as_visible_text_throughput() {
    let events = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"arguments\":\"abc\"}}]}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":10,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n";
    let got = observe("chat_completions", &chunked(events));
    assert_eq!(got.output_reasoning_tokens, Some(0));
    assert_eq!(got.rate_output_issue.as_deref(), Some("tool_output"));
}

#[test]
fn detects_effective_output_for_responses_and_messages_without_counting_metadata() {
    for (protocol, events) in [
        (
            "responses",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"visible\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":2,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n",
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
    assert_eq!(got.output_reasoning_tokens, Some(0));
    assert_eq!(got.rate_output_issue.as_deref(), Some("multiple_outputs"));
}

#[test]
fn http_failure_body_does_not_make_no_output_observation_unknown() {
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
        assert!(
            got.timing_observed,
            "HTTP 503 is not model output even if body is not JSON"
        );
        assert_eq!(got.first_output_ms, None);
    }
}

#[test]
fn three_protocols_preserve_usage_evidence_and_report_specific_output_issues() {
    let chat = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(chat.output_tokens, Some(3));
    assert_eq!(chat.output_reasoning_tokens, Some(0));
    assert_eq!(chat.rate_output_issue, None);
    let responses = observe(
        "responses",
        &chunked(
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"hi\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":3,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n",
        ),
    );
    assert_eq!(responses.output_tokens, Some(3));
    assert_eq!(responses.output_reasoning_tokens, Some(0));
    assert_eq!(responses.rate_output_issue, None);
    let messages = observe(
        "messages",
        &chunked(
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"hi\"}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
    );
    assert_eq!(messages.output_tokens, Some(3));
    assert_eq!(messages.output_reasoning_tokens, None);
    assert_eq!(messages.rate_output_issue, None);
    let tool = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(tool.output_reasoning_tokens, Some(0));
    assert_eq!(tool.rate_output_issue.as_deref(), Some("tool_output"));
    let audio = observe(
        "chat_completions",
        &chunked(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"audio\":{\"data\":\"opaque\"}}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: [DONE]\n\n",
        ),
    );
    assert_eq!(
        audio.rate_output_issue.as_deref(),
        Some("unobserved_output")
    );
    let redacted = observe(
        "messages",
        &chunked(
            "data: {\"type\":\"content_block_start\",\"content_block\":{\"type\":\"redacted_thinking\",\"data\":\"opaque\"}}\n\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":3}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        ),
    );
    assert_eq!(
        redacted.rate_output_issue.as_deref(),
        Some("hidden_reasoning")
    );
}

#[test]
fn unverifiable_choice_and_reasoning_shapes_are_never_treated_as_text_only() {
    let cases = [
        (
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "output_identity_unverified",
        ),
        (
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"hi\"}]}}]}\n\n",
            "unobserved_output",
        ),
        (
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"thinking\"}}]}\n\n",
            "reasoning_unverified",
        ),
    ];
    for (event, expected) in cases {
        let events = format!(
            "{event}data: {{\"choices\":[],\"usage\":{{\"completion_tokens\":3,\"completion_tokens_details\":{{\"reasoning_tokens\":0}}}}}}\n\ndata: [DONE]\n\n"
        );
        let response = observe("chat_completions", &chunked(&events));
        assert_eq!(response.rate_output_issue.as_deref(), Some(expected));
        assert_eq!(response.output_tokens, Some(3));
    }
}

#[test]
fn response_item_identity_change_cannot_be_mixed_even_with_same_index() {
    let events = "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"one\",\"delta\":\"a\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"item_id\":\"two\",\"delta\":\"b\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"output_tokens\":3,\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n";
    let result = observe("responses", &chunked(events));
    assert_eq!(
        result.rate_output_issue.as_deref(),
        Some("multiple_outputs")
    );
    assert_eq!(result.output_tokens, Some(3));
}

#[test]
fn reasoning_breakdown_must_match_the_same_output_usage_update() {
    let events = "data: {\"choices\":[],\"usage\":{\"completion_tokens\":2,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":5,\"completion_tokens_details\":null}}\n\ndata: [DONE]\n\n";
    let result = observe("chat_completions", &chunked(events));
    assert_eq!(result.output_tokens, Some(5));
    assert_eq!(
        result.output_reasoning_tokens, None,
        "上一个用量帧的明细不能证明后一个累计值"
    );
}

#[test]
fn output_usage_before_last_visible_delta_cannot_prove_final_coverage() {
    let events = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"completion_tokens\":3,\"completion_tokens_details\":{\"reasoning_tokens\":0}}}\n\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"b\"}}]}\n\ndata: [DONE]\n\n";
    let result = observe("chat_completions", &chunked(events));
    assert_eq!(result.output_tokens, Some(3));
    assert_eq!(result.output_reasoning_tokens, Some(0));
    assert_eq!(
        result.rate_output_issue.as_deref(),
        Some("usage_before_last_output")
    );
}
