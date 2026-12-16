use super::merge::apply_record_respecting_locks;
use super::waterfall::resolve_document_metadata;
use super::{MetadataLookupScope, WaterfallClients};
use crate::config::AppConfig;
use crate::db::Database;
use crate::error::Result;
use crate::metadata::models::BibliographicRecord;
use crate::text_norm::normalize_math_text;
use rusqlite::{params, Connection, OptionalExtension};

pub fn list_all_document_ids(conn: &Connection) -> Result<Vec<i64>> {
    let mut st = conn.prepare("SELECT id FROM documents ORDER BY updated_at DESC, id DESC")?;
    let iter = st.query_map([], |row| row.get::<_, i64>(0))?;
    Ok(iter.filter_map(std::result::Result::ok).collect())
}

fn find_matching_document_for_record(conn: &Connection, rec: &BibliographicRecord) -> Option<i64> {
    if let Some(doi) = rec.doi.as_deref().filter(|s| !s.is_empty()) {
        if let Ok(Some(id)) = conn
            .query_row(
                "SELECT id FROM documents WHERE lower(doi) = lower(?1) LIMIT 1",
                params![doi],
                |r| r.get(0),
            )
            .optional()
        {
            return Some(id);
        }
    }
    if let Some(arx) = rec.arxiv_id.as_deref().filter(|s| !s.is_empty()) {
        if let Ok(Some(id)) = conn
            .query_row(
                "SELECT id FROM documents WHERE arxiv_id = ?1 LIMIT 1",
                params![arx],
                |r| r.get(0),
            )
            .optional()
        {
            return Some(id);
        }
    }
    if let Some(mr) = rec.mr_number.as_deref().filter(|s| !s.is_empty()) {
        if let Ok(Some(id)) = conn
            .query_row(
                "SELECT id FROM documents WHERE mr_number = ?1 LIMIT 1",
                params![mr],
                |r| r.get(0),
            )
            .optional()
        {
            return Some(id);
        }
    }
    if let Some(isbn) = rec.isbn.as_deref().filter(|s| !s.is_empty()) {
        if let Ok(Some(id)) = conn
            .query_row(
                "SELECT id FROM documents WHERE isbn = ?1 LIMIT 1",
                params![isbn],
                |r| r.get(0),
            )
            .optional()
        {
            return Some(id);
        }
    }
    let title_norm = normalize_math_text(&rec.title);
    if !title_norm.is_empty() {
        if let Ok(Some(id)) = conn
            .query_row(
                "SELECT id FROM documents WHERE title_norm = ?1 LIMIT 1",
                params![title_norm],
                |r| r.get(0),
            )
            .optional()
        {
            return Some(id);
        }
    }
    None
}

pub fn import_metadata_records_into_library(
    db: &Database,
    records: &[BibliographicRecord],
    target_document_id: Option<i64>,
) -> Result<usize> {
    let conn = db.writer();
    let mut matched = 0usize;
    for rec in records {
        let doc_id = if records.len() == 1 {
            target_document_id.or_else(|| find_matching_document_for_record(&conn, rec))
        } else {
            find_matching_document_for_record(&conn, rec)
        };
        if let Some(id) = doc_id {
            apply_record_respecting_locks(&conn, id, rec, false)?;
            matched += 1;
        }
    }
    Ok(matched)
}

pub fn clear_metadata_jobs_for_doc(conn: &Connection, document_id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM index_jobs WHERE stage = 'metadata' AND file_id IN (SELECT id FROM files WHERE document_id = ?1)",
        params![document_id],
    )?;
    Ok(())
}

pub fn list_documents_for_bulk_metadata(
    conn: &Connection,
    only_unresolved: bool,
) -> Result<Vec<(i64, String)>> {
    let sql = if only_unresolved {
        "SELECT d.id, d.title
         FROM documents d
         WHERE d.metadata_verified = 0
           AND COALESCE(d.metadata_source, 'heuristic') = 'heuristic'
         ORDER BY d.id ASC"
    } else {
        "SELECT d.id, d.title
         FROM documents d
         WHERE d.metadata_verified = 0
         ORDER BY d.id ASC"
    };

    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub async fn run_pending_metadata_jobs(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    limit: usize,
) -> Result<usize> {
    run_pending_metadata_jobs_cancellable(db, clients, config, limit, None).await
}

pub async fn run_pending_metadata_jobs_cancellable(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    limit: usize,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<usize> {
    if !config.network_lookups_enabled {
        return Ok(0);
    }
    if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) {
        return Ok(0);
    }
    // Discard any queued background metadata jobs for already-confirmed documents
    {
        let w = db.writer();
        let _ = w.execute(
            "DELETE FROM index_jobs
             WHERE stage = 'metadata' AND status = 'queued'
               AND file_id IN (
                   SELECT f.id FROM files f
                   JOIN documents d ON d.id = f.document_id
                   WHERE COALESCE(d.metadata_verified, 0) != 0
               )",
            [],
        );
    }
    let pending: Vec<(i64, i64)> = {
        let r = db.reader();
        let mut st = r.prepare(
            "SELECT j.id, f.document_id FROM index_jobs j
             JOIN files f ON f.id = j.file_id
             JOIN documents d ON d.id = f.document_id
             WHERE j.stage = 'metadata' AND j.status = 'queued'
               AND COALESCE(d.metadata_verified, 0) = 0
             ORDER BY j.priority ASC, j.id ASC LIMIT ?1",
        )?;
        let iter = st.query_map(params![limit as i64], |row| Ok((row.get(0)?, row.get(1)?)))?;
        iter.filter_map(std::result::Result::ok).collect()
    };

    let mut processed = 0usize;
    for (job_id, doc_id) in pending {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) {
            break;
        }
        let outcome = resolve_document_metadata(
            db,
            clients,
            config,
            doc_id,
            MetadataLookupScope::BulkBackgroundScan,
        )
        .await;
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) {
            break;
        }
        let w = db.writer();
        match outcome {
            Ok(_) => {
                let _ = w.execute("DELETE FROM index_jobs WHERE id = ?1", params![job_id]);
                processed += 1;
            }
            Err(e) => {
                let _ = w.execute(
                    "UPDATE index_jobs SET status = 'failed', attempts = attempts + 1, last_error = ?1 WHERE id = ?2",
                    params![e.to_string(), job_id],
                );
            }
        }
    }
    Ok(processed)
}
