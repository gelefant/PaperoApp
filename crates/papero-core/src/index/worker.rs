use crate::config::AppConfig;
use crate::db::repos::docs::{
    enqueue_index_job, mark_file_error, replace_file_pages_and_passages, FilePageInsert,
    PassageInsert,
};
use crate::db::Database;
use crate::dedup::{compute_document_minhash_from_pages, pack_minhash, run_duplicate_detection};
use crate::error::{CoreError, Result};
use crate::extract::chunker::chunk_document;
use crate::extract::djvu::extract_djvu;
use crate::extract::pdf::extract_pdf;
use crate::fs::roots::resolve_rel_path;
use crate::fs::scanner::ScanControl;
use crate::index::bm25::{Bm25Index, Bm25Passage};
use crate::index::vector::VectorIndex;
use crate::metadata::extract::extract_identifiers_and_heuristics_with_front_pages;
use crate::metadata::resolver::apply_extracted_identifiers_to_doc;
use crate::ml::{profile_is_ready, LazyModelSlot, ModelProfile, OnnxEmbedder};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct QueuedExtractJob {
    job_id: i64,
    file_id: i64,
    document_id: i64,
    root_id: String,
    root_path: String,
    rel_path: String,
    format: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkerBatchReport {
    pub processed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub passages_indexed: usize,
}

/// Processes all currently queued `extract_bm25` jobs at low OS thread priority,
/// pausing or cancelling cleanly when requested via `ScanControl`.
pub fn run_extract_bm25_queue(
    db: &Database,
    bm25: &Bm25Index,
    config: &AppConfig,
    control: Option<&ScanControl>,
) -> Result<WorkerBatchReport> {
    let default_ctrl = ScanControl::new();
    let ctrl = control.unwrap_or(&default_ctrl);

    let jobs = load_queued_extract_jobs(db)?;
    let mut report = WorkerBatchReport::default();
    if jobs.is_empty() {
        return Ok(report);
    }

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(config.max_worker_threads.max(1))
        .stack_size(8 * 1024 * 1024)
        .start_handler(|_| {
            crate::ml::worker::lower_background_thread_priority();
        })
        .build()
        .map_err(|e| CoreError::Extract(format!("failed to build worker pool: {e}")))?;

    struct PreparedExtractOutput {
        page_count: u32,
        has_text_layer: bool,
        outline_json: Option<String>,
        page_inserts: Vec<FilePageInsert>,
        passage_inserts: Vec<PassageInsert>,
        ids: crate::metadata::models::ExtractedIdentifiers,
        minhash_blob: Option<Vec<u8>>,
    }

    // Process in compact batches of 8 files and drop each `ExtractedDocument` (pages/spans/raw_text)
    // immediately inside the worker closure so 600-page books never accumulate 25x in RAM!
    for chunk in jobs.chunks(8) {
        ctrl.wait_if_paused()?;

        let results: Vec<_> = pool.install(|| {
            use rayon::prelude::*;
            chunk
                .par_iter()
                .map(|job| -> Result<PreparedExtractOutput> {
                    if ctrl.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    let inner = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                        || -> Result<PreparedExtractOutput> {
                            let full_path =
                                resolve_rel_path(Path::new(&job.root_path), &job.rel_path)?;
                            let extracted = match job.format.as_str() {
                                "pdf" => extract_pdf(&full_path, config.pdfium_lib_path.as_deref())?,
                                "djvu" => extract_djvu(&full_path, config.djvused_bin.as_deref())?,
                                other => {
                                    return Err(CoreError::CorruptFile(format!(
                                        "unsupported format: {other}"
                                    )));
                                }
                            };
                            let built_chunks = chunk_document(
                                &extracted,
                                config.chunk_target_tokens,
                                config.chunk_overlap_tokens,
                            );

                            let first_pages: Vec<&str> = extracted
                                .pages
                                .iter()
                                .take(6)
                                .map(|p| p.raw_text.as_str())
                                .collect();
                            let last_page = extracted.pages.last().map(|p| p.raw_text.as_str());
                            let stem = Path::new(&job.rel_path)
                                .file_stem()
                                .and_then(|s| s.to_str());
                            let ids = extract_identifiers_and_heuristics_with_front_pages(
                                extracted.xmp_xml.as_deref(),
                                extracted.doc_title.as_deref(),
                                extracted.doc_author.as_deref(),
                                &first_pages,
                                last_page,
                                extracted.page_count,
                                stem,
                                extracted.pages.first(),
                                extracted.pages.get(1),
                            );

                            let minhash_blob = compute_document_minhash_from_pages(
                                extracted
                                    .pages
                                    .iter()
                                    .map(|p| (p.page_ord, p.raw_text.as_str())),
                                extracted.page_count,
                            )
                            .map(|s| pack_minhash(&s));

                            let page_inserts: Vec<FilePageInsert> = extracted
                                .pages
                                .iter()
                                .map(|p| FilePageInsert {
                                    file_id: job.file_id,
                                    page_ord: p.page_ord,
                                    printed_label: p.printed_label.clone(),
                                    width_pts: p.width_pts,
                                    height_pts: p.height_pts,
                                    text_source: "native".to_string(),
                                })
                                .collect();

                            let outline_json = if extracted.outline.is_empty() {
                                None
                            } else {
                                serde_json::to_string(&extracted.outline).ok()
                            };
                            let page_count = extracted.page_count;
                            let has_text_layer = extracted.has_text_layer;
                            // Explicitly drop `extracted` (all raw_text + line spans) before building PassageInserts
                            drop(extracted);

                            let passage_inserts: Vec<PassageInsert> = built_chunks
                                .into_iter()
                                .map(|c| PassageInsert {
                                    document_id: job.document_id,
                                    file_id: job.file_id,
                                    page_ord: c.page_ord,
                                    printed_label: c.printed_label,
                                    chunk_index: c.chunk_index,
                                    is_alt_formula: false,
                                    token_count: c.token_count,
                                    text_content: c.text_content,
                                    bboxes_blob: c.bboxes_blob,
                                })
                                .collect();

                            Ok(PreparedExtractOutput {
                                page_count,
                                has_text_layer,
                                outline_json,
                                page_inserts,
                                passage_inserts,
                                ids,
                                minhash_blob,
                            })
                        },
                    ));
                    match inner {
                        Ok(res) => res,
                        Err(payload) => {
                            let detail = payload
                                .downcast_ref::<&str>()
                                .copied()
                                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                                .unwrap_or("unknown extraction panic");
                            Err(CoreError::CorruptFile(format!(
                                "panic while indexing {}: {detail}",
                                job.rel_path
                            )))
                        }
                    }
                })
                .collect()
        });

        if ctrl.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let mut bm25_batch: Vec<Bm25Passage> = Vec::new();
        let mut replaced_file_ids: Vec<u64> = Vec::new();
        {
            let w = db.writer();
            for (job, res) in chunk.iter().zip(results) {
                if matches!(res, Err(CoreError::Cancelled)) {
                    return Err(CoreError::Cancelled);
                }
                report.processed += 1;
                match res {
                    Ok(prep) => {
                        replaced_file_ids.push(job.file_id as u64);
                        let inserted_ids = replace_file_pages_and_passages(
                            &w,
                            job.file_id,
                            prep.page_count,
                            prep.has_text_layer,
                            prep.outline_json.as_deref(),
                            &prep.page_inserts,
                            &prep.passage_inserts,
                        )?;

                        // Move `text_content` directly into `Bm25Passage` without cloning!
                        for (pid, p) in inserted_ids.into_iter().zip(prep.passage_inserts) {
                            bm25_batch.push(Bm25Passage {
                                passage_id: pid,
                                document_id: job.document_id as u64,
                                file_id: job.file_id as u64,
                                root_id: job.root_id.clone(),
                                text_content: p.text_content,
                            });
                        }

                        let _ = apply_extracted_identifiers_to_doc(&w, job.document_id, &prep.ids, None);

                        let _ = w.execute(
                            "UPDATE documents SET minhash_sig = ?1 WHERE id = ?2",
                            params![prep.minhash_blob, job.document_id],
                        );
                        let _ = enqueue_index_job(&w, job.file_id, "metadata", 20);
                        let embed_stage = match ModelProfile::from_str_lossy(&config.ml_profile) {
                            ModelProfile::Light => "embed_light",
                            ModelProfile::Quality => "embed_quality",
                        };
                        let _ = w.execute(
                            "UPDATE files SET embedded_light = 0, embedded_quality = 0 WHERE id = ?1",
                            params![job.file_id],
                        );
                        let _ = enqueue_index_job(&w, job.file_id, embed_stage, 30);

                        w.execute("DELETE FROM index_jobs WHERE id = ?1", params![job.job_id])?;
                        report.succeeded += 1;
                    }
                    Err(err) => {
                        let state = match &err {
                            CoreError::EncryptedFile(_) => "encrypted",
                            CoreError::CorruptFile(_) => "corrupt",
                            _ => "io_error",
                        };
                        let msg = err.to_string();
                        mark_file_error(&w, job.file_id, state, &msg)?;
                        w.execute(
                            "UPDATE index_jobs SET status = 'failed', attempts = attempts + 1, last_error = ?1 WHERE id = ?2",
                            params![msg, job.job_id],
                        )?;
                        report.failed += 1;
                    }
                }
            }
        }

        if !replaced_file_ids.is_empty() || !bm25_batch.is_empty() {
            for fid in &replaced_file_ids {
                bm25.delete_file(*fid)?;
            }
            if !bm25_batch.is_empty() {
                report.passages_indexed += bm25_batch.len();
                bm25.add_passages(&bm25_batch)?;
            }
            bm25.commit()?;
        }
    }

    if report.succeeded > 0 {
        let _ = run_duplicate_detection(db);
    }

    Ok(report)
}

