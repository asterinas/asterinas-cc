use confidential_inference_core::call_log::{
    CallFilter, CallLog, CallObservation, CallStart, CallUpdate,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn start_fixture(log: &CallLog, expected: &str, call: CallStart) -> Result<(), String> {
    assert_eq!(log.reserve_client(call)?, expected);
    Ok(())
}

fn temporary_db() -> std::path::PathBuf {
    static NEXT_DB_ID: AtomicU64 = AtomicU64::new(0);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = NEXT_DB_ID.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "confidential-inference-call-log-{}-{nonce}-{id}.sqlite",
        std::process::id()
    ))
}

#[test]
fn reopening_legacy_logs_preserves_new_ttft_values_after_migration() {
    let path = temporary_db();
    drop(CallLog::open_with_retention_days(&path, None).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "ALTER TABLE calls DROP COLUMN ttft_elapsed_ms;
         ALTER TABLE calls DROP COLUMN output_before_retry;
         INSERT INTO calls (source, api_path, is_stream, started_at_epoch_ms, status,
                            output_tokens, first_output_elapsed_ms, last_output_elapsed_ms)
         VALUES ('client_ui', '/v1/chat/completions', 1, 1000, 'success', 11, 20, 50);",
    )
    .unwrap();
    drop(db);

    let log = CallLog::open_with_retention_days(&path, None).unwrap();
    assert_eq!(log.get("1").unwrap().unwrap().ttft_ms, Some(20));
    start_fixture(
        &log,
        "2",
        CallStart {
            model: None,
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: 2000,
        },
    )
    .unwrap();
    log.finish(CallUpdate {
        id: "2".into(),
        status: "success".into(),
        finished_at_ms: 2100,
        http_status: Some(200),
        input_tokens: None,
        output_tokens: Some(11),
        error_code: None,
        error_message: None,
        observation: CallObservation {
            first_content_ms: Some(125),
            first_output_ms: Some(25),
            last_output_ms: Some(75),
        },
    })
    .unwrap();
    log.flush().unwrap();
    drop(log);

    let log = CallLog::open_with_retention_days(&path, None).unwrap();
    assert_eq!(log.get("1").unwrap().unwrap().ttft_ms, Some(20));
    let retried = log.get("2").unwrap().unwrap();
    assert_eq!(retried.ttft_ms, Some(125));
    assert_eq!(retried.rate.tps, Some(200.0));
}

#[test]
fn historical_models_are_local_distinct_and_exact_filter_does_not_mix_names() {
    let log = CallLog::open(temporary_db()).unwrap();
    for (id, model) in [("1", "model-a"), ("2", "model-ab"), ("3", "model-a")] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: Some(model.into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: 1,
            },
        )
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
    for (id, model) in [("1", "other"), ("2", "model-1"), ("3", "other")] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: Some(model.into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: 1,
            },
        )
        .unwrap();
    }
    log.flush().unwrap();
    let filter: CallFilter =
        serde_json::from_value(serde_json::json!({"list_query":"1","limit":1})).unwrap();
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
        ("1", "success"),
        ("2", "failure"),
        ("3", "cancelled"),
        ("4", "interrupted"),
    ] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: Some("model-a".into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: now,
            },
        )
        .unwrap();
        log.finish(CallUpdate {
            observation: CallObservation::default(),
            id: id.into(),
            status: status.into(),
            finished_at_ms: now + 1,
            http_status: None,
            input_tokens: None,
            output_tokens: None,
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
            request_id: Some("2".into()),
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
fn token_usage_preserves_zero_and_unknown_without_source_fields() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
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
        observation: CallObservation::default(),
        id: "1".into(),
        status: "success".into(),
        finished_at_ms: now + 1,
        http_status: Some(200),
        input_tokens: Some(0),
        output_tokens: None,
        error_code: None,
        error_message: None,
    })
    .unwrap();
    log.flush().unwrap();
    let value = serde_json::to_value(log.get("1").unwrap().unwrap()).unwrap();
    assert_eq!(value["input_tokens"], 0);
    assert!(value["output_tokens"].is_null());
    assert!(value.get("input_token_source").is_none());
    assert!(value.get("output_token_source").is_none());
}

