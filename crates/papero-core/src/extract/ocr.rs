use crate::config::{configure_background_command, resolve_external_tool, AppConfig};
use crate::db::repos::docs::{
    enqueue_index_job, get_file_location, get_file_non_alt_passage_ids,
    replace_file_ocr_pages_and_passages, set_file_ocr_status, FilePageInsert, PassageInsert,
};
use crate::db::Database;
use crate::dedup::{compute_document_minhash_from_pages, pack_minhash};
use crate::error::{CoreError, Result};
use crate::extract::chunker::chunk_document;
use crate::extract::ink_ocr::recognize_rgba_image_native;
use crate::extract::pdf::{open_pdf_document, with_pdfium};
use crate::extract::types::{
    ExtractedDocument, ExtractedPage, ExtractedSpan, InkStroke, NormalizedRect,
};
use crate::viewer::djvu_cache::parse_p6_ppm;
use crate::fs::scanner::ScanControl;
use crate::index::bm25::{Bm25Index, Bm25Passage};
use crate::index::vector::VectorIndex;
use crate::metadata::extract::extract_identifiers_and_heuristics_with_front_pages;
use crate::metadata::resolver::apply_extracted_identifiers_to_doc;
use crate::ml::ModelProfile;
use pdfium_render::prelude::*;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const DEFAULT_PREFERRED_LANGS: &[&str] = &["eng", "ita", "fra", "deu"];
static REGION_OCR_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn detect_tesseract_cached(
    explicit_bin: Option<&str>,
    preferred_langs: Option<&str>,
) -> OcrEnvironmentStatus {
    type CacheKey = (Option<String>, Option<String>);
    static CACHE: OnceLock<Mutex<Option<(CacheKey, Instant, OcrEnvironmentStatus)>>> =
        OnceLock::new();
    let key: CacheKey = (
        explicit_bin.map(str::to_string),
        preferred_langs.map(str::to_string),
    );
    let cell = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock() {
        if let Some((cached_key, at, status)) = guard.as_ref() {
            if cached_key == &key && at.elapsed() < Duration::from_secs(60) {
                return status.clone();
            }
        }
    }
    let fresh = detect_tesseract(explicit_bin, preferred_langs);
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((key, Instant::now(), fresh.clone()));
    }
    fresh
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrEnvironmentStatus {
    pub available: bool,
    pub tesseract_path: String,
    pub version: Option<String>,
    pub installed_langs: Vec<String>,
    pub selected_langs: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrFileReport {
    pub file_id: i64,
    pub document_id: i64,
    pub pages_processed: u32,
    pub passages_indexed: usize,
    pub languages_used: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrProgressEvent {
    pub file_id: i64,
    pub page_ord: u32,
    pub total_pages: u32,
}

struct TempOcrFile {
    path: PathBuf,
}

impl TempOcrFile {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempOcrFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Detects external `tesseract` CLI availability (`--version` and `--list-langs`),
/// never failing when Tesseract is absent so the rest of Papero keeps running cleanly.
pub fn detect_tesseract(
    explicit_bin: Option<&str>,
    preferred_langs: Option<&str>,
) -> OcrEnvironmentStatus {
    let bin = resolve_external_tool(explicit_bin, "tesseract");

    let mut ver_cmd = Command::new(&bin);
    configure_background_command(&mut ver_cmd);
    let ver_out = match ver_cmd
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(out) => out,
        Err(e) => {
            return OcrEnvironmentStatus {
                available: false,
                tesseract_path: bin,
                version: None,
                installed_langs: Vec::new(),
                selected_langs: Vec::new(),
                reason: Some(format!(
                    "Tesseract non trovato ({e}). Installalo seguendo le istruzioni nel README."
                )),
            };
        }
    };

    if !ver_out.status.success() {
        let stderr = String::from_utf8_lossy(&ver_out.stderr).trim().to_string();
        return OcrEnvironmentStatus {
            available: false,
            tesseract_path: bin,
            version: None,
            installed_langs: Vec::new(),
            selected_langs: Vec::new(),
            reason: Some(format!("tesseract --version fallito: {stderr}")),
        };
    }

    let version_text = String::from_utf8_lossy(&ver_out.stdout);
    let stderr_ver = String::from_utf8_lossy(&ver_out.stderr);
    let version = version_text
        .lines()
        .chain(stderr_ver.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|s| s.to_string());

    let installed_langs = query_installed_languages(&bin);
    let selected_langs = select_ocr_languages(&installed_langs, preferred_langs);

    OcrEnvironmentStatus {
        available: true,
        tesseract_path: bin,
        version,
        installed_langs,
        selected_langs,
        reason: None,
    }
}

fn query_installed_languages(bin: &str) -> Vec<String> {
    let mut cmd = Command::new(bin);
    configure_background_command(&mut cmd);
    let Ok(out) = cmd
        .arg("--list-langs")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut langs = Vec::new();
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("List of available languages")
            || trimmed.contains('/')
            || trimmed.contains(' ')
        {
            continue;
        }
        if !langs.iter().any(|l| l == trimmed) {
            langs.push(trimmed.to_string());
        }
    }
    langs
}

/// Selects the active Tesseract language packs from `installed_langs` matching either
/// an explicit expression (e.g. `"eng+ita+rus"`) or the default `eng+ita+fra+deu` set.
pub fn select_ocr_languages(installed_langs: &[String], preferred: Option<&str>) -> Vec<String> {
    if let Some(pref) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        let mut chosen = Vec::new();
        for tok in pref.split(['+', ',', ' ']).map(str::trim).filter(|s| !s.is_empty()) {
            if (installed_langs.is_empty() || installed_langs.iter().any(|l| l == tok))
                && !chosen.iter().any(|c| c == tok)
            {
                chosen.push(tok.to_string());
            }
        }
        if !chosen.is_empty() {
            return chosen;
        }
    }

    let mut defaults: Vec<String> = DEFAULT_PREFERRED_LANGS
        .iter()
        .filter(|&&code| installed_langs.iter().any(|l| l == code))
        .map(|&s| s.to_string())
        .collect();
    if defaults.is_empty() {
        if let Some(first) = installed_langs
            .iter()
            .find(|l| l.as_str() != "osd" && l.as_str() != "equ")
            .or_else(|| installed_langs.first())
        {
            defaults.push(first.clone());
        }
    }
    defaults
}

