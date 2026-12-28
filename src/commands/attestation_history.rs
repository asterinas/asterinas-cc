//! 远程证明对比历史与证据原文的本机存储。
//!
//! 独立 SQLite 库，位于应用数据目录；与调用日志、设置缓存互不影响。证据只包含
//! 原始签名 EAR、参考值文档原文与报告，绝不包含证明记录服务或参考值服务的访问凭据。
//! 报告是派生数据（可从原文重算），原文才是事后复核所依赖的证据。

use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;
use tauri::Manager;

/// 保留的记录条数上限；超出后按完成时间淘汰最旧的记录。
pub(crate) const MAX_RECORDS: i64 = 100;
/// 单份参考值文档原文的保存上限；超出时只留标识与条目数。
pub(crate) const MAX_DOCUMENT_BYTES: usize = 8 * 1024 * 1024;
/// 历史库文件名。
const DATABASE_FILE: &str = "attestation_history.sqlite3";

/// 历史库读写锁：命令调用频率极低，串行化即可避免并发写冲突。
static HISTORY_LOCK: StdMutex<()> = StdMutex::new(());

const SCHEMA: &str = r"
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS corim_documents (
    digest              TEXT PRIMARY KEY,
    corim_id            TEXT NOT NULL,
    layer               TEXT NOT NULL,
    entries             INTEGER NOT NULL,
    bytes               BLOB,
    original_size       INTEGER NOT NULL,
    first_seen_epoch_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS trace_reports (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    started_at_epoch_ms  INTEGER NOT NULL,
    finished_at_epoch_ms INTEGER NOT NULL,
    trigger              TEXT NOT NULL,
    nonce                TEXT NOT NULL,
    reference_mode       TEXT NOT NULL,
    reference_source     TEXT NOT NULL,
    expected_hops        INTEGER,
    observed_hops        INTEGER NOT NULL,
    verdict              TEXT NOT NULL,
    counts_json          TEXT NOT NULL,
    ears_json            TEXT NOT NULL,
    report_json          TEXT NOT NULL,
    derived_from         INTEGER REFERENCES trace_reports(id) ON DELETE SET NULL,
    recheck_kind         TEXT
);
CREATE INDEX IF NOT EXISTS idx_trace_reports_finished
    ON trace_reports(finished_at_epoch_ms DESC);
CREATE TABLE IF NOT EXISTS trace_report_documents (
    report_id INTEGER NOT NULL REFERENCES trace_reports(id) ON DELETE CASCADE,
    digest    TEXT NOT NULL REFERENCES corim_documents(digest),
    PRIMARY KEY (report_id, digest)
);
";

/// 一份被使用的参考值文档原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredDocument {
    /// Document identifier reported by the parsed document.
    pub corim_id: String,
    /// Layer the document belongs to.
    pub layer: String,
    /// Number of comparable entries.
    pub entries: usize,
    /// Raw document bytes; retained only while below the size limit.
    pub bytes: Vec<u8>,
}

/// 一条待写入的对比记录。
///
/// 结构体本身不含任何凭据字段：写库只接受这个类型，从类型层面阻断把整个请求
/// 结构体序列化进来的路径。
#[derive(Debug, Clone)]
pub(crate) struct NewReport {
    pub started_at_epoch_ms: i64,
    pub finished_at_epoch_ms: i64,
    /// `manual` for user-triggered comparisons, `scheduled` for the periodic scheduler.
    pub trigger: String,
    pub nonce: String,
    pub reference_mode: String,
    pub reference_source: String,
    pub expected_hops: Option<usize>,
    pub observed_hops: usize,
    pub verdict: String,
    pub counts: Value,
    pub ears: Vec<StoredEar>,
    pub report: Value,
    pub documents: Vec<StoredDocument>,
    /// Record this one re-checks, when produced by replay or re-check.
    pub derived_from: Option<i64>,
    /// `replay` or `current_baseline`, when produced by a re-check.
    pub recheck_kind: Option<String>,
}

/// 一条存档的签名 EAR。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredEar {
    pub attestation_id: String,
    pub app_name: String,
    pub created_at: String,
    pub token: String,
}

