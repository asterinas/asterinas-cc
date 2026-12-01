use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tngui_core::call_log::{CallFilter, CallLog, CallStart, CallUpdate};

fn temporary_db() -> std::path::PathBuf {
    static NEXT_DB_ID: AtomicU64 = AtomicU64::new(0);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = NEXT_DB_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "tngui-call-log-{}-{nonce}-{id}.sqlite",
        std::process::id()
    ))
}

#[test]
fn historical_models_are_local_distinct_and_exact_filter_does_not_mix_names() {
    let log = CallLog::open(temporary_db()).unwrap();
    for (id, model) in [("a", "model-a"), ("b", "model-ab"), ("c", "model-a")] {
        log.start(CallStart {
            id: id.into(),
            model: Some(model.into()),
            protocol: "chat_completions".into(),
            stream: true,
            started_at_ms: 1,
        })
        .unwrap();
    }
    log.flush().unwrap();
    assert_eq!(log.list_models().unwrap(), vec!["model-a", "model-ab"]);
    let filter: CallFilter =
        serde_json::from_value(serde_json::json!({"model":"model-a","model_exact":true})).unwrap();
    assert_eq!(log.list(&filter).unwrap().total, 2);
    assert_eq!(log.performance(&filter, 60_000).unwrap().running, 2);
}

#[test]
fn list_query_matches_id_or_model_before_pagination() {
    let log = CallLog::open(temporary_db()).unwrap();
    for (id, model) in [
        ("id-alpha", "other"),
        ("id-beta", "alpha-model"),
        ("id-gamma", "other"),
    ] {
        log.start(CallStart {
            id: id.into(),
            model: Some(model.into()),
            protocol: "chat_completions".into(),
            stream: true,
            started_at_ms: 1,
        })
        .unwrap();
    }
    log.flush().unwrap();
    let filter: CallFilter =
        serde_json::from_value(serde_json::json!({"list_query":"alpha","limit":1})).unwrap();
    let page = log.list(&filter).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.window_total, 3);
    assert_eq!(log.performance(&filter, 60_000).unwrap().running, 3);
    let second = log
        .list(&CallFilter {
            offset: Some(1),
            ..filter
        })
        .unwrap();
    assert_eq!(second.total, 2);
    assert_eq!(second.items.len(), 1);
    assert_ne!(page.items[0].id, second.items[0].id);
}

