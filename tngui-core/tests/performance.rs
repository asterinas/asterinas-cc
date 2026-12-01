use std::time::{SystemTime, UNIX_EPOCH};
use tngui_core::call_log::{CallFilter, CallLog, CallStart, CallUpdate};

#[test]
fn statistics_count_requests_and_do_not_use_list_only_filters() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let path = std::env::temp_dir().join(format!(
        "tngui-performance-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(path).unwrap();
    for i in 0..12 {
        let id = format!("call-{i}");
        log.start(CallStart {
            id: id.clone(),
            model: Some("model-a".into()),
            protocol: "chat_completions".into(),
            stream: true,
            started_at_ms: now - 3000 + i * 10,
        })
        .unwrap();
        if i < 11 {
            log.finish(CallUpdate {
                id,
                status: if i < 8 {
                    "success"
                } else if i < 10 {
                    "failure"
                } else {
                    "cancelled"
                }
                .into(),
                finished_at_ms: now - 1000,
                duration_ms: 1000,
                http_status: None,
                upstream_request_id: None,
                upstream_response_id: None,
                input_tokens: None,
                output_tokens: None,
                input_token_source: None,
                output_token_source: None,
                error_code: None,
                error_message: None,
            })
            .unwrap();
        }
    }
    log.set_output_observation("call-0".into(), Some(100), Some(2100), true, Some(0), None)
        .unwrap();
    log.finish(CallUpdate {
        id: "call-0".into(),
        status: "success".into(),
        finished_at_ms: now - 1,
        duration_ms: 3000,
        http_status: Some(200),
        upstream_request_id: None,
        upstream_response_id: None,
        input_tokens: None,
        output_tokens: Some(101),
        input_token_source: None,
        output_token_source: Some("upstream_usage".into()),
        error_code: None,
        error_message: None,
    })
    .unwrap();
    // A missing or non-zero reasoning breakdown must not be treated as visible-token throughput.
    log.set_output_observation("call-1".into(), Some(200), Some(2100), true, None, None)
        .unwrap();
    log.set_output_observation("call-2".into(), Some(300), Some(2100), true, Some(5), None)
        .unwrap();
    log.flush().unwrap();
    let result = log
        .performance(
            &CallFilter {
                from_ms: Some(now - 10_000),
                to_ms: Some(now),
                model: Some("model-a".into()),
                request_id: Some("does-not-match".into()),
                status: Some("failure".into()),
                ..Default::default()
            },
            1000,
        )
        .unwrap();
    assert_eq!(
        (
            result.success,
            result.failure,
            result.cancelled,
            result.running
        ),
        (8, 2, 1, 1)
    );
    assert_eq!(result.success_rate, Some(80.0));
    assert_eq!(result.ttft.p50, Some(200.0));
    assert_eq!(result.ttft.p95, Some(300.0));
    assert_eq!(result.ttft.samples, 3);
    assert_eq!(
        log.get("call-0").unwrap().unwrap().ttft_ms,
        Some(100),
        "旧单次代理相对时延应继续可用"
    );
    assert_eq!(result.proxy_tps.p50, Some(50.0));
    assert_eq!(result.proxy_tps.samples, 1);
    assert_eq!(result.proxy_itl.p50, Some(20.0));
    assert_eq!(result.buckets.iter().map(|b| b.success).sum::<u64>(), 8);
    let empty = log
        .performance(
            &CallFilter {
                model: Some("not-present".into()),
                ..Default::default()
            },
            1000,
        )
        .unwrap();
    assert_eq!(empty.success_rate, None);
    assert_eq!(empty.ttft.p50, None);
}

#[test]
fn unknown_outcome_after_process_exit_does_not_inflate_failure_rate() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let path = std::env::temp_dir().join(format!(
        "tngui-unknown-performance-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(path).unwrap();
    log.start(CallStart {
        id: "unknown".into(),
        model: None,
        protocol: "chat_completions".into(),
        stream: true,
        started_at_ms: now,
    })
    .unwrap();
    log.finish(CallUpdate {
        id: "unknown".into(),
        status: "interrupted".into(),
        finished_at_ms: now,
        duration_ms: 1,
        http_status: None,
        upstream_request_id: None,
        upstream_response_id: None,
        input_tokens: None,
        output_tokens: None,
        input_token_source: None,
        output_token_source: None,
        error_code: Some("process_stopped".into()),
        error_message: None,
    })
    .unwrap();
    log.flush().unwrap();
    let stats = log.performance(&CallFilter::default(), 60_000).unwrap();
    assert_eq!(
        (stats.failure, stats.unknown, stats.success_rate),
        (0, 1, None)
    );
    assert_eq!(log.list(&CallFilter::default()).unwrap().window_failure, 0);
    assert_eq!(
        log.list(&CallFilter {
            status: Some("failure".into()),
            ..Default::default()
        })
        .unwrap()
        .total,
        0
    );
}

#[test]
fn rate_reports_specific_missing_evidence() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let path = std::env::temp_dir().join(format!(
        "tngui-rate-reasons-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(path).unwrap();
    for (name, tokens, reasoning, first, last, issue, timing_unobserved, stream) in [
        (
            "usage",
            None,
            Some(0),
            Some(10),
            Some(30),
            None,
            false,
            true,
        ),
        (
            "unobserved",
            Some(5),
            Some(0),
            Some(10),
            Some(30),
            None,
            true,
            true,
        ),
        (
            "thinking",
            Some(5),
            None,
            Some(10),
            Some(30),
            None,
            false,
            true,
        ),
        (
            "interval",
            Some(5),
            Some(0),
            Some(10),
            Some(10),
            None,
            false,
            true,
        ),
        (
            "single",
            Some(1),
            Some(0),
            Some(10),
            Some(30),
            None,
            false,
            true,
        ),
        ("timing", Some(5), Some(0), None, None, None, false, true),
        (
            "tool",
            Some(5),
            Some(0),
            Some(10),
            Some(30),
            Some("tool_output"),
            false,
            true,
        ),
        (
            "nonstream",
            Some(5),
            Some(0),
            Some(10),
            Some(30),
            None,
            false,
            false,
        ),
    ] {
        log.start(CallStart {
            id: name.into(),
            model: None,
            protocol: "messages".into(),
            stream,
            started_at_ms: now - 10,
        })
        .unwrap();
        log.finish(CallUpdate {
            id: name.into(),
            status: "success".into(),
            finished_at_ms: now,
            duration_ms: 10,
            http_status: Some(200),
            upstream_request_id: None,
            upstream_response_id: None,
            input_tokens: None,
            output_tokens: tokens,
            input_token_source: None,
            output_token_source: tokens.map(|_| "upstream_usage".into()),
            error_code: None,
            error_message: None,
        })
        .unwrap();
        log.set_output_observation(
            name.into(),
            first,
            last,
            !timing_unobserved,
            reasoning,
            issue.map(str::to_owned),
        )
        .unwrap();
    }
    log.flush().unwrap();
    for (name, expected) in [
        ("usage", "missing_usage"),
        ("unobserved", "output_evidence_missing"),
        ("thinking", "reasoning_breakdown_missing"),
        ("interval", "insufficient_output_interval"),
        ("single", "insufficient_output_tokens"),
        ("timing", "missing_output_timing"),
        ("tool", "tool_output"),
        ("nonstream", "not_stream"),
    ] {
        assert_eq!(
            log.get(name).unwrap().unwrap().rate.reason.as_deref(),
            Some(expected),
            "{name}"
        );
        assert_eq!(
            log.performance(&CallFilter::default(), 60_000)
                .unwrap()
                .rate_excluded
                .get(expected),
            Some(&1)
        );
    }
}