/// 列表行；不含原文与报告，避免列表页把大字段读出来。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ReportSummary {
    pub id: i64,
    pub started_at_epoch_ms: i64,
    pub finished_at_epoch_ms: i64,
    pub trigger: String,
    pub reference_mode: String,
    pub reference_source: String,
    pub expected_hops: Option<i64>,
    pub observed_hops: i64,
    pub verdict: String,
    pub derived_from: Option<i64>,
    pub recheck_kind: Option<String>,
    /// Whether every document of this record kept its raw bytes.
    pub replayable: bool,
}

/// 一条记录及其存档的参考值原文：`(文档标识, 原始字节)`。
pub(crate) type ArchivedDocuments = Vec<(String, Vec<u8>)>;

/// 详情；含完整报告与原始 EAR。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ReportDetail {
    #[serde(flatten)]
    pub summary: ReportSummary,
    pub nonce: String,
    pub ears: Vec<StoredEar>,
    pub report: Value,
}

/// 历史库路径。
pub(crate) fn database_path(dir: &Path) -> PathBuf {
    dir.join(DATABASE_FILE)
}

fn open(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|error| format!("打开证明历史库失败: {error}"))?;
    conn.execute_batch(SCHEMA)
        .map_err(|error| format!("初始化证明历史库失败: {error}"))?;
    Ok(conn)
}

/// 打开历史库；目录不存在时先创建。
pub(crate) fn open_database(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建证明历史目录失败: {error}"))?;
    }
    open(path)
}

fn app_data_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|error| format!("取 app_data_dir 失败: {error}"))
}

/// 写入一条记录并返回其主键。
///
/// 同一事务内完成：参考值文档按内容摘要去重、记录与文档建立关联、超出上限的最旧
/// 记录被淘汰、无关联的文档原文被回收。
pub(crate) fn insert_report(conn: &mut Connection, record: &NewReport) -> Result<i64, String> {
    let tx = conn
        .transaction()
        .map_err(|error| format!("开启证明历史事务失败: {error}"))?;

    tx.execute(
        "INSERT INTO trace_reports (
            started_at_epoch_ms, finished_at_epoch_ms, trigger, nonce, reference_mode,
            reference_source, expected_hops, observed_hops, verdict, counts_json,
            ears_json, report_json, derived_from, recheck_kind
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            record.started_at_epoch_ms,
            record.finished_at_epoch_ms,
            record.trigger,
            record.nonce,
            record.reference_mode,
            record.reference_source,
            record.expected_hops.map(|hops| hops as i64),
            record.observed_hops as i64,
            record.verdict,
            record.counts.to_string(),
            serde_json::to_string(&record.ears)
                .map_err(|error| format!("序列化 EAR 原文失败: {error}"))?,
            record.report.to_string(),
            record.derived_from,
            record.recheck_kind,
        ],
    )
    .map_err(|error| format!("写入证明记录失败: {error}"))?;
    let report_id = tx.last_insert_rowid();

    for document in &record.documents {
        let digest = trace_recheck::document_digest(&document.bytes);
        let retained = document.bytes.len() <= MAX_DOCUMENT_BYTES;
        tx.execute(
            "INSERT INTO corim_documents (
                digest, corim_id, layer, entries, bytes, original_size, first_seen_epoch_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(digest) DO NOTHING",
            params![
                digest,
                document.corim_id,
                document.layer,
                document.entries as i64,
                retained.then_some(document.bytes.as_slice()),
                document.bytes.len() as i64,
                record.finished_at_epoch_ms,
            ],
        )
        .map_err(|error| format!("写入参考值文档失败: {error}"))?;
        tx.execute(
            "INSERT OR IGNORE INTO trace_report_documents (report_id, digest) VALUES (?1, ?2)",
            params![report_id, digest],
        )
        .map_err(|error| format!("关联参考值文档失败: {error}"))?;
    }

    tx.execute(
        "UPDATE trace_reports SET derived_from = NULL WHERE derived_from IN (
            SELECT id FROM trace_reports
            ORDER BY finished_at_epoch_ms DESC, id DESC
            LIMIT -1 OFFSET ?1
         )",
        params![MAX_RECORDS],
    )
    .map_err(|error| format!("解除旧证明记录引用失败: {error}"))?;
    tx.execute(
        "DELETE FROM trace_reports WHERE id IN (
            SELECT id FROM trace_reports
            ORDER BY finished_at_epoch_ms DESC, id DESC
            LIMIT -1 OFFSET ?1
         )",
        params![MAX_RECORDS],
    )
    .map_err(|error| format!("淘汰旧证明记录失败: {error}"))?;
    recycle_unreferenced(&tx)?;

    tx.commit()
        .map_err(|error| format!("提交证明历史事务失败: {error}"))?;
    Ok(report_id)
}