/// Parses Tesseract TSV output (`level == 1` page size, `level == 5` words) into
/// line-grouped [`ExtractedSpan`]s with TOP-LEFT normalized bounding boxes in `[0.0, 1.0]`.
pub fn parse_tesseract_tsv(
    tsv: &str,
    page_ord: u32,
    width_pts: f32,
    height_pts: f32,
    printed_label: Option<String>,
) -> Result<ExtractedPage> {
    let mut page_w_px: f32 = 0.0;
    let mut page_h_px: f32 = 0.0;
    let mut max_right_px: f32 = 0.0;
    let mut max_bottom_px: f32 = 0.0;

    type LineKey = (u32, u32, u32);
    type TsvWordBox = (String, f32, f32, f32, f32);
    let mut lines_map: BTreeMap<LineKey, Vec<TsvWordBox>> = BTreeMap::new();

    for (idx, line) in tsv.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if idx == 0 && cols.first().map(|s| s.trim()) == Some("level") {
            continue;
        }
        if cols.len() < 11 {
            continue;
        }

        let Ok(level) = cols[0].trim().parse::<u32>() else {
            continue;
        };
        let Ok(block_num) = cols[2].trim().parse::<u32>() else {
            continue;
        };
        let Ok(par_num) = cols[3].trim().parse::<u32>() else {
            continue;
        };
        let Ok(line_num) = cols[4].trim().parse::<u32>() else {
            continue;
        };
        let left = cols[6].trim().parse::<f32>().unwrap_or(0.0);
        let top = cols[7].trim().parse::<f32>().unwrap_or(0.0);
        let width = cols[8].trim().parse::<f32>().unwrap_or(0.0);
        let height = cols[9].trim().parse::<f32>().unwrap_or(0.0);
        let conf = cols[10].trim().parse::<f32>().unwrap_or(-1.0);
        let text = cols.get(11).copied().unwrap_or("").trim();

        max_right_px = max_right_px.max(left + width);
        max_bottom_px = max_bottom_px.max(top + height);

        if level == 1 {
            if width > 0.0 && height > 0.0 {
                page_w_px = width;
                page_h_px = height;
            }
            continue;
        }

        if level == 5 && conf >= 0.0 && !text.is_empty() && width > 0.0 && height > 0.0 {
            lines_map
                .entry((block_num, par_num, line_num))
                .or_default()
                .push((text.to_string(), left, top, width, height));
        }
    }

    if page_w_px <= 0.0 {
        page_w_px = max_right_px.max(1.0);
    }
    if page_h_px <= 0.0 {
        page_h_px = max_bottom_px.max(1.0);
    }

    let eff_width_pts = if width_pts > 0.0 { width_pts } else { page_w_px };
    let eff_height_pts = if height_pts > 0.0 { height_pts } else { page_h_px };

    let mut spans = Vec::with_capacity(lines_map.len());
    let mut raw_lines = Vec::with_capacity(lines_map.len());

    for words in lines_map.into_values() {
        let mut line_text = String::new();
        let mut line_bbox: Option<NormalizedRect> = None;

        for (w_text, left, top, w, h) in words {
            if !line_text.is_empty() {
                line_text.push(' ');
            }
            line_text.push_str(&w_text);

            let rect = NormalizedRect {
                x: (left / page_w_px).clamp(0.0, 1.0),
                y: (top / page_h_px).clamp(0.0, 1.0),
                w: (w / page_w_px).clamp(0.0, 1.0),
                h: (h / page_h_px).clamp(0.0, 1.0),
            };
            line_bbox = Some(match line_bbox {
                Some(existing) => existing.union(&rect),
                None => rect,
            });
        }

        let trimmed = line_text.trim();
        if !trimmed.is_empty() {
            if let Some(bbox) = line_bbox {
                spans.push(ExtractedSpan {
                    text: trimmed.to_string(),
                    bbox,
                });
                raw_lines.push(trimmed.to_string());
            }
        }
    }

    Ok(ExtractedPage {
        page_ord,
        printed_label,
        width_pts: eff_width_pts,
        height_pts: eff_height_pts,
        spans,
        raw_text: raw_lines.join("\n"),
    })
}

/// Enqueues available files belonging to the specified `document_ids` for OCR processing.
pub fn enqueue_ocr_for_documents(conn: &rusqlite::Connection, document_ids: &[i64]) -> Result<usize> {
    let mut count = 0usize;
    for &doc_id in document_ids {
        let n = conn.execute(
            "UPDATE files
             SET ocr_status = 'queued'
             WHERE document_id = ?1
               AND is_available = 1
               AND ocr_status NOT IN ('running', 'queued')",
            rusqlite::params![doc_id],
        )?;
        count += n;
    }
    Ok(count)
}

/// Runs external Tesseract OCR page-by-page over a PDF or DjVu file, rendering temporary
/// raster images exclusively inside `<cache_dir>/ocr_tmp/` and updating SQLite + Tantivy BM25
/// (and cleaning stale keys from `VectorIndex` if opened) while preserving source files read-only.
#[allow(clippy::too_many_arguments)]
pub fn run_ocr_for_file<F>(
    db: &Database,
    bm25: &Bm25Index,
    vector_index: Option<&VectorIndex>,
    cache_dir: &Path,
    config: &AppConfig,
    file_id: i64,
    control: Option<&ScanControl>,
    mut progress_cb: F,
) -> Result<OcrFileReport>
where
    F: FnMut(OcrProgressEvent),
{
    let env = detect_tesseract(
        config.tesseract_bin.as_deref(),
        config.ocr_languages.as_deref(),
    );
    if !env.available {
        return Err(CoreError::MissingExternalTool {
            tool: "tesseract".to_string(),
            detail: env
                .reason
                .unwrap_or_else(|| "tesseract not available".to_string()),
        });
    }

    let loc = {
        let r = db.reader();
        get_file_location(&r, file_id)?
    }
    .ok_or_else(|| CoreError::NotFound(format!("file {file_id}")))?;

    if !loc.is_available || !loc.abs_path.exists() {
        return Err(CoreError::NotFound(format!(
            "source file unavailable on disk: {}",
            loc.abs_path.display()
        )));
    }

    {
        let w = db.writer();
        set_file_ocr_status(&w, file_id, "running", None)?;
    }

    let lang_arg = env.selected_langs.join("+");
    let dpi = config.ocr_dpi.clamp(150, 350);
    let max_pages = if config.ocr_front_pages_only {
        Some(config.ocr_front_pages_count.clamp(1, 50))
    } else {
        None
    };
    let ocr_tmp_dir = cache_dir.join("ocr_tmp");
    fs::create_dir_all(&ocr_tmp_dir)?;

    let extract_res = match loc.format.as_str() {
        "pdf" => run_ocr_pdf(
            &loc.abs_path,
            file_id,
            &env.tesseract_path,
            &lang_arg,
            dpi,
            max_pages,
            &ocr_tmp_dir,
            config.pdfium_lib_path.as_deref(),
            control,
            &mut progress_cb,
        ),
        "djvu" => {
            let existing_page_meta = load_existing_page_meta_map(db, file_id);
            run_ocr_djvu(
                &loc.abs_path,
                file_id,
                &env.tesseract_path,
                config.djvused_bin.as_deref(),
                config.ddjvu_bin.as_deref(),
                &lang_arg,
                dpi,
                max_pages,
                &ocr_tmp_dir,
                &existing_page_meta,
                control,
                &mut progress_cb,
            )
        }
        other => Err(CoreError::CorruptFile(format!(
            "unsupported format for OCR: {other}"
        ))),
    };

    let (real_total_pages, pages) = match extract_res {
        Ok(p) => p,
        Err(e) => {
            let w = db.writer();
            let _ = set_file_ocr_status(&w, file_id, "failed", Some(&e.to_string()));
            return Err(e);
        }
    };

    let pages_processed = pages.len() as u32;
    let page_count = real_total_pages.max(pages_processed);
    let doc = ExtractedDocument {
        page_count,
        has_text_layer: true,
        pages,
        outline: Vec::new(),
        xmp_xml: None,
        doc_title: None,
        doc_author: None,
    };
    let built_chunks = chunk_document(&doc, config.chunk_target_tokens, config.chunk_overlap_tokens);

    let page_inserts: Vec<FilePageInsert> = doc
        .pages
        .iter()
        .map(|p| FilePageInsert {
            file_id,
            page_ord: p.page_ord,
            printed_label: p.printed_label.clone(),
            width_pts: p.width_pts,
            height_pts: p.height_pts,
            text_source: "ocr".to_string(),
        })
        .collect();

    let passage_inserts: Vec<PassageInsert> = built_chunks
        .iter()
        .map(|c| PassageInsert {
            document_id: loc.document_id,
            file_id,
            page_ord: c.page_ord,
            printed_label: c.printed_label.clone(),
            chunk_index: c.chunk_index,
            is_alt_formula: false,
            token_count: c.token_count,
            text_content: c.text_content.clone(),
            bboxes_blob: c.bboxes_blob.clone(),
        })
        .collect();

    let (old_pids, new_pids) = {
        let w = db.writer();
        let old_pids = get_file_non_alt_passage_ids(&w, file_id)?;
        let new_pids = replace_file_ocr_pages_and_passages(
            &w,
            file_id,
            page_count,
            &page_inserts,
            &passage_inserts,
        )?;

        let first_pages: Vec<&str> = doc
            .pages
            .iter()
            .take(6)
            .map(|p| p.raw_text.as_str())
            .collect();
        let last_page = doc.pages.last().map(|p| p.raw_text.as_str());
        let stem = Path::new(&loc.rel_path)
            .file_stem()
            .and_then(|s| s.to_str());
        let ids = extract_identifiers_and_heuristics_with_front_pages(
            None,
            None,
            None,
            &first_pages,
            last_page,
            page_count,
            stem,
            doc.pages.first(),
            doc.pages.get(1),
        );
        let _ = apply_extracted_identifiers_to_doc(&w, loc.document_id, &ids, None);

        let minhash_blob = compute_document_minhash_from_pages(
            doc.pages.iter().map(|p| (p.page_ord, p.raw_text.as_str())),
            page_count,
        )
        .map(|sig| pack_minhash(&sig));
        let _ = w.execute(
            "UPDATE documents SET minhash_sig = ?1 WHERE id = ?2",
            params![minhash_blob, loc.document_id],
        );

        let embed_stage = match ModelProfile::from_str_lossy(&config.ml_profile) {
            ModelProfile::Light => "embed_light",
            ModelProfile::Quality => "embed_quality",
        };
        let _ = enqueue_index_job(&w, file_id, "metadata", 20);
        let _ = enqueue_index_job(&w, file_id, embed_stage, 30);

        (old_pids, new_pids)
    };

    if !old_pids.is_empty() {
        bm25.delete_passages(&old_pids)?;
        if let Some(vec_idx) = vector_index {
            let _ = vec_idx.remove_keys(&old_pids);
        }
    }

    let bm25_batch: Vec<Bm25Passage> = new_pids
        .into_iter()
        .zip(passage_inserts)
        .map(|(pid, p)| Bm25Passage {
            passage_id: pid,
            document_id: loc.document_id as u64,
            file_id: file_id as u64,
            root_id: loc.root_id.clone(),
            text_content: p.text_content,
        })
        .collect();

    let passages_indexed = bm25_batch.len();
    bm25.add_passages(&bm25_batch)?;
    bm25.commit()?;

    Ok(OcrFileReport {
        file_id,
        document_id: loc.document_id,
        pages_processed,
        passages_indexed,
        languages_used: lang_arg,
    })
}