fn load_queued_extract_jobs(db: &Database) -> Result<Vec<QueuedExtractJob>> {
    let r = db.reader();
    let mut stmt = r.prepare(
        "SELECT j.id, f.id, f.document_id, f.root_id, sr.root_path, f.rel_path, f.format
         FROM index_jobs j
         JOIN files f ON f.id = j.file_id
         JOIN source_roots sr ON sr.id = f.root_id
         WHERE j.stage = 'extract_bm25'
           AND j.status = 'queued'
           AND sr.is_reachable = 1
           AND sr.is_enabled = 1
         ORDER BY j.priority ASC, j.id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(QueuedExtractJob {
            job_id: row.get(0)?,
            file_id: row.get(1)?,
            document_id: row.get(2)?,
            root_id: row.get(3)?,
            root_path: row.get(4)?,
            rel_path: row.get(5)?,
            format: row.get(6)?,
        })
    })?;
    let mut jobs = Vec::new();
    for row in rows {
        jobs.push(row?);
    }
    Ok(jobs)
}

#[derive(Debug, Clone)]
struct QueuedEmbedJob {
    job_id: Option<i64>,
    file_id: i64,
}

/// Returns `(total_embeddable_files, embedded_files)` for the given `profile` across all
/// currently reachable files that have a text layer (matching the exact `run_embed_queue` scope).
pub fn count_embed_progress(db: &Database, profile: ModelProfile) -> Result<(i64, i64)> {
    let embedded_col = match profile {
        ModelProfile::Light => "embedded_light",
        ModelProfile::Quality => "embedded_quality",
    };
    let r = db.reader();
    let sql = format!(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN f.{embedded_col} != 0 THEN 1 ELSE 0 END), 0)
         FROM files f
         JOIN source_roots sr ON sr.id = f.root_id
         WHERE sr.is_reachable = 1
           AND sr.is_enabled = 1
           AND f.has_text_layer = 1"
    );
    let pair = r.query_row(&sql, [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
    Ok(pair)
}

/// Phase 2 background embedding worker: generates vector embeddings for passages using
/// the active ONNX profile (`Light` or `Quality`), stores them into `VectorIndex`, and
/// updates `files.embedded_* = 1` + `index_state = 'ready'`.
/// Returns cleanly with zero work done if the ONNX models for `profile` are not downloaded yet.
pub fn run_embed_queue(
    db: &Database,
    vector_index: &VectorIndex,
    embedder_slot: &LazyModelSlot<OnnxEmbedder>,
    models_dir: &Path,
    profile: ModelProfile,
    config: &AppConfig,
    control: Option<&ScanControl>,
) -> Result<WorkerBatchReport> {
    run_embed_queue_with_progress(
        db,
        vector_index,
        embedder_slot,
        models_dir,
        profile,
        config,
        control,
        None,
    )
}

/// Same as [`run_embed_queue`], invoking `on_progress(inflight_uncommitted_files)` as files
/// complete in memory and whenever checkpoints/flushes commit to disk.
#[allow(clippy::too_many_arguments)]
pub fn run_embed_queue_with_progress(
    db: &Database,
    vector_index: &VectorIndex,
    embedder_slot: &LazyModelSlot<OnnxEmbedder>,
    models_dir: &Path,
    profile: ModelProfile,
    config: &AppConfig,
    control: Option<&ScanControl>,
    on_progress: Option<&(dyn Fn(usize) + Sync)>,
) -> Result<WorkerBatchReport> {
    let mut report = WorkerBatchReport::default();
    if !profile_is_ready(models_dir, profile) {
        return Ok(report);
    }

    let stage = match profile {
        ModelProfile::Light => "embed_light",
        ModelProfile::Quality => "embed_quality",
    };
    let embedded_col = match profile {
        ModelProfile::Light => "embedded_light",
        ModelProfile::Quality => "embedded_quality",
    };

    let jobs = load_pending_embed_jobs(db, stage, embedded_col)?;
    if jobs.is_empty() {
        if let Some(cb) = on_progress {
            cb(0);
        }
        return Ok(report);
    }
    if let Some(cb) = on_progress {
        cb(0);
    }

    let default_ctrl = ScanControl::new();
    let ctrl = control.unwrap_or(&default_ctrl);
    let ipc_batch_size = match profile {
        ModelProfile::Light => 64usize,
        ModelProfile::Quality => 24usize,
    };
    let intra_threads = config.max_worker_threads.clamp(2, 8);
    let ort_lib = config.onnxruntime_lib_path.as_deref();

    const WINDOW_FILES: usize = 16;
    const CHECKPOINT_PASSAGE_THRESHOLD: usize = 3_500;
    const CHECKPOINT_FILE_THRESHOLD: usize = 48;
    const CHECKPOINT_MAX_INTERVAL: Duration = Duration::from_secs(15);

    let mut pending_completed: Vec<(i64, Option<i64>)> = Vec::new();
    let mut buffered_passages: usize = 0;
    let mut last_checkpoint = Instant::now();

    let mut stopped = false;
    for window_jobs in jobs.chunks(WINDOW_FILES) {
        if !handle_pause_or_cancel(
            ctrl,
            db,
            vector_index,
            embedded_col,
            &mut pending_completed,
            &mut buffered_passages,
            &mut last_checkpoint,
            on_progress,
        )? {
            break;
        }

        // Load passages across the multi-file window and length-sort across all files in the window
        // so short/medium passages from different articles pack together with minimal padding waste.
        let mut window_passages: Vec<(usize, u64, String)> = Vec::new();
        for (local_job_idx, job) in window_jobs.iter().enumerate() {
            let file_passages = load_file_passages_for_embedding(db, job.file_id)?;
            window_passages.reserve(file_passages.len());
            for (pid, text) in file_passages {
                window_passages.push((local_job_idx, pid, text));
            }
        }
        window_passages.sort_by_key(|(_, _, t)| t.len());

        let mut per_job_upserts: Vec<Vec<(u64, Vec<f32>)>> =
            vec![Vec::new(); window_jobs.len()];
        let mut window_err: Option<String> = None;

        for chunk in window_passages.chunks(ipc_batch_size) {
            if !handle_pause_or_cancel(
                ctrl,
                db,
                vector_index,
                embedded_col,
                &mut pending_completed,
                &mut buffered_passages,
                &mut last_checkpoint,
                on_progress,
            )? {
                stopped = true;
                break;
            }
            let texts: Vec<&str> = chunk.iter().map(|(_, _, t)| t.as_str()).collect();
            let emb_res = embedder_slot.with_model(
                || OnnxEmbedder::load_isolated(models_dir, profile, ort_lib, intra_threads),
                |emb| emb.embed_passages(&texts),
            );
            match emb_res {
                Ok(vecs) => {
                    for ((local_job_idx, pid, _), vec) in chunk.iter().zip(vecs) {
                        per_job_upserts[*local_job_idx].push((*pid, vec));
                    }
                }
                Err(e) => {
                    window_err = Some(e.to_string());
                    break;
                }
            }
        }

        if stopped {
            break;
        }

        if let Some(err) = window_err {
            // Fall back to per-file isolation on unexpected inference failure so one bad job
            // never blocks the rest of the window.
            for job in window_jobs {
                if !handle_pause_or_cancel(
                    ctrl,
                    db,
                    vector_index,
                    embedded_col,
                    &mut pending_completed,
                    &mut buffered_passages,
                    &mut last_checkpoint,
                    on_progress,
                )? {
                    stopped = true;
                    break;
                }
                let mut file_passages = load_file_passages_for_embedding(db, job.file_id)?;
                file_passages.sort_by_key(|(_, t)| t.len());
                let mut file_upserts: Vec<(u64, Vec<f32>)> = Vec::with_capacity(file_passages.len());
                let mut job_err: Option<String> = None;
                for chunk in file_passages.chunks(ipc_batch_size) {
                    let texts: Vec<&str> = chunk.iter().map(|(_, t)| t.as_str()).collect();
                    match embedder_slot.with_model(
                        || OnnxEmbedder::load_isolated(models_dir, profile, ort_lib, intra_threads),
                        |emb| emb.embed_passages(&texts),
                    ) {
                        Ok(vecs) => {
                            for ((pid, _), vec) in chunk.iter().zip(vecs) {
                                file_upserts.push((*pid, vec));
                            }
                        }
                        Err(e) => {
                            job_err = Some(e.to_string());
                            break;
                        }
                    }
                }
                report.processed += 1;
                if let Some(e_msg) = job_err.or_else(|| {
                    if file_passages.is_empty() {
                        None
                    } else if file_upserts.len() != file_passages.len() {
                        Some(err.clone())
                    } else {
                        None
                    }
                }) {
                    report.failed += 1;
                    if let Some(jid) = job.job_id {
                        let w = db.writer();
                        let _ = w.execute(
                            "UPDATE index_jobs SET status = 'failed', attempts = attempts + 1, last_error = ?1 WHERE id = ?2",
                            params![e_msg, jid],
                        );
                    }
                    continue;
                }
                if !file_upserts.is_empty() {
                    vector_index.upsert_in_memory(&file_upserts)?;
                    report.passages_indexed += file_upserts.len();
                    buffered_passages += file_upserts.len();
                }
                pending_completed.push((job.file_id, job.job_id));
                report.succeeded += 1;
                if let Some(cb) = on_progress {
                    cb(pending_completed.len());
                }
            }
            if stopped {
                break;
            }
        } else {
            let total_window_vecs: usize = per_job_upserts.iter().map(Vec::len).sum();
            if total_window_vecs > 0 {
                let mut flat_upserts: Vec<(u64, Vec<f32>)> = Vec::with_capacity(total_window_vecs);
                for job_vecs in &mut per_job_upserts {
                    flat_upserts.append(job_vecs);
                }
                vector_index.upsert_in_memory(&flat_upserts)?;
                report.passages_indexed += flat_upserts.len();
                buffered_passages += flat_upserts.len();
            }
            for job in window_jobs {
                report.processed += 1;
                report.succeeded += 1;
                pending_completed.push((job.file_id, job.job_id));
            }
            if let Some(cb) = on_progress {
                cb(pending_completed.len());
            }
        }

        if buffered_passages >= CHECKPOINT_PASSAGE_THRESHOLD
            || pending_completed.len() >= CHECKPOINT_FILE_THRESHOLD
            || (!pending_completed.is_empty()
                && last_checkpoint.elapsed() >= CHECKPOINT_MAX_INTERVAL)
        {
            checkpoint_completed_embed_jobs(db, vector_index, embedded_col, &mut pending_completed)?;
            buffered_passages = 0;
            last_checkpoint = Instant::now();
            if let Some(cb) = on_progress {
                cb(0);
            }
        }
    }

    flush_completed_embed_jobs(db, vector_index, embedded_col, &mut pending_completed)?;
    if let Some(cb) = on_progress {
        cb(0);
    }

    Ok(report)
}

/// Handles `ScanControl` pause/cancel cleanly:
/// - Short transient pauses (< 500 ms, such as an interactive user hybrid search query borrowing
///   the embedder slot) resume directly from memory without rewriting or remapping `.usearch`.
/// - Sustained pauses (>= 500 ms, e.g. user pause or rescan/metadata batch) or cancellations
///   persist completed jobs and remap `VectorIndex` back to its 0-RAM `mmap` view before waiting.
///
/// Returns `Ok(true)` to continue running, or `Ok(false)` if cancelled.
#[allow(clippy::too_many_arguments)]
fn handle_pause_or_cancel(
    ctrl: &ScanControl,
    db: &Database,
    vector_index: &VectorIndex,
    embedded_col: &str,
    pending_completed: &mut Vec<(i64, Option<i64>)>,
    buffered_passages: &mut usize,
    last_checkpoint: &mut Instant,
    on_progress: Option<&(dyn Fn(usize) + Sync)>,
) -> Result<bool> {
    if ctrl.is_cancelled() {
        flush_completed_embed_jobs(db, vector_index, embedded_col, pending_completed)?;
        *buffered_passages = 0;
        *last_checkpoint = Instant::now();
        if let Some(cb) = on_progress {
            cb(0);
        }
        return Ok(false);
    }
    if !ctrl.is_paused() {
        return Ok(true);
    }
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        if ctrl.is_cancelled() {
            flush_completed_embed_jobs(db, vector_index, embedded_col, pending_completed)?;
            *buffered_passages = 0;
            *last_checkpoint = Instant::now();
            if let Some(cb) = on_progress {
                cb(0);
            }
            return Ok(false);
        }
        if !ctrl.is_paused() {
            return Ok(true);
        }
    }
    flush_completed_embed_jobs(db, vector_index, embedded_col, pending_completed)?;
    *buffered_passages = 0;
    *last_checkpoint = Instant::now();
    if let Some(cb) = on_progress {
        cb(0);
    }
    Ok(ctrl.wait_if_paused().is_ok() && !ctrl.is_cancelled())
}