fn recycle_unreferenced(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM corim_documents
         WHERE digest NOT IN (SELECT digest FROM trace_report_documents)",
        [],
    )
    .map_err(|error| format!("回收参考值文档失败: {error}"))?;
    Ok(())
}

const SUMMARY_SELECT: &str = "SELECT
    r.id, r.started_at_epoch_ms, r.finished_at_epoch_ms, r.trigger,
    r.reference_mode, r.reference_source, r.expected_hops, r.observed_hops, r.verdict,
    r.derived_from, r.recheck_kind,
    NOT EXISTS (
        SELECT 1 FROM trace_report_documents d
        JOIN corim_documents c ON c.digest = d.digest
        WHERE d.report_id = r.id AND c.bytes IS NULL
    ) AS replayable
  FROM trace_reports r";

const DETAIL_SELECT: &str = "SELECT
    r.id, r.started_at_epoch_ms, r.finished_at_epoch_ms, r.trigger,
    r.reference_mode, r.reference_source, r.expected_hops, r.observed_hops, r.verdict,
    r.derived_from, r.recheck_kind,
    NOT EXISTS (
        SELECT 1 FROM trace_report_documents d
        JOIN corim_documents c ON c.digest = d.digest
        WHERE d.report_id = r.id AND c.bytes IS NULL
    ) AS replayable,
    r.nonce, r.ears_json, r.report_json
  FROM trace_reports r WHERE r.id = ?1";

fn summary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReportSummary> {
    Ok(ReportSummary {
        id: row.get(0)?,
        started_at_epoch_ms: row.get(1)?,
        finished_at_epoch_ms: row.get(2)?,
        trigger: row.get(3)?,
        reference_mode: row.get(4)?,
        reference_source: row.get(5)?,
        expected_hops: row.get(6)?,
        observed_hops: row.get(7)?,
        verdict: row.get(8)?,
        derived_from: row.get(9)?,
        recheck_kind: row.get(10)?,
        replayable: row.get(11)?,
    })
}