/// Marks `file_id` as queued for background OCR (`ocr_status = 'queued'`) and adds an `ocr` job.
pub fn enqueue_ocr_for_file(conn: &Connection, file_id: i64) -> Result<()> {
    set_file_ocr_status(conn, file_id, "queued", None)?;
    enqueue_index_job(conn, file_id, "ocr", 25)?;
    Ok(())
}

/// Queues all reachable files lacking a native text layer (`has_text_layer = 0 AND ocr_status = 'none'`).
pub fn enqueue_ocr_for_scanned_files(conn: &Connection) -> Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT f.id
         FROM files f
         JOIN source_roots sr ON sr.id = f.root_id
         WHERE sr.is_reachable = 1
           AND sr.is_enabled = 1
           AND f.has_text_layer = 0
           AND f.ocr_status = 'none'
           AND f.index_state IN ('bm25_done', 'ready')
         ORDER BY f.id ASC",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
    let mut file_ids = Vec::new();
    for r in rows {
        file_ids.push(r?);
    }
    drop(stmt);

    for fid in &file_ids {
        enqueue_ocr_for_file(conn, *fid)?;
    }
    Ok(file_ids.len())
}

/// Runs OCR sequentially over all files currently marked `ocr_status = 'queued'`.
pub fn run_pending_ocr_queue<F>(
    db: &Database,
    bm25: &Bm25Index,
    vector_index: Option<&VectorIndex>,
    cache_dir: &Path,
    config: &AppConfig,
    control: Option<&ScanControl>,
    mut progress_cb: F,
) -> Result<Vec<OcrFileReport>>
where
    F: FnMut(OcrProgressEvent),
{
    let file_ids = {
        let r = db.reader();
        let mut stmt = r.prepare(
            "SELECT f.id
             FROM files f
             JOIN source_roots sr ON sr.id = f.root_id
             WHERE sr.is_reachable = 1 AND sr.is_enabled = 1 AND f.ocr_status = 'queued'
             ORDER BY f.id ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        ids
    };

    let mut reports = Vec::new();
    for fid in file_ids {
        if let Some(ctrl) = control {
            if ctrl.wait_if_paused().is_err() || ctrl.is_cancelled() {
                break;
            }
        }
        if let Ok(rep) = run_ocr_for_file(
            db,
            bm25,
            vector_index,
            cache_dir,
            config,
            fid,
            control,
            &mut progress_cb,
        ) {
            let w = db.writer();
            let _ = w.execute(
                "DELETE FROM index_jobs WHERE file_id = ?1 AND stage = 'ocr'",
                params![fid],
            );
            reports.push(rep);
        }
    }
    Ok(reports)
}

#[allow(clippy::too_many_arguments)]
fn run_ocr_pdf<F>(
    pdf_path: &Path,
    file_id: i64,
    tesseract_bin: &str,
    lang_arg: &str,
    dpi: u32,
    max_pages: Option<u32>,
    ocr_tmp_dir: &Path,
    pdfium_lib_path: Option<&Path>,
    control: Option<&ScanControl>,
    progress_cb: &mut F,
) -> Result<(u32, Vec<ExtractedPage>)>
where
    F: FnMut(OcrProgressEvent),
{
    let pdf_path_owned = pdf_path.to_path_buf();
    let real_total_pages = with_pdfium(pdfium_lib_path, move |pdfium| {
        let doc = open_pdf_document(pdfium, &pdf_path_owned)?;
        Ok(doc.pages().len() as u32)
    })?;
    let target_pages = max_pages
        .map(|cap| real_total_pages.min(cap))
        .unwrap_or(real_total_pages);
    let mut pages = Vec::with_capacity(target_pages as usize);

    for batch_start in (0..target_pages).step_by(4) {
        if let Some(ctrl) = control {
            ctrl.wait_if_paused()?;
        }
        let batch_end = (batch_start + 4).min(target_pages);
        let pdf_batch_path = pdf_path.to_path_buf();
        let ocr_batch_dir = ocr_tmp_dir.to_path_buf();
        let rendered_batch = with_pdfium(pdfium_lib_path, move |pdfium| {
            let mut batch = Vec::with_capacity((batch_end - batch_start) as usize);
            let doc = open_pdf_document(pdfium, &pdf_batch_path)?;
            for idx in batch_start..batch_end {
                let page_ord = idx + 1;
                let page = doc.pages().get(idx as u16).map_err(|e| {
                    CoreError::Extract(format!("PDFium OCR get page p.{page_ord}: {e:?}"))
                })?;
                let width_pts = page.width().value;
                let height_pts = page.height().value;
                let printed_label = page
                    .label()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let target_w = ((width_pts / 72.0) * (dpi as f32))
                    .round()
                    .clamp(300.0, 6000.0) as Pixels;
                let bitmap = page
                    .render_with_config(&PdfRenderConfig::new().set_target_width(target_w))
                    .map_err(|e| {
                        CoreError::Extract(format!("PDFium OCR raster p.{page_ord}: {e:?}"))
                    })?;
                let bw = bitmap.width() as u32;
                let bh = bitmap.height() as u32;
                let rgba = bitmap.as_rgba_bytes();
                let tmp_png_path = ocr_batch_dir.join(format!("ocr_{file_id}_p{page_ord}.png"));
                let guard = TempOcrFile::new(tmp_png_path.clone());
                write_rgba_png(&tmp_png_path, bw, bh, &rgba)?;
                batch.push((page_ord, width_pts, height_pts, printed_label, tmp_png_path, guard));
            }
            Ok(batch)
        })?;

        for (page_ord, width_pts, height_pts, printed_label, tmp_png_path, _guard) in rendered_batch {
            if let Some(ctrl) = control {
                ctrl.wait_if_paused()?;
            }
            progress_cb(OcrProgressEvent {
                file_id,
                page_ord,
                total_pages: target_pages,
            });
            let tsv = invoke_tesseract_tsv(tesseract_bin, &tmp_png_path, lang_arg, dpi)?;
            pages.push(parse_tesseract_tsv(
                &tsv,
                page_ord,
                width_pts,
                height_pts,
                printed_label,
            )?);
        }
    }

    Ok((real_total_pages, pages))
}

fn load_existing_page_meta_map(
    db: &Database,
    file_id: i64,
) -> std::collections::HashMap<u32, (f32, f32, Option<String>)> {
    let r = db.reader();
    let mut out = std::collections::HashMap::new();
    let Ok(mut stmt) = r.prepare(
        "SELECT page_ord, width_pts, height_pts, printed_label
         FROM file_pages
         WHERE file_id = ?1",
    ) else {
        return out;
    };
    if let Ok(rows) = stmt.query_map(params![file_id], |row| {
        Ok((
            row.get::<_, i64>(0)? as u32,
            row.get::<_, f64>(1)? as f32,
            row.get::<_, f64>(2)? as f32,
            row.get::<_, Option<String>>(3)?,
        ))
    }) {
        for item in rows.flatten() {
            out.insert(item.0, (item.1, item.2, item.3));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn run_ocr_djvu<F>(
    djvu_path: &Path,
    file_id: i64,
    tesseract_bin: &str,
    djvused_bin: Option<&str>,
    ddjvu_bin: Option<&str>,
    lang_arg: &str,
    dpi: u32,
    max_pages: Option<u32>,
    ocr_tmp_dir: &Path,
    existing_page_meta: &std::collections::HashMap<u32, (f32, f32, Option<String>)>,
    control: Option<&ScanControl>,
    progress_cb: &mut F,
) -> Result<(u32, Vec<ExtractedPage>)>
where
    F: FnMut(OcrProgressEvent),
{
    use crate::extract::djvu::{
        classify_djvu_cli_failure, configure_djvu_tool_env, prepare_cli_input_path,
    };

    let djvused = resolve_external_tool(djvused_bin, "djvused");
    let ddjvu = resolve_external_tool(ddjvu_bin, "ddjvu");
    let prepared_input = prepare_cli_input_path(djvu_path)?;

    let mut count_cmd = Command::new(&djvused);
    configure_djvu_tool_env(&mut count_cmd, &djvused);
    let count_out = count_cmd
        .arg(prepared_input.path())
        .arg("-u")
        .arg("-e")
        .arg("n")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| CoreError::MissingExternalTool {
            tool: djvused.clone(),
            detail: e.to_string(),
        })?;
    if !count_out.status.success() {
        return Err(classify_djvu_cli_failure(
            "djvused",
            &djvused,
            count_out.status,
            &count_out.stderr,
        ));
    }
    let real_total_pages: u32 = String::from_utf8_lossy(&count_out.stdout)
        .trim_start_matches('\u{feff}')
        .trim()
        .parse()
        .map_err(|_| CoreError::CorruptFile("invalid DjVu page count".into()))?;
    let target_pages = max_pages
        .map(|cap| real_total_pages.min(cap))
        .unwrap_or(real_total_pages);

    let mut pages = Vec::with_capacity(target_pages as usize);
    for page_ord in 1..=target_pages {
        if let Some(ctrl) = control {
            ctrl.wait_if_paused()?;
        }
        progress_cb(OcrProgressEvent {
            file_id,
            page_ord,
            total_pages: target_pages,
        });

        let tmp_pnm_path = ocr_tmp_dir.join(format!("ocr_{file_id}_p{page_ord}.pnm"));
        let _guard = TempOcrFile::new(tmp_pnm_path.clone());

        let mut ddjvu_cmd = Command::new(&ddjvu);
        configure_djvu_tool_env(&mut ddjvu_cmd, &ddjvu);
        let ddjvu_out = ddjvu_cmd
            .arg("-format=pnm")
            .arg(format!("-page={page_ord}"))
            .arg(format!("-scale={dpi}"))
            .arg(prepared_input.path())
            .arg(&tmp_pnm_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| CoreError::MissingExternalTool {
                tool: ddjvu.clone(),
                detail: e.to_string(),
            })?;
        if !ddjvu_out.status.success() {
            return Err(classify_djvu_cli_failure(
                "ddjvu",
                &ddjvu,
                ddjvu_out.status,
                &ddjvu_out.stderr,
            ));
        }

        let (width_pts, height_pts, printed_label) = existing_page_meta
            .get(&page_ord)
            .cloned()
            .unwrap_or((0.0, 0.0, None));
        let tsv = invoke_tesseract_tsv(tesseract_bin, &tmp_pnm_path, lang_arg, dpi)?;
        pages.push(parse_tesseract_tsv(
            &tsv,
            page_ord,
            width_pts,
            height_pts,
            printed_label,
        )?);
    }

    Ok((real_total_pages, pages))
}

fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let file = fs::File::create(path)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder
        .write_header()
        .map_err(|e| CoreError::Extract(format!("OCR PNG header error: {e}")))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| CoreError::Extract(format!("OCR PNG write error: {e}")))?;
    Ok(())
}

fn invoke_tesseract_tsv(
    tesseract_bin: &str,
    image_path: &Path,
    lang_arg: &str,
    dpi: u32,
) -> Result<String> {
    invoke_tesseract_tsv_with_psm(tesseract_bin, image_path, lang_arg, dpi, None)
}

fn invoke_tesseract_tsv_with_psm(
    tesseract_bin: &str,
    image_path: &Path,
    lang_arg: &str,
    dpi: u32,
    psm: Option<u8>,
) -> Result<String> {
    let mut cmd = Command::new(tesseract_bin);
    configure_background_command(&mut cmd);
    cmd.arg(image_path).arg("stdout");
    if !lang_arg.trim().is_empty() {
        cmd.arg("-l").arg(lang_arg);
    }
    if let Some(mode) = psm {
        cmd.arg("--psm").arg(mode.to_string());
    }
    cmd.arg("--dpi").arg(dpi.to_string()).arg("tsv");

    let output = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| CoreError::MissingExternalTool {
            tool: tesseract_bin.to_string(),
            detail: format!("failed spawning tesseract: {e}"),
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(CoreError::Extract(format!(
            "tesseract exited with {}: {stderr}",
            output.status
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[derive(Debug, Clone)]
struct RegionWordBox {
    line_key: (u32, u32, u32),
    word_num: u32,
    text: String,
    bbox: NormalizedRect,
}

fn parse_tesseract_tsv_region_words(
    tsv: &str,
    crop_rect: NormalizedRect,
    eff_crop_w: f32,
    eff_crop_h: f32,
    quiet_px: f32,
) -> Vec<RegionWordBox> {
    if eff_crop_w <= 1.0 || eff_crop_h <= 1.0 {
        return Vec::new();
    }
    let mut words = Vec::new();
    for (idx, line) in tsv.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if idx == 0 && cols.first().map(|s| s.trim()) == Some("level") {
            continue;
        }
        if cols.len() < 12 {
            continue;
        }
        let Ok(level) = cols[0].trim().parse::<u32>() else {
            continue;
        };
        if level != 5 {
            continue;
        }
        let conf = cols[10].trim().parse::<f32>().unwrap_or(-1.0);
        let text = cols[11].trim();
        if conf < 0.0 || text.is_empty() {
            continue;
        }
        let block_num = cols[2].trim().parse::<u32>().unwrap_or(0);
        let par_num = cols[3].trim().parse::<u32>().unwrap_or(0);
        let line_num = cols[4].trim().parse::<u32>().unwrap_or(0);
        let word_num = cols[5].trim().parse::<u32>().unwrap_or(0);
        let left = cols[6].trim().parse::<f32>().unwrap_or(0.0);
        let top = cols[7].trim().parse::<f32>().unwrap_or(0.0);
        let width = cols[8].trim().parse::<f32>().unwrap_or(0.0);
        let height = cols[9].trim().parse::<f32>().unwrap_or(0.0);
        if width <= 0.0 || height <= 0.0 {
            continue;
        }

        let rx0 = ((left - quiet_px) / eff_crop_w).clamp(0.0, 1.0);
        let ry0 = ((top - quiet_px) / eff_crop_h).clamp(0.0, 1.0);
        let rx1 = ((left + width - quiet_px) / eff_crop_w).clamp(0.0, 1.0);
        let ry1 = ((top + height - quiet_px) / eff_crop_h).clamp(0.0, 1.0);
        if rx1 <= rx0 || ry1 <= ry0 {
            continue;
        }

        words.push(RegionWordBox {
            line_key: (block_num, par_num, line_num),
            word_num,
            text: text.to_string(),
            bbox: NormalizedRect {
                x: (crop_rect.x + rx0 * crop_rect.w).clamp(0.0, 1.0),
                y: (crop_rect.y + ry0 * crop_rect.h).clamp(0.0, 1.0),
                w: ((rx1 - rx0) * crop_rect.w).clamp(0.0, 1.0),
                h: ((ry1 - ry0) * crop_rect.h).clamp(0.0, 1.0),
            },
        });
    }
    words.sort_by_key(|w| (w.line_key, w.word_num));
    words
}

fn word_overlaps_highlighter_strokes(word: NormalizedRect, strokes: &[InkStroke]) -> bool {
    let wx0 = word.x;
    let wx1 = word.x + word.w;
    let wy0 = word.y;
    let wy1 = word.y + word.h;

    for st in strokes {
        if !st.tool.eq_ignore_ascii_case("highlighter") || st.points.is_empty() {
            continue;
        }
        let half_y = (st.width_norm * 0.65).max(0.011);
        let half_x = (st.width_norm * 0.45).max(0.008);
        let ex0 = wx0 - half_x;
        let ex1 = wx1 + half_x;
        let ey0 = wy0 - half_y;
        let ey1 = wy1 + half_y;

        if st.points.len() == 1 {
            let [px, py, _] = st.points[0];
            if px >= ex0 && px <= ex1 && py >= ey0 && py <= ey1 {
                return true;
            }
            continue;
        }

        for seg in st.points.windows(2) {
            let [x0, y0, _] = seg[0];
            let [x1, y1, _] = seg[1];
            // Fast AABB reject before sampling along the segment
            if x0.max(x1) < ex0 || x0.min(x1) > ex1 || y0.max(y1) < ey0 || y0.min(y1) > ey1 {
                continue;
            }
            let dist = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
            let steps = ((dist / 0.010).ceil() as usize).clamp(1, 128);
            for s in 0..=steps {
                let t = (s as f32) / (steps as f32);
                let sx = x0 + (x1 - x0) * t;
                let sy = y0 + (y1 - y0) * t;
                if sx >= ex0 && sx <= ex1 && sy >= ey0 && sy <= ey1 {
                    return true;
                }
            }
        }
    }
    false
}

fn join_region_words(words: &[&RegionWordBox]) -> String {
    let mut out = String::new();
    let mut prev_line: Option<(u32, u32, u32)> = None;

    for w in words {
        let token = w.text.trim();
        if token.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(token);
            prev_line = Some(w.line_key);
            continue;
        }
        let line_changed = prev_line != Some(w.line_key);
        let can_dehyphenate = line_changed
            && out.ends_with('-')
            && out
                .chars()
                .rev()
                .nth(1)
                .is_some_and(|c| c.is_alphabetic())
            && token
                .chars()
                .next()
                .is_some_and(|c| c.is_lowercase() && c.is_alphabetic());

        if can_dehyphenate {
            out.pop();
            out.push_str(token);
        } else {
            out.push(' ');
            out.push_str(token);
        }
        prev_line = Some(w.line_key);
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn filter_words_by_highlighter_strokes(
    words: &[RegionWordBox],
    highlighter_strokes: &[InkStroke],
) -> String {
    if words.is_empty() {
        return String::new();
    }
    if !highlighter_strokes.is_empty() {
        let touched: Vec<&RegionWordBox> = words
            .iter()
            .filter(|w| word_overlaps_highlighter_strokes(w.bbox, highlighter_strokes))
            .collect();
        if !touched.is_empty() {
            return join_region_words(&touched);
        }
    }
    let all_refs: Vec<&RegionWordBox> = words.iter().collect();
    join_region_words(&all_refs)
}

fn compute_region_crop_rect(
    rects: &[NormalizedRect],
    highlighter_strokes: &[InkStroke],
) -> Option<NormalizedRect> {
    let mut raw: Option<NormalizedRect> = None;

    if !highlighter_strokes.is_empty() {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for st in highlighter_strokes {
            if !st.tool.eq_ignore_ascii_case("highlighter") {
                continue;
            }
            let pad = (st.width_norm * 0.65).clamp(0.006, 0.16);
            for &[x, y, _] in &st.points {
                if !x.is_finite() || !y.is_finite() {
                    continue;
                }
                min_x = min_x.min((x - pad).clamp(0.0, 1.0));
                min_y = min_y.min((y - pad).clamp(0.0, 1.0));
                max_x = max_x.max((x + pad).clamp(0.0, 1.0));
                max_y = max_y.max((y + pad).clamp(0.0, 1.0));
            }
        }
        if min_x.is_finite() {
            raw = Some(NormalizedRect {
                x: min_x,
                y: min_y,
                w: (max_x - min_x).max(0.01),
                h: (max_y - min_y).max(0.01),
            });
        }
    }

    if raw.is_none() {
        raw = rects
            .iter()
            .copied()
            .filter(|r| {
                r.x.is_finite()
                    && r.y.is_finite()
                    && r.w.is_finite()
                    && r.h.is_finite()
                    && r.w > 0.0
                    && r.h > 0.0
            })
            .map(|r| NormalizedRect {
                x: r.x.clamp(0.0, 1.0),
                y: r.y.clamp(0.0, 1.0),
                w: r.w.clamp(0.0, 1.0),
                h: r.h.clamp(0.0, 1.0),
            })
            .reduce(|a, b| a.union(&b));
    }

    let r = raw?;
    if !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() {
        return None;
    }
    // Generous quiet padding around the highlight/snip so ascenders, descenders,
    // and start/end glyphs on scanned lines are never clipped at the crop edge.
    let pad_x = 0.016_f32;
    let pad_y = 0.016_f32;
    let x0 = (r.x - pad_x).clamp(0.0, 0.99);
    let y0 = (r.y - pad_y).clamp(0.0, 0.99);
    let x1 = (r.x + r.w + pad_x).clamp(x0 + 0.01, 1.0);
    let y1 = (r.y + r.h + pad_y).clamp(y0 + 0.01, 1.0);
    Some(NormalizedRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

struct BorderedCropRgba {
    /// Total output width including `2 * quiet_px` white border.
    width: u32,
    /// Total output height including `2 * quiet_px` white border.
    height: u32,
    /// Inner cropped content width in pixels (after optional 2x upscale).
    inner_w: u32,
    /// Inner cropped content height in pixels (after optional 2x upscale).
    inner_h: u32,
    quiet_px: u32,
    rgba: Vec<u8>,
}

fn slice_and_border_pixels(
    src_w: u32,
    src_h: u32,
    src_bytes: &[u8],
    channels: usize,
    crop_rect: NormalizedRect,
) -> Option<BorderedCropRgba> {
    if src_w == 0 || src_h == 0 || (channels != 3 && channels != 4) {
        return None;
    }
    let expected = (src_w as usize)
        .checked_mul(src_h as usize)?
        .checked_mul(channels)?;
    if src_bytes.len() < expected {
        return None;
    }
    let x0 = ((crop_rect.x * src_w as f32).floor() as u32).min(src_w.saturating_sub(1));
    let y0 = ((crop_rect.y * src_h as f32).floor() as u32).min(src_h.saturating_sub(1));
    let x1 = (((crop_rect.x + crop_rect.w) * src_w as f32).ceil() as u32)
        .clamp(x0 + 1, src_w);
    let y1 = (((crop_rect.y + crop_rect.h) * src_h as f32).ceil() as u32)
        .clamp(y0 + 1, src_h);
    let raw_w = x1 - x0;
    let raw_h = y1 - y0;
    if raw_w < 4 || raw_h < 4 || raw_w > 8192 || raw_h > 8192 {
        return None;
    }

    // Integer 2x upscale for tiny 1-line crops (< 96px tall) so small 8-9pt scanned fonts
    // hit Tesseract 5's optimal ~35px cap height without blurring.
    let scale: u32 = if raw_h < 96 && raw_w <= 1800 && raw_h <= 1200 {
        2
    } else {
        1
    };
    let inner_w = raw_w.checked_mul(scale)?;
    let inner_h = raw_h.checked_mul(scale)?;
    let quiet_px: u32 = 24;
    let out_w = inner_w.checked_add(quiet_px * 2)?;
    let out_h = inner_h.checked_add(quiet_px * 2)?;
    let out_bytes = (out_w as usize).checked_mul(out_h as usize)?.checked_mul(4)?;
    let mut out = vec![255u8; out_bytes];

    for dy in 0..raw_h {
        let src_row_off = (((y0 + dy) as usize) * (src_w as usize) + (x0 as usize)) * channels;
        for dx in 0..raw_w {
            let sp = src_row_off + (dx as usize) * channels;
            let px = [src_bytes[sp], src_bytes[sp + 1], src_bytes[sp + 2], 255u8];
            for sy in 0..scale {
                let oy = (quiet_px + dy * scale + sy) as usize;
                for sx in 0..scale {
                    let ox = (quiet_px + dx * scale + sx) as usize;
                    let dp = (oy * (out_w as usize) + ox) * 4;
                    out[dp..dp + 4].copy_from_slice(&px);
                }
            }
        }
    }

    Some(BorderedCropRgba {
        width: out_w,
        height: out_h,
        inner_w,
        inner_h,
        quiet_px,
        rgba: out,
    })
}

fn slice_and_border_rgba(
    src_w: u32,
    src_h: u32,
    src_rgba: &[u8],
    crop_rect: NormalizedRect,
) -> Option<BorderedCropRgba> {
    slice_and_border_pixels(src_w, src_h, src_rgba, 4, crop_rect)
}

fn decode_base64_minimal(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

fn decode_png_data_url_to_bordered_crop(data_url: &str) -> Option<BorderedCropRgba> {
    const MAX_PNG_DIM: u32 = 8192;
    const MAX_PNG_OUT_BYTES: usize = 64 * 1024 * 1024;

    let b64 = data_url.strip_prefix("data:image/png;base64,")?;
    let png_bytes = decode_base64_minimal(b64)?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(&png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let hdr = reader.info();
    if hdr.width == 0 || hdr.height == 0 || hdr.width > MAX_PNG_DIM || hdr.height > MAX_PNG_DIM {
        return None;
    }
    let out_size = reader.output_buffer_size()?;
    if out_size == 0 || out_size > MAX_PNG_OUT_BYTES {
        return None;
    }
    let mut buf = vec![0u8; out_size];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let w = info.width;
    let h = info.height;
    let rgba_bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if rgba_bytes > MAX_PNG_OUT_BYTES {
        return None;
    }
    let mut rgba = Vec::with_capacity(rgba_bytes);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(raw),
        png::ColorType::Rgb => {
            for px in raw.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for px in raw.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in raw {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        _ => return None,
    }
    slice_and_border_rgba(
        w,
        h,
        &rgba,
        NormalizedRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        },
    )
}

fn render_pdf_region_crop(
    pdf_path: &Path,
    page_ord: u32,
    crop_rect: NormalizedRect,
    dpi: u32,
    pdfium_lib_path: Option<&Path>,
) -> Result<Option<BorderedCropRgba>> {
    let path_owned = pdf_path.to_path_buf();
    let idx = page_ord.saturating_sub(1) as u16;
    with_pdfium(pdfium_lib_path, move |pdfium| {
        let doc = open_pdf_document(pdfium, &path_owned)?;
        let page = doc
            .pages()
            .get(idx)
            .map_err(|e| CoreError::Extract(format!("PDFium region OCR p.{page_ord}: {e:?}")))?;
        let width_pts = page.width().value.max(1.0);
        let target_w = ((width_pts / 72.0) * (dpi as f32))
            .round()
            .clamp(800.0, 4800.0) as Pixels;
        let bitmap = page
            .render_with_config(&PdfRenderConfig::new().set_target_width(target_w))
            .map_err(|e| {
                CoreError::Extract(format!("PDFium region OCR raster p.{page_ord}: {e:?}"))
            })?;
        let bw = bitmap.width() as u32;
        let bh = bitmap.height() as u32;
        let rgba = bitmap.as_rgba_bytes();
        Ok(slice_and_border_rgba(bw, bh, &rgba, crop_rect))
    })
}

fn render_djvu_region_crop(
    djvu_path: &Path,
    page_ord: u32,
    crop_rect: NormalizedRect,
    dpi: u32,
    ddjvu_bin: Option<&str>,
    ocr_tmp_dir: &Path,
) -> Result<Option<BorderedCropRgba>> {
    use crate::extract::djvu::{
        classify_djvu_cli_failure, configure_djvu_tool_env, prepare_cli_input_path,
    };

    let ddjvu = resolve_external_tool(ddjvu_bin, "ddjvu");
    let prepared = prepare_cli_input_path(djvu_path)?;
    let seq = REGION_OCR_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_ppm = ocr_tmp_dir.join(format!("region_djvu_{}_{seq}.ppm", std::process::id()));
    let _guard = TempOcrFile::new(tmp_ppm.clone());

    let mut cmd = Command::new(&ddjvu);
    configure_djvu_tool_env(&mut cmd, &ddjvu);
    let out = cmd
        .arg("-format=ppm")
        .arg(format!("-page={}", page_ord.max(1)))
        .arg(format!("-scale={dpi}"))
        .arg(prepared.path())
        .arg(&tmp_ppm)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| CoreError::MissingExternalTool {
            tool: ddjvu.clone(),
            detail: e.to_string(),
        })?;
    if !out.status.success() {
        return Err(classify_djvu_cli_failure(
            "ddjvu",
            &ddjvu,
            out.status,
            &out.stderr,
        ));
    }

    let ppm_bytes = fs::read(&tmp_ppm)?;
    let (w, h, rgb) = parse_p6_ppm(&ppm_bytes)?;
    Ok(slice_and_border_pixels(w, h, rgb, 3, crop_rect))
}

/// Performs fast, surgical OCR over ONLY the highlighted or snipped region of a single
/// scanned PDF/DjVu page so notes/highlights created on scanned documents immediately receive
/// exact searchable `quoted_text` without requiring full-document OCR first.
///
/// Engine order:
/// 1. Local Tesseract TSV (`--psm 6`, with `--psm 7` single-line retry) + word-level
///    stroke-corridor filtering for freehand highlighter sweeps (macOS, Windows, Ubuntu).
/// 2. Built-in OS bitmap OCR fallback (Apple Vision on macOS, `Windows.Media.Ocr` on Windows)
///    when Tesseract is not installed or produces no text on the crop.
#[allow(clippy::too_many_arguments)]
pub fn extract_page_region_ocr(
    file_path: &Path,
    format: &str,
    page_ord: u32,
    rects: &[NormalizedRect],
    highlighter_strokes: &[InkStroke],
    fallback_image_data_url: Option<&str>,
    cache_dir: &Path,
    config: &AppConfig,
) -> Result<String> {
    let Some(crop_rect) = compute_region_crop_rect(rects, highlighter_strokes) else {
        return Ok(String::new());
    };

    let ocr_tmp_dir = cache_dir.join("ocr_tmp");
    fs::create_dir_all(&ocr_tmp_dir)?;
    let dpi = config.ocr_dpi.clamp(220, 350);

    let mut used_fallback_snip_image = false;
    let rendered_crop = if file_path.is_file() {
        match format {
            "pdf" => render_pdf_region_crop(
                file_path,
                page_ord.max(1),
                crop_rect,
                dpi,
                config.pdfium_lib_path.as_deref(),
            )
            .ok()
            .flatten(),
            "djvu" => render_djvu_region_crop(
                file_path,
                page_ord.max(1),
                crop_rect,
                dpi,
                config.ddjvu_bin.as_deref(),
                &ocr_tmp_dir,
            )
            .ok()
            .flatten(),
            _ => None,
        }
    } else {
        None
    };

    let crop = match rendered_crop {
        Some(c) => c,
        None => match fallback_image_data_url.and_then(decode_png_data_url_to_bordered_crop) {
            Some(c) => {
                used_fallback_snip_image = true;
                c
            }
            None => return Ok(String::new()),
        },
    };

    // 1. Primary: Tesseract TSV with word-level stroke filtering (cross-platform: macOS/Windows/Linux)
    let tess = detect_tesseract_cached(
        config.tesseract_bin.as_deref(),
        config.ocr_languages.as_deref(),
    );
    if tess.available {
        let seq = REGION_OCR_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_png = ocr_tmp_dir.join(format!("region_{}_{seq}.png", std::process::id()));
        let _guard = TempOcrFile::new(tmp_png.clone());

        if write_rgba_png(&tmp_png, crop.width, crop.height, &crop.rgba).is_ok() {
            let lang_arg = tess.selected_langs.join("+");
            let mut words = invoke_tesseract_tsv_with_psm(
                &tess.tesseract_path,
                &tmp_png,
                &lang_arg,
                dpi,
                Some(6),
            )
            .map(|tsv| {
                parse_tesseract_tsv_region_words(
                    &tsv,
                    crop_rect,
                    crop.inner_w as f32,
                    crop.inner_h as f32,
                    crop.quiet_px as f32,
                )
            })
            .unwrap_or_default();

            if words.is_empty() && crop_rect.h < 0.06 {
                words = invoke_tesseract_tsv_with_psm(
                    &tess.tesseract_path,
                    &tmp_png,
                    &lang_arg,
                    dpi,
                    Some(7),
                )
                .map(|tsv| {
                    parse_tesseract_tsv_region_words(
                        &tsv,
                        crop_rect,
                        crop.inner_w as f32,
                        crop.inner_h as f32,
                        crop.quiet_px as f32,
                    )
                })
                .unwrap_or_default();
            }

            if !words.is_empty() {
                let effective_strokes: &[InkStroke] = if used_fallback_snip_image {
                    &[]
                } else {
                    highlighter_strokes
                };
                let text = filter_words_by_highlighter_strokes(&words, effective_strokes);
                if !text.trim().is_empty() {
                    return Ok(text);
                }
            }
        }
    }

    // 2. Zero-setup OS native fallback (Apple Vision on macOS, Windows.Media.Ocr on Windows)
    if let Ok(native_text) =
        recognize_rgba_image_native(crop.width, crop.height, &crop.rgba, &config.ui_language)
    {
        let trimmed = native_text.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }

    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tesseract_tsv_top_left_line_spans() {
        let sample_tsv = "\
level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext
1\t1\t0\t0\t0\t0\t0\t0\t1000\t2000\t-1\t
2\t1\t1\t0\t0\t0\t100\t200\t700\t120\t-1\t
4\t1\t1\t1\t1\t0\t100\t200\t700\t40\t-1\t
5\t1\t1\t1\t1\t1\t100\t200\t180\t40\t96.5\tTheorem
5\t1\t1\t1\t1\t2\t300\t200\t120\t40\t95.1\t3.14
4\t1\t1\t1\t2\t0\t100\t300\t600\t40\t-1\t
5\t1\t1\t1\t2\t1\t100\t300\t200\t40\t94.0\tGalois
5\t1\t1\t1\t2\t2\t320\t300\t180\t40\t93.0\tTheory
";

        let page = parse_tesseract_tsv(sample_tsv, 1, 595.0, 842.0, Some("iv".into())).unwrap();
        assert_eq!(page.page_ord, 1);
        assert_eq!(page.printed_label.as_deref(), Some("iv"));
        assert_eq!(page.spans.len(), 2);
        assert_eq!(page.spans[0].text, "Theorem 3.14");
        assert_eq!(page.spans[1].text, "Galois Theory");
        assert_eq!(page.raw_text, "Theorem 3.14\nGalois Theory");

        // Top-left normalized coordinates: line 1 x=100..420/1000, y=200..240/2000
        assert!((page.spans[0].bbox.x - 0.10).abs() < 1e-5);
        assert!((page.spans[0].bbox.y - 0.10).abs() < 1e-5);
        assert!((page.spans[0].bbox.w - 0.32).abs() < 1e-5);
        assert!((page.spans[0].bbox.h - 0.02).abs() < 1e-5);
        // Line 2 has larger y (lower down from top)
        assert!(page.spans[1].bbox.y > page.spans[0].bbox.y);
    }

    #[test]
    fn selects_installed_ocr_languages_respecting_preference() {
        let installed = vec![
            "eng".to_string(),
            "ita".to_string(),
            "osd".to_string(),
            "rus".to_string(),
        ];
        let default_sel = select_ocr_languages(&installed, None);
        assert_eq!(default_sel, vec!["eng", "ita"]);

        let custom_sel = select_ocr_languages(&installed, Some("rus+ita+zzz"));
        assert_eq!(custom_sel, vec!["rus", "ita"]);

        let fallback_only = vec!["osd".to_string(), "jpn".to_string()];
        assert_eq!(select_ocr_languages(&fallback_only, None), vec!["jpn"]);
    }

    fn glyph_5x7(ch: char) -> [&'static str; 7] {
        match ch {
            'M' => ["10001", "11011", "10101", "10001", "10001", "10001", "10001"],
            'A' => ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
            'T' => ["11111", "00100", "00100", "00100", "00100", "00100", "00100"],
            'H' => ["10001", "10001", "10001", "11111", "10001", "10001", "10001"],
            _ => ["00000"; 7],
        }
    }

    fn render_banner_pbm(text: &str, scale: usize) -> Vec<u8> {
        let chars: Vec<char> = text.chars().collect();
        let pad = 16 * scale;
        let char_adv = 8 * scale;
        let width = pad * 2 + chars.len() * char_adv;
        let height = pad * 2 + 7 * scale;
        let mut out = format!("P1\n{width} {height}\n").into_bytes();

        for py in 0..height {
            for px in 0..width {
                let mut bit = '0';
                if py >= pad && py < pad + 7 * scale && px >= pad {
                    let gx = px - pad;
                    let idx = gx / char_adv;
                    let cx = (gx % char_adv) / scale;
                    let cy = (py - pad) / scale;
                    if idx < chars.len() && cx < 5 && cy < 7 {
                        let row = glyph_5x7(chars[idx])[cy];
                        if row.as_bytes()[cx] == b'1' {
                            bit = '1';
                        }
                    }
                }
                out.push(bit as u8);
                out.push(b' ');
            }
            out.push(b'\n');
        }
        out
    }

    #[test]
    fn ocr_end_to_end_djvu_through_ddjvu_and_tesseract() {
        let tess = detect_tesseract(None, None);
        if !tess.available
            || Command::new(resolve_external_tool(None, "cjb2"))
                .arg("--help")
                .output()
                .is_err()
            || Command::new(resolve_external_tool(None, "ddjvu"))
                .arg("--help")
                .output()
                .is_err()
        {
            return;
        }

        let tmp = tempfile::tempdir().unwrap();
        let root_dir = tmp.path().join("library");
        let app_dir = tmp.path().join("appdata");
        fs::create_dir_all(&root_dir).unwrap();
        fs::create_dir_all(&app_dir).unwrap();

        let pbm_path = tmp.path().join("scan.pbm");
        let djvu_path = root_dir.join("scanned_math.djvu");
        fs::write(&pbm_path, render_banner_pbm("MATH", 8)).unwrap();
        let cjb2_status = Command::new(resolve_external_tool(None, "cjb2"))
            .arg(&pbm_path)
            .arg(&djvu_path)
            .status()
            .unwrap();
        assert!(cjb2_status.success());

        let djvu_bytes_before = fs::read(&djvu_path).unwrap();

        let db = Database::open(&app_dir.join("papero.db"), 2).unwrap();
        let bm25 = Bm25Index::open_or_create(&app_dir.join("tantivy")).unwrap();
        let cfg = AppConfig {
            ocr_languages: tess.selected_langs.first().cloned(),
            ..Default::default()
        };
        {
            let w = db.writer();
            crate::db::repos::roots::insert_source_root(
                &w,
                &crate::db::repos::roots::NewSourceRoot {
                    id: "r1".into(),
                    label: "Library".into(),
                    root_path: root_dir.to_string_lossy().into_owned(),
                    is_network_or_cloud: false,
                },
            )
            .unwrap();
        }
        crate::fs::scanner::rescan_sources(&db, Some(&bm25), None, None).unwrap();
        let file_id: i64 = {
            let r = db.reader();
            r.query_row("SELECT id FROM files LIMIT 1", [], |row| row.get(0))
                .unwrap()
        };

        let mut progress_events = Vec::new();
        let report = run_ocr_for_file(
            &db,
            &bm25,
            None,
            &app_dir.join("cache"),
            &cfg,
            file_id,
            None,
            |ev| progress_events.push(ev),
        )
        .unwrap();

        assert_eq!(report.pages_processed, 1);
        assert_eq!(progress_events.len(), 1);
        // Source file remains byte-identical and strictly read-only.
        assert_eq!(fs::read(&djvu_path).unwrap(), djvu_bytes_before);

        let (has_text, ocr_status, text_source): (i64, String, String) = {
            let r = db.reader();
            r.query_row(
                "SELECT f.has_text_layer, f.ocr_status, fp.text_source
                 FROM files f
                 JOIN file_pages fp ON fp.file_id = f.id
                 WHERE f.id = ?1 LIMIT 1",
                params![file_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(has_text, 1);
        assert_eq!(ocr_status, "done");
        assert_eq!(text_source, "ocr");
    }

    #[test]
    fn highlighter_stroke_filter_keeps_only_touched_words_and_dehyphenates() {
        let words = vec![
            RegionWordBox {
                line_key: (1, 1, 1),
                word_num: 1,
                text: "ignored".into(),
                bbox: NormalizedRect {
                    x: 0.10,
                    y: 0.27,
                    w: 0.12,
                    h: 0.014,
                },
            },
            RegionWordBox {
                line_key: (1, 1, 1),
                word_num: 2,
                text: "pseudo-".into(),
                bbox: NormalizedRect {
                    x: 0.52,
                    y: 0.27,
                    w: 0.14,
                    h: 0.014,
                },
            },
            RegionWordBox {
                line_key: (1, 1, 2),
                word_num: 1,
                text: "spectral".into(),
                bbox: NormalizedRect {
                    x: 0.52,
                    y: 0.295,
                    w: 0.15,
                    h: 0.014,
                },
            },
            RegionWordBox {
                line_key: (1, 1, 2),
                word_num: 2,
                text: "method".into(),
                bbox: NormalizedRect {
                    x: 0.69,
                    y: 0.295,
                    w: 0.12,
                    h: 0.014,
                },
            },
            RegionWordBox {
                line_key: (1, 1, 2),
                word_num: 3,
                text: "untouched".into(),
                bbox: NormalizedRect {
                    x: 0.86,
                    y: 0.295,
                    w: 0.11,
                    h: 0.014,
                },
            },
        ];

        let hi_strokes = vec![InkStroke {
            id: "h1".into(),
            tool: "highlighter".into(),
            color: "yellow".into(),
            width_norm: 0.022,
            points: vec![
                [0.51, 0.276, 0.55],
                [0.67, 0.276, 0.55],
                [0.52, 0.301, 0.55],
                [0.80, 0.301, 0.55],
            ],
        }];

        let filtered = filter_words_by_highlighter_strokes(&words, &hi_strokes);
        assert_eq!(filtered, "pseudospectral method");
    }

    #[test]
    fn region_ocr_extracts_text_from_scanned_djvu_highlighter_crop() {
        let tess = detect_tesseract(None, None);
        if !tess.available
            || Command::new(resolve_external_tool(None, "cjb2"))
                .arg("--help")
                .output()
                .is_err()
            || Command::new(resolve_external_tool(None, "ddjvu"))
                .arg("--help")
                .output()
                .is_err()
        {
            return;
        }

        let tmp = tempfile::tempdir().unwrap();
        let pbm_path = tmp.path().join("scan_hl.pbm");
        let djvu_path = tmp.path().join("scan_hl.djvu");
        fs::write(&pbm_path, render_banner_pbm("MATH", 8)).unwrap();
        let status = Command::new(resolve_external_tool(None, "cjb2"))
            .arg(&pbm_path)
            .arg(&djvu_path)
            .status()
            .unwrap();
        assert!(status.success());

        let hi_strokes = vec![InkStroke {
            id: "h1".into(),
            tool: "highlighter".into(),
            color: "yellow".into(),
            width_norm: 0.18,
            points: vec![[0.10, 0.50, 0.55], [0.90, 0.50, 0.55]],
        }];
        let cfg = AppConfig {
            ocr_languages: tess.selected_langs.first().cloned(),
            ..Default::default()
        };
        let text = extract_page_region_ocr(
            &djvu_path,
            "djvu",
            1,
            &[],
            &hi_strokes,
            None,
            &tmp.path().join("cache"),
            &cfg,
        )
        .unwrap();
        assert!(
            text.to_ascii_uppercase().contains("MATH"),
            "expected region OCR to recognize 'MATH', got: {text:?}"
        );
    }
}