#[test]
fn persists_a_call_across_reopen_without_storing_request_content() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let columns = conn
        .prepare("PRAGMA table_info(calls)")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    for name in [
        "attempt_number",
        "logical_call_id",
        "duration_ms",
        "upstream_response_id",
        "upstream_request_id",
        "input_token_source",
        "output_token_source",
        "output_reasoning_tokens",
        "proxy_timing_observed",
        "rate_output_issue",
        "stream",
    ] {
        assert!(
            !columns.iter().any(|column| column == name),
            "unexpected column {name}"
        );
    }
    assert_eq!(
        columns,
        [
            "id",
            "source",
            "model",
            "api_path",
            "is_stream",
            "started_at_epoch_ms",
            "finished_at_epoch_ms",
            "status",
            "http_status",
            "input_tokens",
            "output_tokens",
            "first_output_elapsed_ms",
            "last_output_elapsed_ms",
            "ttft_elapsed_ms",
            "output_before_retry",
            "error_code",
            "error_message",
            "owner_pid",
        ]
    );
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    start_fixture(
        &log,
        "1",
        CallStart {
            model: Some("model-a".into()),
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: now - 800,
        },
    )
    .unwrap();
    log.finish(CallUpdate {
        observation: CallObservation::default(),
        id: "1".into(),
        status: "success".into(),
        finished_at_ms: now,
        http_status: Some(200),
        input_tokens: Some(12),
        output_tokens: Some(5),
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
    assert_eq!(row.id, "1");
    assert_eq!(row.model.as_deref(), Some("model-a"));
    assert_eq!(row.status, "success");
    assert_eq!(row.http_status, Some(200));
    assert_eq!(row.input_tokens, Some(12));
    assert_eq!(row.output_tokens, Some(5));
    assert_eq!(row.duration_ms, Some(800));
    assert_eq!(
        reopened.get(&row.id).unwrap().unwrap().duration_ms,
        Some(800)
    );
    drop(reopened);
    let _ = std::fs::remove_file(path);
}

#[test]
fn queue_pressure_preserves_finish_and_cancel_for_existing_calls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("calls.sqlite3");
    let log = CallLog::open(&path).unwrap();
    let call = CallStart {
        model: Some("model-a".into()),
        api_path: "/v1/chat/completions".into(),
        stream: true,
        started_at_ms: 1000,
    };
    let filler = log.reserve_client(call.clone()).unwrap();
    let finished_id = log.reserve_client(call.clone()).unwrap();
    let cancelled_id = log.reserve_client(call.clone()).unwrap();
    let completion = CallUpdate {
        id: filler,
        status: "success".into(),
        finished_at_ms: 1200,
        http_status: Some(200),
        input_tokens: Some(3),
        output_tokens: Some(7),
        error_code: None,
        error_message: None,
        observation: CallObservation::default(),
    };

    let mut db = rusqlite::Connection::open(&path).unwrap();
    let write_lock = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    for _ in 0..1100 {
        let _ = log.finish(completion.clone());
    }
    let finish = log.finish(CallUpdate {
        id: finished_id.clone(),
        ..completion
    });
    let cancel = log.mark_cancelled(cancelled_id.clone());
    let reserve = log.reserve_client(call);
    write_lock.rollback().unwrap();

    assert_eq!(finish, Ok(()));
    assert_eq!(cancel, Ok(()));
    assert_eq!(reserve.unwrap_err(), "日志采集队列已满");
    log.flush().unwrap();

    let finished = log.get(&finished_id).unwrap().unwrap();
    assert_eq!(finished.status, "success");
    assert_eq!(finished.output_tokens, Some(7));
    assert_eq!(finished.finished_at_ms, Some(1200));
    assert_eq!(log.get(&cancelled_id).unwrap().unwrap().status, "cancelled");
    let collection = log.status();
    assert_eq!(
        (collection.write_failures, collection.dropped_events),
        (0, 1)
    );
}