/// 按完成时间倒序列出记录摘要。
pub(crate) fn list(
    conn: &Connection,
    offset: i64,
    limit: i64,
) -> Result<Vec<ReportSummary>, String> {
    let sql = format!(
        "{SUMMARY_SELECT} ORDER BY r.finished_at_epoch_ms DESC, r.id DESC LIMIT ?1 OFFSET ?2"
    );
    let mut statement = conn
        .prepare(&sql)
        .map_err(|error| format!("查询证明历史失败: {error}"))?;
    let rows = statement
        .query_map(params![limit, offset], summary_from_row)
        .map_err(|error| format!("查询证明历史失败: {error}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| format!("读取证明历史失败: {error}"))
}

/// 记录总数。
pub(crate) fn total(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM trace_reports", [], |row| row.get(0))
        .map_err(|error| format!("统计证明历史失败: {error}"))
}

/// 完成时间最近的一条记录摘要。
pub(crate) fn latest(conn: &Connection) -> Result<Option<ReportSummary>, String> {
    let sql = format!("{SUMMARY_SELECT} ORDER BY r.finished_at_epoch_ms DESC, r.id DESC LIMIT 1");
    conn.query_row(&sql, [], summary_from_row)
        .optional()
        .map_err(|error| format!("读取最新证明记录失败: {error}"))
}

/// 完成时间最近的一条定期触发记录摘要。
pub(crate) fn latest_scheduled(conn: &Connection) -> Result<Option<ReportSummary>, String> {
    let sql = format!(
        "{SUMMARY_SELECT} WHERE r.trigger = 'scheduled' \
         ORDER BY r.finished_at_epoch_ms DESC, r.id DESC LIMIT 1"
    );
    conn.query_row(&sql, [], summary_from_row)
        .optional()
        .map_err(|error| format!("读取最新定期证明记录失败: {error}"))
}

/// 一条记录的完整内容。
pub(crate) fn get(conn: &Connection, id: i64) -> Result<Option<ReportDetail>, String> {
    conn.query_row(DETAIL_SELECT, params![id], |row| {
        let summary = summary_from_row(row)?;
        let nonce: String = row.get(12)?;
        let ears_json: String = row.get(13)?;
        let report_json: String = row.get(14)?;
        Ok((summary, nonce, ears_json, report_json))
    })
    .optional()
    .map_err(|error| format!("读取证明记录失败: {error}"))?
    .map(|(summary, nonce, ears_json, report_json)| {
        let ears: Vec<StoredEar> = serde_json::from_str(&ears_json)
            .map_err(|error| format!("解析存档 EAR 失败: {error}"))?;
        let report: Value = serde_json::from_str(&report_json)
            .map_err(|error| format!("解析存档报告失败: {error}"))?;
        Ok(ReportDetail {
            summary,
            nonce,
            ears,
            report,
        })
    })
    .transpose()
}

/// 记录使用过的参考值文档原文；缺少原文的文档不出现在结果里。
pub(crate) fn documents(conn: &Connection, id: i64) -> Result<ArchivedDocuments, String> {
    let mut statement = conn
        .prepare(
            "SELECT c.corim_id, c.bytes FROM trace_report_documents d
             JOIN corim_documents c ON c.digest = d.digest
             WHERE d.report_id = ?1 AND c.bytes IS NOT NULL
             ORDER BY c.corim_id",
        )
        .map_err(|error| format!("读取存档参考值失败: {error}"))?;
    let rows = statement
        .query_map(params![id], |row| {
            let corim_id: String = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            Ok((corim_id, bytes))
        })
        .map_err(|error| format!("读取存档参考值失败: {error}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| format!("读取存档参考值失败: {error}"))
}

/// 删除单条记录，并回收不再被引用的文档原文。
pub(crate) fn delete(conn: &mut Connection, id: i64) -> Result<(), String> {
    let tx = conn
        .transaction()
        .map_err(|error| format!("开启证明历史事务失败: {error}"))?;
    tx.execute(
        "UPDATE trace_reports SET derived_from = NULL WHERE derived_from = ?1",
        params![id],
    )
    .map_err(|error| format!("解除证明记录引用失败: {error}"))?;
    tx.execute("DELETE FROM trace_reports WHERE id = ?1", params![id])
        .map_err(|error| format!("删除证明记录失败: {error}"))?;
    recycle_unreferenced(&tx)?;
    tx.commit()
        .map_err(|error| format!("提交证明历史事务失败: {error}"))?;
    Ok(())
}

fn with_database_at<T>(
    dir: &Path,
    run: impl FnOnce(&mut Connection) -> Result<T, String>,
) -> Result<T, String> {
    let _guard = HISTORY_LOCK
        .lock()
        .map_err(|_| "证明历史库已锁定".to_string())?;
    let mut conn = open_database(&database_path(dir))?;
    run(&mut conn)
}

fn with_database<T>(
    app: &AppHandle,
    run: impl FnOnce(&mut Connection) -> Result<T, String>,
) -> Result<T, String> {
    with_database_at(&app_data_directory(app)?, run)
}

/// 在 `dir` 下的历史库写入一条记录；供对比命令在同一阻塞任务里调用。
pub(crate) fn append(dir: &Path, record: &NewReport) -> Result<i64, String> {
    with_database_at(dir, |conn| insert_report(conn, record))
}

/// 读取一条记录及其存档的参考值原文，供重放与复核使用。
pub(crate) fn load_for_recheck(
    dir: &Path,
    id: i64,
) -> Result<(ReportDetail, ArchivedDocuments), String> {
    with_database_at(dir, |conn| {
        let detail = get(conn, id)?.ok_or_else(|| format!("证明记录不存在: {id}"))?;
        let documents = documents(conn, id)?;
        Ok((detail, documents))
    })
}

async fn in_blocking_pool<T, F>(app: AppHandle, run: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(move || with_database(&app, run))
        .await
        .map_err(|error| format!("证明历史任务已中断: {error}"))?
}

/// 列出历史记录摘要，按完成时间倒序。
#[tauri::command]
pub(crate) async fn trace_history_list(
    app: AppHandle,
    offset: Option<i64>,
    limit: Option<i64>,
) -> Result<Vec<ReportSummary>, String> {
    let offset = offset.unwrap_or(0).max(0);
    let limit = limit.unwrap_or(50).clamp(1, MAX_RECORDS);
    in_blocking_pool(app, move |conn| list(conn, offset, limit)).await
}

/// 历史记录总数。
#[tauri::command]
pub(crate) async fn trace_history_total(app: AppHandle) -> Result<i64, String> {
    in_blocking_pool(app, |conn| total(conn)).await
}

/// 最新一条历史记录摘要。
#[tauri::command]
pub(crate) async fn trace_history_latest(app: AppHandle) -> Result<Option<ReportSummary>, String> {
    in_blocking_pool(app, |conn| latest(conn)).await
}

/// 最新一条定期触发的历史记录摘要；没有定期记录时返回空。
#[tauri::command]
pub(crate) async fn trace_history_latest_scheduled(
    app: AppHandle,
) -> Result<Option<ReportSummary>, String> {
    in_blocking_pool(app, |conn| latest_scheduled(conn)).await
}

/// 一条历史记录的完整内容。
#[tauri::command]
pub(crate) async fn trace_history_get(
    app: AppHandle,
    id: i64,
) -> Result<Option<ReportDetail>, String> {
    in_blocking_pool(app, move |conn| get(conn, id)).await
}

/// 删除单条历史记录。
#[tauri::command]
pub(crate) async fn trace_history_delete(app: AppHandle, id: i64) -> Result<(), String> {
    in_blocking_pool(app, move |conn| delete(conn, id)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct TempDatabase(PathBuf);

    impl TempDatabase {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("attestation-history-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn open(&self) -> Connection {
            open_database(&database_path(&self.0)).expect("open database")
        }

        fn file(&self) -> PathBuf {
            database_path(&self.0)
        }
    }

    impl Drop for TempDatabase {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn document(id: &str, entries: usize, seed: u8) -> StoredDocument {
        StoredDocument {
            corim_id: id.to_string(),
            layer: "platform".to_string(),
            entries,
            bytes: vec![seed; 8],
        }
    }

    fn record(finished_at: i64, documents: Vec<StoredDocument>) -> NewReport {
        NewReport {
            started_at_epoch_ms: finished_at - 1_000,
            finished_at_epoch_ms: finished_at,
            trigger: "manual".to_string(),
            nonce: format!("{finished_at:064x}"),
            reference_mode: "bundle".to_string(),
            reference_source: "/tmp/reference-bundle.tar.gz".to_string(),
            expected_hops: Some(2),
            observed_hops: 2,
            verdict: "pass".to_string(),
            counts: json!({"total": 3, "passed": 3}),
            ears: vec![StoredEar {
                attestation_id: format!("attestation-{finished_at}"),
                app_name: "tng".to_string(),
                created_at: "2026-12-14T00:00:00Z".to_string(),
                token: format!("token-{finished_at}"),
            }],
            report: json!({"schema": "tng-trace-report/v1"}),
            documents,
            derived_from: None,
            recheck_kind: None,
        }
    }

    #[test]
    fn creates_the_schema() {
        let db = TempDatabase::new("schema");
        let conn = db.open();

        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("collect");
        assert!(tables.contains(&"corim_documents".to_string()));
        assert!(tables.contains(&"trace_reports".to_string()));
        assert!(tables.contains(&"trace_report_documents".to_string()));

        let indexes: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("collect");
        assert!(indexes.contains(&"idx_trace_reports_finished".to_string()));
    }

    #[test]
    fn reuses_identical_documents() {
        let db = TempDatabase::new("dedupe");
        let mut conn = db.open();

        let first = insert_report(&mut conn, &record(1_000, vec![document("doc-a", 4, 0xaa)]))
            .expect("insert first");
        let second = insert_report(&mut conn, &record(2_000, vec![document("doc-a", 4, 0xaa)]))
            .expect("insert second");

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM corim_documents", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
        assert!(second > first);
        assert_eq!(documents(&conn, second).expect("documents").len(), 1);
    }

    #[test]
    fn oversized_documents_keep_only_their_identity() {
        let db = TempDatabase::new("oversized");
        let mut conn = db.open();

        let mut oversized = document("doc-large", 9, 0xbb);
        oversized.bytes = vec![0xbb; MAX_DOCUMENT_BYTES + 1];
        let id = insert_report(&mut conn, &record(1_000, vec![oversized])).expect("insert");

        let stored: Option<Vec<u8>> = conn
            .query_row("SELECT bytes FROM corim_documents", [], |row| row.get(0))
            .expect("query");
        assert!(stored.is_none());

        let summary = get(&conn, id).expect("get").expect("record");
        assert!(!summary.summary.replayable);
        assert!(documents(&conn, id).expect("documents").is_empty());
    }

    #[test]
    fn keeps_the_most_recent_records_only() {
        let db = TempDatabase::new("retention");
        let mut conn = db.open();

        for index in 0..MAX_RECORDS + 1 {
            let document = if index == 0 {
                document("doc-old", 1, 0x01)
            } else {
                document("doc-shared", 2, 0x02)
            };
            insert_report(&mut conn, &record(1_000 + index, vec![document])).expect("insert");
        }

        assert_eq!(total(&conn).expect("total"), MAX_RECORDS);
        let rows = list(&conn, 0, MAX_RECORDS).expect("list");
        assert_eq!(rows.len() as i64, MAX_RECORDS);
        assert!(
            rows.iter().all(|row| row.finished_at_epoch_ms > 1_000),
            "the oldest record must be evicted"
        );
        let documents: i64 = conn
            .query_row("SELECT COUNT(*) FROM corim_documents", [], |row| row.get(0))
            .expect("count");
        assert_eq!(documents, 1, "only the still-referenced document survives");
    }

    #[test]
    fn evicts_the_oldest_record_even_when_it_is_referenced() {
        let db = TempDatabase::new("evict-referenced");
        let mut conn = db.open();

        let oldest = insert_report(
            &mut conn,
            &record(1_000, vec![document("doc-old", 1, 0x01)]),
        )
        .expect("insert oldest");

        let mut derived = record(2_000, vec![document("doc-shared", 2, 0x02)]);
        derived.derived_from = Some(oldest);
        let derived_id = insert_report(&mut conn, &derived).expect("insert derived");

        for index in 1..MAX_RECORDS - 1 {
            insert_report(
                &mut conn,
                &record(3_000 + index, vec![document("doc-shared", 2, 0x02)]),
            )
            .expect("insert filler");
        }
        assert_eq!(total(&conn).expect("total"), MAX_RECORDS);

        insert_report(
            &mut conn,
            &record(9_000, vec![document("doc-shared", 2, 0x02)]),
        )
        .expect("insert 101st");

        assert_eq!(total(&conn).expect("total"), MAX_RECORDS);
        assert!(get(&conn, oldest).expect("get oldest").is_none());
        let derived = get(&conn, derived_id)
            .expect("get derived")
            .expect("derived record survives");
        assert_eq!(derived.summary.derived_from, None);
    }

    #[test]
    fn deletes_a_referenced_record_and_clears_the_reference() {
        let db = TempDatabase::new("delete-referenced");
        let mut conn = db.open();

        let original = insert_report(
            &mut conn,
            &record(1_000, vec![document("doc-a", 1, 0xaa)]),
        )
        .expect("insert original");
        let mut derived = record(2_000, vec![document("doc-b", 1, 0xbb)]);
        derived.derived_from = Some(original);
        let derived_id = insert_report(&mut conn, &derived).expect("insert derived");

        delete(&mut conn, original).expect("delete original");

        assert!(get(&conn, original).expect("get original").is_none());
        let derived = get(&conn, derived_id)
            .expect("get derived")
            .expect("derived record survives");
        assert_eq!(derived.summary.derived_from, None);
    }

    #[test]
    fn lists_newest_first_with_paging() {
        let db = TempDatabase::new("paging");
        let mut conn = db.open();

        for index in 0..3 {
            insert_report(
                &mut conn,
                &record(1_000 + index, vec![document("doc-a", 1, 0xaa)]),
            )
            .expect("insert");
        }

        let page = list(&conn, 0, 2).expect("list");
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].finished_at_epoch_ms, 1_002);
        assert_eq!(page[1].finished_at_epoch_ms, 1_001);

        let rest = list(&conn, 2, 2).expect("list");
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].finished_at_epoch_ms, 1_000);

        assert_eq!(
            latest(&conn)
                .expect("latest")
                .expect("record")
                .finished_at_epoch_ms,
            1_002
        );
    }

    #[test]
    fn latest_scheduled_ignores_manual_records() {
        let db = TempDatabase::new("latest-scheduled");
        let mut conn = db.open();

        assert!(
            latest_scheduled(&conn).expect("empty").is_none(),
            "没有定期记录时应返回空"
        );

        // 手动记录完成时间更晚，但不应被定期查询选中。
        let mut manual = record(3_000, vec![]);
        manual.trigger = "manual".to_string();
        insert_report(&mut conn, &manual).expect("manual");

        let mut older = record(1_000, vec![]);
        older.trigger = "scheduled".to_string();
        insert_report(&mut conn, &older).expect("older scheduled");

        let mut newer = record(2_000, vec![]);
        newer.trigger = "scheduled".to_string();
        let newer_id = insert_report(&mut conn, &newer).expect("newer scheduled");

        let latest = latest_scheduled(&conn).expect("latest").expect("record");
        assert_eq!(latest.id, newer_id);
        assert_eq!(latest.trigger, "scheduled");
    }

    #[test]
    fn deleting_one_record_keeps_the_others() {
        let db = TempDatabase::new("delete");
        let mut conn = db.open();

        let keep = insert_report(
            &mut conn,
            &record(1_000, vec![document("doc-keep", 1, 0xaa)]),
        )
        .expect("insert keep");
        let drop = insert_report(
            &mut conn,
            &record(2_000, vec![document("doc-drop", 1, 0xbb)]),
        )
        .expect("insert drop");

        delete(&mut conn, drop).expect("delete");

        assert_eq!(total(&conn).expect("total"), 1);
        assert!(get(&conn, keep).expect("get").is_some());
        assert!(get(&conn, drop).expect("get").is_none());
        let documents: i64 = conn
            .query_row("SELECT COUNT(*) FROM corim_documents", [], |row| row.get(0))
            .expect("count");
        assert_eq!(documents, 1, "the evicted record's document is recycled");
    }

    #[test]
    fn records_keep_their_evidence() {
        let db = TempDatabase::new("evidence");
        let mut conn = db.open();
        let id = insert_report(&mut conn, &record(1_000, vec![document("doc-a", 2, 0xaa)]))
            .expect("insert");

        let detail = get(&conn, id).expect("get").expect("record");
        assert_eq!(detail.nonce.len(), 64);
        assert_eq!(detail.ears.len(), 1);
        assert_eq!(detail.report["schema"], "tng-trace-report/v1");
        assert_eq!(detail.summary.trigger, "manual");
        assert_eq!(detail.summary.observed_hops, 2);
        assert!(detail.summary.replayable);
        assert_eq!(detail.summary.recheck_kind, None);
        assert_eq!(detail.summary.derived_from, None);

        let stored = documents(&conn, id).expect("documents");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].0, "doc-a");
        assert_eq!(stored[0].1, vec![0xaa; 8]);
    }

    #[test]
    fn database_file_is_created_under_the_given_directory() {
        let db = TempDatabase::new("path");
        drop(db.open());
        assert!(db.file().exists());
        assert!(db.file().ends_with("attestation_history.sqlite3"));
    }
}
