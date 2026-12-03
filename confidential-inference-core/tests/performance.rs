use confidential_inference_core::call_log::{
    CallFilter, CallLog, CallObservation, CallStart, CallUpdate,
};
use std::time::{SystemTime, UNIX_EPOCH};

fn start_fixture(log: &CallLog, expected: &str, call: CallStart) -> Result<(), String> {
    assert_eq!(log.reserve_client(call)?, expected);
    Ok(())
}

#[test]
fn rolling_window_buckets_align_to_the_query_end() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let width = 300_000;
    let end = now.div_euclid(width) * width - width + 120_000;
    let start = end - 2 * width;
    let path = std::env::temp_dir().join(format!(
        "confidential-inference-performance-rolling-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(path).unwrap();
    for (index, at) in [start - 1, start, end - width - 1, end - width, end - 1, end]
        .into_iter()
        .enumerate()
    {
        start_fixture(
            &log,
            &(index + 1).to_string(),
            CallStart {
                model: Some("model-a".into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: at,
            },
        )
        .unwrap();
    }

    let result = log
        .performance(
            &CallFilter {
                from_ms: Some(start),
                to_ms: Some(end),
                ..Default::default()
            },
            width,
        )
        .unwrap();
    let buckets = result
        .buckets
        .iter()
        .map(|b| (b.start_ms, b.running))
        .collect::<Vec<_>>();
    assert_eq!(result.running, 4);
    assert_eq!(buckets, vec![(start, 2), (end - width, 2)]);
}

#[test]
fn statistics_count_requests_and_do_not_use_list_only_filters() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let path = std::env::temp_dir().join(format!(
        "confidential-inference-performance-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(path).unwrap();
    for i in 0..12 {
        let id = (i + 1).to_string();
        start_fixture(
            &log,
            &id,
            CallStart {
                model: Some("model-a".into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: now - 3000 + i * 10,
            },
        )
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
                http_status: None,
                input_tokens: None,
                output_tokens: (i < 3).then_some(101),
                error_code: None,
                error_message: None,
                observation: if i < 3 {
                    let first = (i + 1) * 100;
                    CallObservation {
                        ttft_ms: Some(first),
                        first_output_ms: Some(first),
                        last_output_ms: Some(2100),
                        timing_observed: true,
                        output_issue: None,
                    }
                } else {
                    CallObservation::default()
                },
            })
            .unwrap();
        }
    }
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
        log.get("1").unwrap().unwrap().ttft_ms,
        Some(100),
        "旧单次代理相对时延应继续可用"
    );
    assert_eq!(result.proxy_tps.p50, Some(100_000.0 / 1900.0));
    assert_eq!(result.proxy_tps.samples, 3);
    assert_eq!(result.proxy_itl.p50, Some(19.0));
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
        "confidential-inference-unknown-performance-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(path).unwrap();
    start_fixture(
        &log,
        "1",
        CallStart {
            model: None,
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: now,
        },
    )
    .unwrap();
    log.finish(CallUpdate {
        id: "1".into(),
        status: "interrupted".into(),
        finished_at_ms: now,
        http_status: None,
        input_tokens: None,
        output_tokens: None,
        observation: CallObservation::default(),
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
fn rate_groups_unusable_inputs_in_storage_details_and_overview() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let path = std::env::temp_dir().join(format!(
        "confidential-inference-rate-reasons-{}-{now}.sqlite",
        std::process::id()
    ));
    let log = CallLog::open(&path).unwrap();
    for (name, tokens, first, last, issue, timing_unobserved, stream) in [
        ("1", None, Some(10), Some(30), None, false, true),
        ("2", Some(5), Some(10), Some(30), None, true, true),
        (
            "3",
            Some(5),
            Some(10),
            Some(30),
            Some("output_usage_unavailable"),
            false,
            true,
        ),
        ("4", Some(5), Some(10), Some(10), None, false, true),
        ("5", Some(1), Some(10), Some(30), None, false, true),
        ("6", Some(5), None, None, None, false, true),
        (
            "7",
            Some(5),
            Some(10),
            Some(30),
            Some("output_interval_unavailable"),
            false,
            true,
        ),
        ("8", Some(5), Some(10), Some(30), None, false, false),
    ] {
        start_fixture(
            &log,
            name,
            CallStart {
                model: None,
                api_path: "/v1/messages".into(),
                stream,
                started_at_ms: now - 10,
            },
        )
        .unwrap();
        log.finish(CallUpdate {
            id: name.into(),
            status: "success".into(),
            finished_at_ms: now,
            http_status: Some(200),
            input_tokens: None,
            output_tokens: tokens,
            error_code: None,
            error_message: None,
            observation: CallObservation {
                ttft_ms: first,
                first_output_ms: first,
                last_output_ms: last,
                timing_observed: !timing_unobserved,
                output_issue: issue.map(str::to_owned),
            },
        })
        .unwrap();
    }
    log.flush().unwrap();
    drop(log);
    let log = CallLog::open(&path).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    for (name, expected) in [
        ("1", "output_usage_unavailable"),
        ("2", "output_interval_unavailable"),
        ("3", "output_usage_unavailable"),
        ("4", "output_interval_unavailable"),
        ("5", "output_usage_unavailable"),
        ("6", "output_interval_unavailable"),
        ("7", "output_interval_unavailable"),
        ("8", "not_stream"),
    ] {
        let stored: String = db
            .query_row(
                "SELECT rate_unavailable_reason FROM calls WHERE id=?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, expected, "{name}");
        assert_eq!(
            log.get(name).unwrap().unwrap().rate.reason.as_deref(),
            Some(expected),
            "{name}"
        );
    }
    let summary = log.performance(&CallFilter::default(), 60_000).unwrap();
    assert_eq!(summary.proxy_tps.samples, 0);
    assert_eq!(summary.proxy_itl.samples, 0);
    assert_eq!(
        summary.rate_excluded,
        [
            ("output_usage_unavailable".into(), 3),
            ("output_interval_unavailable".into(), 4),
            ("not_stream".into(), 1),
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(summary.buckets[0].rate_excluded, summary.rate_excluded);
}