#[test]
fn cancelled_call_clears_error_fields_even_when_the_proxy_finishes_later() {
    let dir = tempfile::tempdir().unwrap();
    let log = CallLog::open(dir.path().join("calls.sqlite3")).unwrap();
    let id = log
        .reserve_client(CallStart {
            model: Some("model-a".into()),
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: 1000,
        })
        .unwrap();
    let cancelled = CallUpdate {
        id: id.clone(),
        status: "cancelled".into(),
        finished_at_ms: 2000,
        http_status: Some(502),
        input_tokens: None,
        output_tokens: None,
        error_code: Some("HttpCipherTextBadResponse".into()),
        error_message: Some("Upstream returned 401 Unauthorized".into()),
        observation: CallObservation::default(),
    };
    log.finish(cancelled.clone()).unwrap();
    log.flush().unwrap();
    let row = log.get(&id).unwrap().unwrap();
    assert_eq!(row.status, "cancelled");
    assert_eq!((row.error_code, row.error_message), (None, None));

    log.finish(CallUpdate {
        status: "failure".into(),
        finished_at_ms: 3000,
        ..cancelled
    })
    .unwrap();
    log.flush().unwrap();
    let row = log.get(&id).unwrap().unwrap();
    assert_eq!(row.status, "cancelled");
    assert_eq!(row.finished_at_ms, Some(2000));
    assert_eq!((row.error_code, row.error_message), (None, None));
    let perf = log.performance(&CallFilter::default(), 60_000).unwrap();
    assert_eq!((perf.success, perf.failure, perf.cancelled), (0, 0, 1));
    assert_eq!(perf.success_rate, None);
}

#[test]
fn late_cancellation_preserves_completed_calls_and_their_statistics() {
    let dir = tempfile::tempdir().unwrap();
    let log = CallLog::open(dir.path().join("calls.sqlite3")).unwrap();
    for status in ["success", "failure"] {
        let id = log
            .reserve_client(CallStart {
                model: Some("model-a".into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: 1000,
            })
            .unwrap();
        log.finish(CallUpdate {
            id: id.clone(),
            status: status.into(),
            finished_at_ms: 2000,
            http_status: Some(200),
            input_tokens: None,
            output_tokens: None,
            error_code: None,
            error_message: None,
            observation: CallObservation::default(),
        })
        .unwrap();
        log.flush().unwrap();

        log.mark_cancelled(id.clone()).unwrap();
        log.flush().unwrap();
        let row = log.get(&id).unwrap().unwrap();
        assert_eq!(row.status, status);
        assert_eq!(row.finished_at_ms, Some(2000));
    }
    let stats = log.performance(&CallFilter::default(), 60_000).unwrap();
    assert_eq!((stats.success, stats.failure, stats.cancelled), (1, 1, 0));
}

#[test]
fn filters_records_without_treating_missing_tokens_as_zero() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    for (id, model) in [("1", "model-a"), ("2", "model-b")] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: Some(model.into()),
                api_path: "/v1/messages".into(),
                stream: false,
                started_at_ms: 1000,
            },
        )
        .unwrap();
    }
    log.finish(CallUpdate {
        observation: CallObservation::default(),
        id: "1".into(),
        status: "failure".into(),
        finished_at_ms: 2000,
        http_status: Some(503),
        input_tokens: None,
        output_tokens: None,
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
    assert_eq!(log.get("2").unwrap().unwrap().status, "running");
    drop(log);
    let _ = std::fs::remove_file(path);
}

#[cfg(unix)]
#[test]
fn reopens_dead_process_calls_with_unknown_result_without_touching_live_calls() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for id in ["1", "2"] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: None,
                api_path: "/v1/responses".into(),
                stream: true,
                started_at_ms: now,
            },
        )
        .unwrap();
    }
    log.flush().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("UPDATE calls SET owner_pid = 2147483647 WHERE id='1'", [])
        .unwrap();
    drop(conn);
    let reopened = CallLog::open(&path).unwrap();
    let recovered = reopened.get("1").unwrap().unwrap();
    assert_eq!(recovered.status, "unknown");
    assert_eq!(recovered.error_code, None);
    assert_eq!(reopened.get("2").unwrap().unwrap().status, "running");
}