fn commit_completed_embed_rows(
    db: &Database,
    embedded_col: &str,
    pending_completed: &mut Vec<(i64, Option<i64>)>,
) -> Result<()> {
    if pending_completed.is_empty() {
        return Ok(());
    }
    let now = chrono::Utc::now().timestamp();
    let update_sql = format!(
        "UPDATE files SET {embedded_col} = 1, index_state = 'ready', updated_at = ?1 WHERE id = ?2"
    );
    {
        let w = db.writer();
        let tx = w.unchecked_transaction()?;
        for (file_id, job_id) in pending_completed.iter() {
            tx.execute(&update_sql, params![now, file_id])?;
            if let Some(jid) = job_id {
                let _ = tx.execute("DELETE FROM index_jobs WHERE id = ?1", params![jid]);
            }
        }
        tx.commit()?;
    }
    pending_completed.clear();
    Ok(())
}

fn checkpoint_completed_embed_jobs(
    db: &Database,
    vector_index: &VectorIndex,
    embedded_col: &str,
    pending_completed: &mut Vec<(i64, Option<i64>)>,
) -> Result<()> {
    vector_index.checkpoint()?;
    commit_completed_embed_rows(db, embedded_col, pending_completed)
}

fn flush_completed_embed_jobs(
    db: &Database,
    vector_index: &VectorIndex,
    embedded_col: &str,
    pending_completed: &mut Vec<(i64, Option<i64>)>,
) -> Result<()> {
    vector_index.flush()?;
    commit_completed_embed_rows(db, embedded_col, pending_completed)
}