#[test]
fn window_counts_ignore_list_filters() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for (id, status) in [
        ("one", "success"),
        ("two", "failure"),
        ("three", "cancelled"),
        ("four", "interrupted"),
    ] {
        log.start(CallStart {
            id: id.into(),
            model: Some("model-a".into()),
            protocol: "chat_completions".into(),
            stream: true,
            started_at_ms: now,
        })
        .unwrap();
        log.finish(CallUpdate {
            id: id.into(),
            status: status.into(),
            finished_at_ms: now + 1,
            duration_ms: 1,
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
    log.flush().unwrap();
    let page = log
        .list(&CallFilter {
            model: Some("model-a".into()),
            status: Some("failure".into()),
            request_id: Some("two".into()),
            ..Default::default()
        })
        .unwrap();
    let value = serde_json::to_value(page).unwrap();
    assert_eq!(value["total"], 1);
    assert_eq!(value["window_total"], 4);
    assert_eq!(value["window_success"], 1);
    assert_eq!(value["window_failure"], 2);
    let failed = log
        .list(&CallFilter {
            status: Some("failure".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(failed.total, 2, "失败筛选应包含中断");
}

#[test]
fn token_sources_come_from_observed_usage() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    log.start(CallStart {
        id: "one".into(),
        model: None,
        protocol: "chat_completions".into(),
        stream: true,
        started_at_ms: now,
    })
    .unwrap();
    log.finish(CallUpdate {
        id: "one".into(),
        status: "success".into(),
        finished_at_ms: now + 1,
        duration_ms: 1,
        http_status: Some(200),
        upstream_request_id: None,
        upstream_response_id: None,
        input_tokens: Some(10),
        output_tokens: None,
        input_token_source: Some("upstream_usage".into()),
        output_token_source: None,
        error_code: None,
        error_message: None,
    })
    .unwrap();
    log.flush().unwrap();
    let value = serde_json::to_value(log.get("one").unwrap().unwrap()).unwrap();
    assert_eq!(value["input_token_source"], "upstream_usage");
    assert!(value["output_token_source"].is_null());
}

#[test]
fn persists_a_call_across_reopen_without_storing_request_content() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let schema: String = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name='calls'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!schema.contains("attempt_number"));
    assert!(!schema.contains("logical_call_id"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    log.start(CallStart {
        id: "local-1".into(),
        model: Some("model-a".into()),
        protocol: "chat_completions".into(),
        stream: true,
        started_at_ms: now - 800,
    })
    .unwrap();
    log.finish(CallUpdate {
        id: "local-1".into(),
        status: "success".into(),
        finished_at_ms: now,
        duration_ms: 800,
        http_status: Some(200),
        upstream_request_id: None,
        upstream_response_id: None,
        input_tokens: Some(12),
        output_tokens: Some(5),
        input_token_source: Some("upstream_usage".into()),
        output_token_source: Some("upstream_usage".into()),
        error_code: None,
        error_message: None,
    })
    .unwrap();
    log.flush().unwrap();
    drop(log);
    let reopened = CallLog::open(&path).unwrap();
    let page = reopened.list(&CallFilter::default()).unwrap();
    assert_eq!(page.total, 1);
    let row = &page.items[0];
    assert_eq!(row.id, "local-1");
    assert_eq!(row.model.as_deref(), Some("model-a"));
    assert_eq!(row.status, "success");
    assert_eq!(row.http_status, Some(200));
    assert_eq!(row.input_tokens, Some(12));
    assert_eq!(row.output_tokens, Some(5));
    assert_eq!(row.duration_ms, Some(800));
    drop(reopened);
    let _ = std::fs::remove_file(path);
}

#[test]
fn filters_records_without_treating_missing_tokens_as_zero() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    for (id, model) in [("a", "model-a"), ("b", "model-b")] {
        log.start(CallStart {
            id: id.into(),
            model: Some(model.into()),
            protocol: "messages".into(),
            stream: false,
            started_at_ms: 1000,
        })
        .unwrap();
    }
    log.finish(CallUpdate {
        id: "a".into(),
        status: "failure".into(),
        finished_at_ms: 2000,
        duration_ms: 1000,
        http_status: Some(503),
        upstream_request_id: None,
        upstream_response_id: None,
        input_tokens: None,
        output_tokens: None,
        input_token_source: None,
        output_token_source: None,
        error_code: Some("http_error".into()),
        error_message: Some("上游返回错误".into()),
    })
    .unwrap();
    log.flush().unwrap();
    let page = log
        .list(&CallFilter {
            model: Some("model-a".into()),
            status: Some("failure".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].input_tokens, None);
    assert_eq!(page.items[0].output_tokens, None);
    assert_eq!(log.get("b").unwrap().unwrap().status, "running");
    drop(log);
    let _ = std::fs::remove_file(path);
}

#[cfg(unix)]
#[test]
fn reopens_dead_process_calls_as_interrupted_without_touching_live_calls() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for id in ["stale", "live"] {
        log.start(CallStart {
            id: id.into(),
            model: None,
            protocol: "responses".into(),
            stream: true,
            started_at_ms: now,
        })
        .unwrap();
    }
    log.flush().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE calls SET owner_pid = 2147483647 WHERE id='stale'",
        [],
    )
    .unwrap();
    drop(conn);
    let reopened = CallLog::open(&path).unwrap();
    assert_eq!(
        reopened.get("stale").unwrap().unwrap().status,
        "interrupted"
    );
    assert_eq!(reopened.get("live").unwrap().unwrap().status, "running");
}

#[test]
fn cleans_expired_finished_calls_on_startup_but_keeps_running_and_recent() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let day = 24 * 60 * 60 * 1000;
    for id in [
        "old",
        "recent",
        "long-running",
        "recently-finished",
        "interrupted",
    ] {
        log.start(CallStart {
            id: id.into(),
            model: None,
            protocol: "messages".into(),
            stream: false,
            started_at_ms: now,
        })
        .unwrap();
    }
    for id in ["old", "recent", "recently-finished"] {
        log.finish(CallUpdate {
            id: id.into(),
            status: "success".into(),
            finished_at_ms: now,
            duration_ms: 0,
            http_status: Some(200),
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
    log.flush().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE calls SET started_at_ms=?1, finished_at_ms=?1 WHERE id='old'",
        [now - 31 * day],
    )
    .unwrap();
    conn.execute(
        "UPDATE calls SET started_at_ms=?1, finished_at_ms=?1 WHERE id='recent'",
        [now - 29 * day],
    )
    .unwrap();
    conn.execute(
        "UPDATE calls SET started_at_ms=?1 WHERE id IN ('long-running', 'recently-finished')",
        [now - 31 * day],
    )
    .unwrap();
    conn.execute("UPDATE calls SET started_at_ms=?1,status='interrupted',finished_at_ms=NULL WHERE id='interrupted'", [now-31*day]).unwrap();
    drop(conn);
    let reopened = CallLog::open(&path).unwrap();
    reopened.flush().unwrap();
    assert!(reopened.get("old").unwrap().is_none());
    assert!(reopened.get("interrupted").unwrap().is_none());
    for id in ["recent", "long-running", "recently-finished"] {
        assert!(reopened.get(id).unwrap().is_some(), "{id} should remain");
    }
}

#[test]
fn expired_records_are_removed_in_multiple_background_batches() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    log.flush().unwrap();
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let tx = conn.transaction().unwrap();
    for n in 0..505 {
        tx.execute("INSERT INTO calls (id,protocol,stream,started_at_ms,status,finished_at_ms) VALUES (?1,'messages',0,0,'success',0)", [format!("old-{n}")]).unwrap();
    }
    tx.commit().unwrap();
    drop(conn);
    let reopened = CallLog::open(&path).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        if reopened.list(&CallFilter::default()).unwrap().total == 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cleanup did not complete its second batch"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn persists_proxy_output_timing_and_preserves_missing_values() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    for id in ["with-output", "without-output"] {
        log.start(CallStart {
            id: id.into(),
            model: Some("model".into()),
            protocol: "chat_completions".into(),
            stream: true,
            started_at_ms: 1000,
        })
        .unwrap();
    }
    log.set_output_observation("with-output".into(), Some(123), Some(456), true, None, None)
        .unwrap();
    log.flush().unwrap();
    drop(log);
    let log = CallLog::open(&path).unwrap();
    let stored = log.get("with-output").unwrap().unwrap();
    assert_eq!(stored.ttft_ms, Some(123));
    let without_output = log.get("without-output").unwrap().unwrap();
    assert_eq!(without_output.ttft_ms, None);
}