#[test]
fn cleans_expired_calls_by_start_time_regardless_of_status() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let day = 24 * 60 * 60 * 1000;
    for id in ["1", "2", "3", "4", "5", "6"] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: None,
                api_path: "/v1/messages".into(),
                stream: false,
                started_at_ms: now,
            },
        )
        .unwrap();
    }
    for id in ["1", "2", "4"] {
        log.finish(CallUpdate {
            observation: CallObservation::default(),
            id: id.into(),
            status: "success".into(),
            finished_at_ms: now,
            http_status: Some(200),
            input_tokens: None,
            output_tokens: None,
            error_code: None,
            error_message: None,
        })
        .unwrap();
    }
    log.flush().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE calls SET started_at_epoch_ms=?1, finished_at_epoch_ms=?1 WHERE id='1'",
        [now - 31 * day],
    )
    .unwrap();
    conn.execute(
        "UPDATE calls SET started_at_epoch_ms=?1, finished_at_epoch_ms=?1 WHERE id='2'",
        [now - 29 * day],
    )
    .unwrap();
    conn.execute(
        "UPDATE calls SET started_at_epoch_ms=?1 WHERE id IN ('3', '4')",
        [now - 31 * day],
    )
    .unwrap();
    conn.execute(
        "UPDATE calls SET started_at_epoch_ms=?1,status='unknown',finished_at_epoch_ms=NULL WHERE id='5'",
        [now - 31 * day],
    )
    .unwrap();
    drop(conn);
    let reopened = CallLog::open(&path).unwrap();
    reopened.flush().unwrap();
    for id in ["1", "3", "4", "5"] {
        assert!(reopened.get(id).unwrap().is_none(), "{id} should expire");
    }
    assert_eq!(reopened.get("2").unwrap().unwrap().status, "success");
    assert_eq!(reopened.get("6").unwrap().unwrap().status, "running");

    log.finish(CallUpdate {
        id: "3".into(),
        status: "success".into(),
        finished_at_ms: now,
        http_status: Some(200),
        input_tokens: None,
        output_tokens: None,
        error_code: None,
        error_message: None,
        observation: CallObservation::default(),
    })
    .unwrap();
    log.flush().unwrap();
    assert!(log.get("3").unwrap().is_none());
    assert_eq!(log.status().write_failures, 0);
}

#[test]
fn shrinking_retention_cleans_multiple_batches_without_reopening() {
    let path = temporary_db();
    let log = CallLog::open_with_retention_days(&path, Some(60)).unwrap();
    log.flush().unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let day = 24 * 60 * 60 * 1000;
    let mut conn = rusqlite::Connection::open(&path).unwrap();
    let tx = conn.transaction().unwrap();
    for age in std::iter::repeat_n(40, 505).chain([6]) {
        tx.execute(
            "INSERT INTO calls (api_path,is_stream,started_at_epoch_ms,status) VALUES ('/v1/messages',0,?1,'running')",
            [now - age * day],
        ).unwrap();
    }
    tx.commit().unwrap();
    drop(conn);

    let reopened = CallLog::open_with_retention_days(&path, Some(60)).unwrap();
    reopened.flush().unwrap();
    assert_eq!(reopened.list(&CallFilter::default()).unwrap().total, 506);
    assert!(reopened.set_retention_days(Some(6)).is_err());
    reopened.set_retention_days(Some(7)).unwrap();
    reopened.flush().unwrap();
    assert_eq!(reopened.list(&CallFilter::default()).unwrap().total, 6);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        if reopened.list(&CallFilter::default()).unwrap().total == 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cleanup did not complete its second batch"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(reopened.get("506").unwrap().is_some());
}