fn load_pending_embed_jobs(
    db: &Database,
    stage: &str,
    embedded_col: &str,
) -> Result<Vec<QueuedEmbedJob>> {
    let r = db.reader();
    let sql = format!(
        "SELECT f.id,
                (SELECT j.id FROM index_jobs j
                 WHERE j.file_id = f.id AND j.stage = ?1 AND j.status = 'queued'
                 ORDER BY j.id ASC LIMIT 1) AS job_id
         FROM files f
         JOIN source_roots sr ON sr.id = f.root_id
         WHERE sr.is_reachable = 1
           AND sr.is_enabled = 1
           AND f.has_text_layer = 1
           AND f.{embedded_col} = 0
         ORDER BY f.id ASC"
    );
    let mut stmt = r.prepare(&sql)?;
    let rows = stmt.query_map(params![stage], |row| {
        Ok(QueuedEmbedJob {
            file_id: row.get(0)?,
            job_id: row.get(1)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn load_file_passages_for_embedding(db: &Database, file_id: i64) -> Result<Vec<(u64, String)>> {
    let r = db.reader();
    let mut stmt = r.prepare(
        "SELECT id, text_content FROM passages WHERE file_id = ?1 ORDER BY page_ord ASC, chunk_index ASC",
    )?;
    let rows = stmt.query_map(params![file_id], |row| {
        Ok((row.get::<_, i64>(0)? as u64, row.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