#[test]
fn disabled_cleanup_preserves_old_records_and_reenabling_cleans_them() {
    let path = temporary_db();
    let log = CallLog::open_with_retention_days(&path, None).unwrap();
    start_fixture(
        &log,
        "1",
        CallStart {
            model: None,
            api_path: "/v1/messages".into(),
            stream: false,
            started_at_ms: 0,
        },
    )
    .unwrap();
    log.flush().unwrap();
    drop(log);

    let reopened = CallLog::open_with_retention_days(&path, None).unwrap();
    reopened.flush().unwrap();
    assert!(reopened.get("1").unwrap().is_some());

    reopened.set_retention_days(Some(7)).unwrap();
    reopened.flush().unwrap();
    assert!(reopened.get("1").unwrap().is_none());
}

#[test]
fn persists_proxy_output_timing_and_preserves_missing_values() {
    let path = temporary_db();
    let log = CallLog::open(&path).unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    for id in ["1", "2"] {
        start_fixture(
            &log,
            &id,
            CallStart {
                model: Some("model".into()),
                api_path: "/v1/chat/completions".into(),
                stream: true,
                started_at_ms: now - 500,
            },
        )
        .unwrap();
    }
    log.finish(CallUpdate {
        id: "1".into(),
        status: "success".into(),
        finished_at_ms: now,
        http_status: Some(200),
        input_tokens: None,
        output_tokens: None,
        error_code: None,
        error_message: None,
        observation: CallObservation {
            first_content_ms: Some(123),
            first_output_ms: Some(123),
            last_output_ms: Some(456),
        },
    })
    .unwrap();
    log.flush().unwrap();
    drop(log);
    let log = CallLog::open(&path).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let (started, finished, first, last): (i64, i64, i64, i64) = db
        .query_row(
            "SELECT started_at_epoch_ms, finished_at_epoch_ms, first_output_elapsed_ms,
                    last_output_elapsed_ms FROM calls WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!((started, finished), (now - 500, now));
    assert_eq!((first, last), (123, 456));
    let stored = log.get("1").unwrap().unwrap();
    assert_eq!(stored.ttft_ms, Some(123));
    let without_output = log.get("2").unwrap().unwrap();
    assert_eq!(without_output.ttft_ms, None);
}
#[test]
fn sqlite_allocates_ids_without_reusing_deleted_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("calls.sqlite3");
    let log = CallLog::open(&path).unwrap();
    let call = CallStart {
        model: Some("model".into()),
        api_path: "/v1/chat/completions".into(),
        stream: true,
        started_at_ms: 0,
    };
    let first = log.reserve_client(call.clone()).unwrap();
    assert_eq!(first, "1");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("DELETE FROM calls", []).unwrap();
    let second = log.reserve_client(call).unwrap();
    assert_eq!(second, "2");
    assert!(log.get(&first).unwrap().is_none());
    assert_eq!(log.get(&second).unwrap().unwrap().id, "2");
}

#[test]
fn duration_is_unknown_without_ordered_timestamps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("calls.sqlite3");
    let log = CallLog::open(&path).unwrap();
    let id = log
        .reserve_client(CallStart {
            model: None,
            api_path: "/v1/chat/completions".into(),
            stream: true,
            started_at_ms: 1000,
        })
        .unwrap();
    assert_eq!(log.get(&id).unwrap().unwrap().duration_ms, None);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE calls SET status='success', finished_at_epoch_ms=999 WHERE id=?1",
        [&id],
    )
    .unwrap();
    assert_eq!(log.get(&id).unwrap().unwrap().duration_ms, None);
}
