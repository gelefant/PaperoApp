use crate::db::Database;
use crate::error::{CoreError, Result};
pub use crate::extract::types::InkStroke;
use crate::extract::types::{unpack_bboxes, NormalizedRect};
use crate::ml::{LazyModelSlot, ModelProfile, OnnxEmbedder, OnnxReranker};
use crate::text_norm::normalize_math_text;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};
use serde::{Deserialize, Serialize};
use strsim::normalized_levenshtein;

const MAX_INK_STROKES_PER_ANNOTATION: usize = 2_000;
const MAX_INK_POINTS_PER_ANNOTATION: usize = 150_000;
const NOTE_RRF_K: f32 = 60.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TextNoteStyle {
    /// `'sans' | 'serif' | 'mono' | 'hand'`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Canonical page font size in PDF points (`6.0..=48.0`, default `12.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size_pt: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileAnnotation {
    pub id: i64,
    pub blake3_hash: String,
    pub page_ord: u32,
    /// `'highlight' | 'bookmark' | 'note' | 'snip' | 'ink'`
    pub kind: String,
    /// `'yellow' | 'green' | 'blue' | 'pink' | 'ink' | 'red'`
    pub color: String,
    pub rects: Vec<NormalizedRect>,
    pub quoted_text: String,
    pub note_markdown: String,
    #[serde(default)]
    pub image_data_url: Option<String>,
    #[serde(default)]
    pub strokes: Vec<InkStroke>,
    #[serde(default)]
    pub ink_transcript: String,
    #[serde(default)]
    pub context_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_style: Option<TextNoteStyle>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewFileAnnotation {
    pub page_ord: u32,
    pub kind: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub rects: Vec<NormalizedRect>,
    #[serde(default)]
    pub quoted_text: String,
    #[serde(default)]
    pub note_markdown: String,
    #[serde(default)]
    pub image_data_url: Option<String>,
    #[serde(default)]
    pub strokes: Vec<InkStroke>,
    #[serde(default)]
    pub ink_transcript: String,
    #[serde(default)]
    pub context_text: String,
    #[serde(default)]
    pub text_style: Option<TextNoteStyle>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateFileAnnotation {
    pub color: Option<String>,
    pub note_markdown: Option<String>,
    pub quoted_text: Option<String>,
    #[serde(default)]
    pub image_data_url: Option<String>,
    #[serde(default)]
    pub rects: Option<Vec<NormalizedRect>>,
    #[serde(default)]
    pub strokes: Option<Vec<InkStroke>>,
    #[serde(default)]
    pub ink_transcript: Option<String>,
    #[serde(default)]
    pub context_text: Option<String>,
    #[serde(default)]
    pub text_style: Option<TextNoteStyle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationSearchHit {
    pub annotation: FileAnnotation,
    pub document_id: Option<i64>,
    pub file_id: Option<i64>,
    pub doc_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileReadingState {
    pub blake3_hash: String,
    pub last_page_ord: u32,
    pub last_opened_at: Option<i64>,
    /// `'fit-width' | 'fit-page' | 'custom'`
    pub zoom_mode: String,
    pub custom_zoom: f32,
    /// `0 | 90 | 180 | 270`
    pub rotation_deg: i32,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingStatePatch {
    pub last_page_ord: Option<u32>,
    pub zoom_mode: Option<String>,
    pub custom_zoom: Option<f32>,
    pub rotation_deg: Option<i32>,
    #[serde(default)]
    pub touch_opened: bool,
}

pub struct AnnotationSemanticSearchContext<'a, FE, FR>
where
    FE: FnOnce() -> Result<OnnxEmbedder>,
    FR: FnOnce() -> Result<OnnxReranker>,
{
    pub profile: ModelProfile,
    pub embedder_slot: &'a LazyModelSlot<OnnxEmbedder>,
    pub embedder_loader: FE,
    pub reranker_slot: Option<&'a LazyModelSlot<OnnxReranker>>,
    pub reranker_loader: Option<FR>,
}

fn default_color() -> String {
    "yellow".to_string()
}

fn normalize_kind(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "bookmark" => "bookmark",
        "note" => "note",
        "snip" => "snip",
        "ink" => "ink",
        _ => "highlight",
    }
}

fn normalize_color(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "green" => "green",
        "blue" => "blue",
        "pink" => "pink",
        "ink" => "ink",
        "red" => "red",
        _ => "yellow",
    }
}

fn normalize_stroke_tool(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "highlighter" => "highlighter",
        _ => "pen",
    }
}

fn normalize_font_family(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "serif" => "serif",
        "mono" | "monospace" => "mono",
        "hand" | "cursive" => "hand",
        _ => "sans",
    }
}

fn sanitize_text_style(raw: Option<&TextNoteStyle>) -> Option<TextNoteStyle> {
    let s = raw?;
    let font_family = s
        .font_family
        .as_deref()
        .map(|f| normalize_font_family(f).to_string());
    let font_size_pt = s
        .font_size_pt
        .filter(|v| v.is_finite())
        .map(|v| (v.clamp(6.0, 48.0) * 2.0).round() * 0.5);
    if font_family.is_none() && font_size_pt.is_none() {
        None
    } else {
        Some(TextNoteStyle {
            font_family,
            font_size_pt,
        })
    }
}

fn parse_style_json(raw: &str) -> Option<TextNoteStyle> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return None;
    }
    let parsed: TextNoteStyle = serde_json::from_str(trimmed).ok()?;
    sanitize_text_style(Some(&parsed))
}

fn encode_style_json(style: Option<&TextNoteStyle>) -> Result<String> {
    match sanitize_text_style(style) {
        Some(clean) => Ok(serde_json::to_string(&clean)?),
        None => Ok("{}".to_string()),
    }
}

fn sanitize_image_data_url(raw: Option<&str>) -> Result<Option<String>> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let valid_prefix = trimmed.starts_with("data:image/png;base64,")
        || trimmed.starts_with("data:image/jpeg;base64,")
        || trimmed.starts_with("data:image/webp;base64,");
    if !valid_prefix {
        return Err(CoreError::Config(
            "Invalid annotation image format (expected PNG/JPEG/WebP data URL).".into(),
        ));
    }
    if trimmed.len() > 2_800_000 {
        return Err(CoreError::Config(
            "Annotation image exceeds maximum size limit (2 MB).".into(),
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn sanitize_strokes(strokes: &[InkStroke]) -> Result<Vec<InkStroke>> {
    if strokes.len() > MAX_INK_STROKES_PER_ANNOTATION {
        return Err(CoreError::Config(format!(
            "Too many strokes in a single ink annotation (max {MAX_INK_STROKES_PER_ANNOTATION})."
        )));
    }
    let mut out = Vec::with_capacity(strokes.len());
    let mut total_pts = 0usize;
    for (idx, st) in strokes.iter().enumerate() {
        let mut pts = Vec::with_capacity(st.points.len());
        for &[x, y, p] in &st.points {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let pr = if p.is_finite() { p.clamp(0.05, 1.0) } else { 0.5 };
            pts.push([x.clamp(0.0, 1.0), y.clamp(0.0, 1.0), pr]);
        }
        if pts.is_empty() {
            continue;
        }
        total_pts += pts.len();
        if total_pts > MAX_INK_POINTS_PER_ANNOTATION {
            return Err(CoreError::Config(format!(
                "Ink annotation exceeds maximum point limit ({MAX_INK_POINTS_PER_ANNOTATION})."
            )));
        }
        let id = if st.id.trim().is_empty() {
            format!("s{idx}")
        } else {
            st.id.trim().to_string()
        };
        let width_norm = if st.width_norm.is_finite() {
            st.width_norm.clamp(0.0005, 0.08)
        } else {
            0.0028
        };
        out.push(InkStroke {
            id,
            tool: normalize_stroke_tool(&st.tool).to_string(),
            color: normalize_color(&st.color).to_string(),
            width_norm,
            points: pts,
        });
    }
    Ok(out)
}

fn strokes_bounding_rect(strokes: &[InkStroke]) -> Option<NormalizedRect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for st in strokes {
        let pad = (st.width_norm * 0.5).clamp(0.002, 0.02);
        for &[x, y, _] in &st.points {
            min_x = min_x.min((x - pad).clamp(0.0, 1.0));
            min_y = min_y.min((y - pad).clamp(0.0, 1.0));
            max_x = max_x.max((x + pad).clamp(0.0, 1.0));
            max_y = max_y.max((y + pad).clamp(0.0, 1.0));
        }
    }
    if !min_x.is_finite() {
        return None;
    }
    Some(NormalizedRect {
        x: min_x,
        y: min_y,
        w: (max_x - min_x).max(0.008),
        h: (max_y - min_y).max(0.008),
    })
}

pub fn normalize_reading_status(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "reading" => "reading",
        "read" => "read",
        _ => "unread",
    }
}

fn normalize_zoom_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fit-page" => "fit-page",
        "custom" => "custom",
        _ => "fit-width",
    }
}

fn normalize_rotation(deg: i32) -> i32 {
    let rem = deg.rem_euclid(360);
    match (rem + 45) / 90 % 4 {
        1 => 90,
        2 => 180,
        3 => 270,
        _ => 0,
    }
}

fn build_search_norm(
    kind: &str,
    quoted: &str,
    note: &str,
    ink_transcript: &str,
    context_text: &str,
) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(4);
    for s in [quoted, note, ink_transcript, context_text] {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed);
        }
    }
    let combined = if parts.is_empty() {
        match kind {
            "snip" => "snip ritaglio formula diagram".to_string(),
            "ink" => "ink mano handwritten disegno".to_string(),
            _ => String::new(),
        }
    } else {
        parts.join(" ")
    };
    normalize_math_text(&combined)
}

/// Builds clean multilingual text representing an annotation for local ONNX semantic embeddings.
pub fn build_annotation_embed_text(
    quoted: &str,
    note: &str,
    ink_transcript: &str,
    context_text: &str,
    doc_title: &str,
) -> String {
    let mut sections: Vec<&str> = Vec::with_capacity(5);
    for s in [note, ink_transcript, quoted, context_text] {
        let t = s.trim();
        if !t.is_empty() {
            sections.push(t);
        }
    }
    if sections.is_empty() {
        return String::new();
    }
    let title = doc_title.trim();
    if !title.is_empty() {
        sections.push(title);
    }
    sections.join("\n")
}

fn pack_f32_vec(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

fn unpack_f32_vec(blob: &[u8]) -> Vec<f32> {
    let (chunks, _) = blob.as_chunks::<4>();
    let mut out = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        out.push(f32::from_le_bytes(*chunk));
    }
    out
}

fn dot_product(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn embed_column_for_profile(profile: ModelProfile) -> &'static str {
    match profile {
        ModelProfile::Light => "embed_light_blob",
        ModelProfile::Quality => "embed_quality_blob",
    }
}

fn lookup_file_hash(conn: &Connection, file_id: i64) -> Result<String> {
    conn.query_row(
        "SELECT blake3_hash FROM files WHERE id = ?1",
        params![file_id],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .ok_or_else(|| CoreError::NotFound(format!("file {file_id}")))
}

pub fn lookup_document_id_for_file(conn: &Connection, file_id: i64) -> Result<Option<i64>> {
    conn.query_row(
        "SELECT document_id FROM files WHERE id = ?1",
        params![file_id],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .map_err(Into::into)
}

pub fn lookup_file_id_for_hash(conn: &Connection, blake3_hash: &str) -> Result<Option<i64>> {
    conn.query_row(
        "SELECT id FROM files WHERE blake3_hash = ?1 LIMIT 1",
        params![blake3_hash],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .map_err(Into::into)
}

pub fn lookup_file_has_text_layer(conn: &Connection, file_id: i64) -> bool {
    conn.query_row(
        "SELECT has_text_layer FROM files WHERE id = ?1",
        params![file_id],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .ok()
    .flatten()
    .is_some_and(|v| v != 0)
}

pub fn lookup_page_aspect_for_file(conn: &Connection, file_id: i64, page_ord: u32) -> f32 {
    conn.query_row(
        "SELECT width_pts, height_pts FROM file_pages WHERE file_id = ?1 AND page_ord = ?2",
        params![file_id, page_ord.max(1) as i64],
        |r| Ok((r.get::<_, f64>(0)?, r.get::<_, f64>(1)?)),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|(w, h)| {
        if w > 1.0 && h > 1.0 {
            Some((w / h) as f32)
        } else {
            None
        }
    })
    .unwrap_or(0.707)
}

fn truncate_clean_snippet(raw: &str, max_chars: usize) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut cut: String = collapsed.chars().take(max_chars).collect();
    if let Some(pos) = cut.rfind(' ') {
        if pos > max_chars / 2 {
            cut.truncate(pos);
        }
    }
    format!("{cut}…")
}

/// Automatically anchors a handwritten ink note (or visual snip) to the adjacent/underlying
/// PDF/DjVu passage and statement label on the same page using `passages.bboxes_blob`.
/// Expands vertically slightly and scans across the full horizontal width so margin notes
/// written in the white border next to a theorem or equation inherit its exact context.
pub fn extract_spatial_context_for_rect(
    conn: &Connection,
    file_id: i64,
    page_ord: u32,
    rect: NormalizedRect,
) -> Result<String> {
    let mut stmt = conn.prepare(
        "SELECT text_content, bboxes_blob, statement_label
         FROM passages
         WHERE file_id = ?1 AND page_ord = ?2
         ORDER BY chunk_index ASC",
    )?;

    let band_top = (rect.y - 0.035).clamp(0.0, 1.0);
    let band_bot = (rect.y + rect.h + 0.035).clamp(0.0, 1.0);
    let rect_right = (rect.x + rect.w).clamp(0.0, 1.0);
    let rect_mid_y = rect.y + rect.h * 0.5;

    let mut scored: Vec<(f32, Option<String>, String)> = Vec::new();
    let rows = stmt.query_map(params![file_id, page_ord.max(1) as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;

    for row in rows {
        let (text, blob, stmt_label) = row?;
        if text.trim().is_empty() {
            continue;
        }
        let bboxes = unpack_bboxes(&blob);
        if bboxes.is_empty() {
            // Fallback when passage lacks line boxes: give modest page-level proximity score
            scored.push((0.15, stmt_label, text));
            continue;
        }

        let mut best_box_score = 0.0_f32;
        for b in &bboxes {
            let b_top = b.y;
            let b_bot = b.y + b.h;
            let b_right = b.x + b.w;

            let v_overlap = (band_bot.min(b_bot) - band_top.max(b_top)).max(0.0);
            if v_overlap <= 0.0 {
                // Also accept very close vertical neighbors within 0.08 of page height
                let v_dist = if b_bot < band_top {
                    band_top - b_bot
                } else {
                    b_top - band_bot
                };
                if v_dist > 0.08 {
                    continue;
                }
                let near_score = (0.08 - v_dist) * 2.5;
                if near_score > best_box_score {
                    best_box_score = near_score;
                }
                continue;
            }

            let h_overlap = (rect_right.min(b_right) - rect.x.max(b.x)).max(0.0);
            let h_dist = if h_overlap > 0.0 {
                0.0
            } else if b_right < rect.x {
                rect.x - b_right
            } else {
                b.x - rect_right
            };
            let b_mid_y = b.y + b.h * 0.5;
            let center_bonus = (1.0 - (b_mid_y - rect_mid_y).abs().min(0.25) * 4.0).max(0.0);

            // Direct overlap gets highest weight; horizontal margin adjacency still scores strongly
            let score = if h_overlap > 0.0 {
                3.0 + v_overlap * 4.0 + center_bonus
            } else {
                1.5 + v_overlap * 3.0 + center_bonus - h_dist * 0.8
            };
            if score > best_box_score {
                best_box_score = score;
            }
        }

        if best_box_score > 0.05 {
            scored.push((best_box_score, stmt_label, text));
        }
    }

    if scored.is_empty() {
        return Ok(String::new());
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut out_parts: Vec<String> = Vec::new();
    let mut used_chars = 0usize;
    for (_, stmt_label, text) in scored.into_iter().take(2) {
        let budget = 280usize.saturating_sub(used_chars);
        if budget < 40 {
            break;
        }
        let prefix = stmt_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|l| format!("[{l}] "))
            .unwrap_or_default();
        let snip = truncate_clean_snippet(&text, budget.saturating_sub(prefix.len()).max(32));
        let piece = format!("{prefix}{snip}");
        used_chars += piece.chars().count() + 3;
        out_parts.push(piece);
    }

    Ok(out_parts.join(" · "))
}

fn row_to_annotation(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileAnnotation> {
    let rects_raw: String = r.get(5)?;
    let rects: Vec<NormalizedRect> = serde_json::from_str(&rects_raw).unwrap_or_default();
    let strokes_raw: String = r.get(11)?;
    let strokes: Vec<InkStroke> = serde_json::from_str(&strokes_raw).unwrap_or_default();
    let style_raw: String = r.get::<_, Option<String>>(14)?.unwrap_or_default();
    let text_style = parse_style_json(&style_raw);
    Ok(FileAnnotation {
        id: r.get(0)?,
        blake3_hash: r.get(1)?,
        page_ord: r.get::<_, i64>(2)?.max(1) as u32,
        kind: r.get(3)?,
        color: r.get(4)?,
        rects,
        quoted_text: r.get(6)?,
        note_markdown: r.get(7)?,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        image_data_url: r.get(10)?,
        strokes,
        ink_transcript: r.get(12)?,
        context_text: r.get(13)?,
        text_style,
    })
}

pub fn list_annotations_for_hash(
    conn: &Connection,
    blake3_hash: &str,
) -> Result<Vec<FileAnnotation>> {
    let mut stmt = conn.prepare(
        "SELECT id, blake3_hash, page_ord, kind, color, rects_json, quoted_text, note_markdown,
                created_at, updated_at, image_data_url, strokes_json, ink_transcript, context_text, style_json
         FROM file_annotations
         WHERE blake3_hash = ?1
         ORDER BY page_ord ASC, created_at ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![blake3_hash], row_to_annotation)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn list_annotations_for_file(conn: &Connection, file_id: i64) -> Result<Vec<FileAnnotation>> {
    let hash = lookup_file_hash(conn, file_id)?;
    list_annotations_for_hash(conn, &hash)
}

pub fn list_all_ink_annotations(
    conn: &Connection,
    only_empty_transcript: bool,
) -> Result<Vec<FileAnnotation>> {
    let mut stmt = conn.prepare(
        "SELECT id, blake3_hash, page_ord, kind, color, rects_json, quoted_text, note_markdown,
                created_at, updated_at, image_data_url, strokes_json, ink_transcript, context_text, style_json
         FROM file_annotations
         WHERE kind IN ('ink', 'snip')
         ORDER BY updated_at DESC, id DESC",
    )?;
    let rows = stmt.query_map([], row_to_annotation)?;
    let all = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    if !only_empty_transcript {
        return Ok(all);
    }
    Ok(all
        .into_iter()
        .filter(|a| {
            if a.kind == "snip" {
                return a.quoted_text.trim().is_empty();
            }
            let needs_pen = crate::extract::ink_ocr::has_pen_strokes(&a.strokes)
                && a.ink_transcript.trim().is_empty();
            let needs_hi = crate::extract::ink_ocr::has_highlighter_strokes(&a.strokes)
                && a.quoted_text.trim().is_empty();
            needs_pen || needs_hi
        })
        .collect())
}

pub fn create_annotation_for_file(
    conn: &Connection,
    file_id: i64,
    input: &NewFileAnnotation,
) -> Result<FileAnnotation> {
    let hash = lookup_file_hash(conn, file_id)?;
    let mut enriched = input.clone();
    let kind = normalize_kind(&enriched.kind);
    if matches!(kind, "ink" | "snip" | "note")
        && enriched.context_text.trim().is_empty()
        && enriched.quoted_text.trim().is_empty()
    {
        let union_rect = enriched
            .rects
            .iter()
            .copied()
            .reduce(|acc, r| acc.union(&r))
            .or_else(|| strokes_bounding_rect(&enriched.strokes));
        if let Some(rect) = union_rect {
            if let Ok(ctx) = extract_spatial_context_for_rect(conn, file_id, enriched.page_ord, rect)
            {
                enriched.context_text = ctx;
            }
        }
    }
    create_annotation_for_hash(conn, &hash, &enriched)
}

pub fn create_annotation_for_hash(
    conn: &Connection,
    blake3_hash: &str,
    input: &NewFileAnnotation,
) -> Result<FileAnnotation> {
    let now = chrono::Utc::now().timestamp();
    let kind = normalize_kind(&input.kind);
    let color = normalize_color(&input.color);
    let page_ord = input.page_ord.max(1);
    let strokes = sanitize_strokes(&input.strokes)?;
    if kind == "ink" && strokes.is_empty() {
        return Err(CoreError::Config(
            "Handwritten ink annotation must contain at least one stroke.".into(),
        ));
    }
    let rects = if input.rects.is_empty() && kind == "ink" {
        strokes_bounding_rect(&strokes).into_iter().collect()
    } else {
        input.rects.clone()
    };
    let rects_json = serde_json::to_string(&rects)?;
    let strokes_json = serde_json::to_string(&strokes)?;
    let quoted = input.quoted_text.trim().to_string();
    let note = input.note_markdown.trim().to_string();
    let ink_transcript = input.ink_transcript.trim().to_string();
    let context_text = input.context_text.trim().to_string();
    let style_json = encode_style_json(input.text_style.as_ref())?;
    let image_data_url = sanitize_image_data_url(input.image_data_url.as_deref())?;
    let search_norm = build_search_norm(kind, &quoted, &note, &ink_transcript, &context_text);

    conn.execute(
        "INSERT INTO file_annotations (
            blake3_hash, page_ord, kind, color, rects_json,
            quoted_text, note_markdown, image_data_url, strokes_json,
            ink_transcript, context_text, style_json, embed_light_blob, embed_quality_blob,
            search_norm, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, NULL, ?13, ?14, ?14)",
        params![
            blake3_hash,
            page_ord as i64,
            kind,
            color,
            rects_json,
            quoted,
            note,
            image_data_url,
            strokes_json,
            ink_transcript,
            context_text,
            style_json,
            search_norm,
            now
        ],
    )?;
    let id = conn.last_insert_rowid();
    get_annotation_by_id(conn, id)?
        .ok_or_else(|| CoreError::NotFound(format!("annotation {id}")))
}

pub fn get_annotation_by_id(conn: &Connection, id: i64) -> Result<Option<FileAnnotation>> {
    conn.query_row(
        "SELECT id, blake3_hash, page_ord, kind, color, rects_json, quoted_text, note_markdown,
                created_at, updated_at, image_data_url, strokes_json, ink_transcript, context_text, style_json
         FROM file_annotations WHERE id = ?1",
        params![id],
        row_to_annotation,
    )
    .optional()
    .map_err(Into::into)
}

pub fn update_annotation(
    conn: &Connection,
    id: i64,
    patch: &UpdateFileAnnotation,
) -> Result<FileAnnotation> {
    let existing = get_annotation_by_id(conn, id)?
        .ok_or_else(|| CoreError::NotFound(format!("annotation {id}")))?;
    let color = patch
        .color
        .as_deref()
        .map(normalize_color)
        .unwrap_or(existing.color.as_str())
        .to_string();
    let quoted = patch
        .quoted_text
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| existing.quoted_text.clone());
    let note = patch
        .note_markdown
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| existing.note_markdown.clone());
    let image_data_url = match patch.image_data_url.as_deref() {
        Some(raw) => sanitize_image_data_url(Some(raw))?,
        None => existing.image_data_url.clone(),
    };
    let strokes = match patch.strokes.as_deref() {
        Some(raw) => {
            let cleaned = sanitize_strokes(raw)?;
            if existing.kind == "ink" && cleaned.is_empty() {
                return Err(CoreError::Config(
                    "Handwritten ink annotation cannot be empty; delete it instead.".into(),
                ));
            }
            cleaned
        }
        None => existing.strokes.clone(),
    };
    let rects = match patch.rects.as_ref() {
        Some(r) => r.clone(),
        None if patch.strokes.is_some() && existing.kind == "ink" => {
            strokes_bounding_rect(&strokes)
                .map(|r| vec![r])
                .unwrap_or_else(|| existing.rects.clone())
        }
        None => existing.rects.clone(),
    };
    let ink_transcript = patch
        .ink_transcript
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| existing.ink_transcript.clone());

    let mut context_text = patch
        .context_text
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| existing.context_text.clone());

    // Refresh spatial context automatically when an ink or visual text-box note's geometry changes
    let is_spatial_box_or_ink =
        existing.kind == "ink" || (existing.kind == "note" && quoted.is_empty());
    if is_spatial_box_or_ink
        && (patch.strokes.is_some() || patch.rects.is_some())
        && patch.context_text.is_none()
    {
        if let Some(union_rect) = rects.iter().copied().reduce(|a, b| a.union(&b)) {
            let file_id_opt: Option<i64> = conn
                .query_row(
                    "SELECT id FROM files WHERE blake3_hash = ?1 LIMIT 1",
                    params![existing.blake3_hash],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(fid) = file_id_opt {
                if let Ok(ctx) = extract_spatial_context_for_rect(conn, fid, existing.page_ord, union_rect) {
                    if !ctx.is_empty() {
                        context_text = ctx;
                    }
                }
            }
        }
    }

    let merged_style = match patch.text_style.as_ref() {
        Some(incoming) => {
            let base = existing.text_style.clone().unwrap_or_default();
            sanitize_text_style(Some(&TextNoteStyle {
                font_family: incoming.font_family.clone().or(base.font_family),
                font_size_pt: incoming.font_size_pt.or(base.font_size_pt),
            }))
        }
        None => existing.text_style.clone(),
    };
    let style_json = encode_style_json(merged_style.as_ref())?;

    let text_changed = quoted != existing.quoted_text
        || note != existing.note_markdown
        || ink_transcript != existing.ink_transcript
        || context_text != existing.context_text;

    let rects_json = serde_json::to_string(&rects)?;
    let strokes_json = serde_json::to_string(&strokes)?;
    let search_norm = build_search_norm(&existing.kind, &quoted, &note, &ink_transcript, &context_text);
    let now = chrono::Utc::now().timestamp();

    if text_changed {
        conn.execute(
            "UPDATE file_annotations
             SET color = ?1, rects_json = ?2, quoted_text = ?3, note_markdown = ?4,
                 image_data_url = ?5, strokes_json = ?6, ink_transcript = ?7, context_text = ?8,
                 style_json = ?9,
                 embed_light_blob = NULL, embed_quality_blob = NULL,
                 search_norm = ?10, updated_at = ?11
             WHERE id = ?12",
            params![
                color,
                rects_json,
                quoted,
                note,
                image_data_url,
                strokes_json,
                ink_transcript,
                context_text,
                style_json,
                search_norm,
                now,
                id
            ],
        )?;
    } else {
        conn.execute(
            "UPDATE file_annotations
             SET color = ?1, rects_json = ?2, quoted_text = ?3, note_markdown = ?4,
                 image_data_url = ?5, strokes_json = ?6, ink_transcript = ?7, context_text = ?8,
                 style_json = ?9,
                 search_norm = ?10, updated_at = ?11
             WHERE id = ?12",
            params![
                color,
                rects_json,
                quoted,
                note,
                image_data_url,
                strokes_json,
                ink_transcript,
                context_text,
                style_json,
                search_norm,
                now,
                id
            ],
        )?;
    }

    get_annotation_by_id(conn, id)?
        .ok_or_else(|| CoreError::NotFound(format!("annotation {id}")))
}

/// Updates only the recognized handwriting transcript for an ink annotation (background OCR job),
/// rebuilding `search_norm` and invalidating cached embeddings if the transcript changed.
pub fn set_annotation_ink_transcript(
    conn: &Connection,
    id: i64,
    transcript: &str,
) -> Result<Option<FileAnnotation>> {
    set_annotation_ink_transcript_checked(conn, id, transcript, None)
}

/// Optimistic variant of [`set_annotation_ink_transcript`]: skips the write when
/// `expected_updated_at` is supplied and the user has modified the annotation in the interim.
pub fn set_annotation_ink_transcript_checked(
    conn: &Connection,
    id: i64,
    transcript: &str,
    expected_updated_at: Option<i64>,
) -> Result<Option<FileAnnotation>> {
    let Some(existing) = get_annotation_by_id(conn, id)? else {
        return Ok(None);
    };
    if let Some(expected_ts) = expected_updated_at {
        if existing.updated_at != expected_ts && !existing.ink_transcript.trim().is_empty() {
            return Ok(None);
        }
    }
    let cleaned = transcript.trim().to_string();
    if cleaned == existing.ink_transcript {
        return Ok(Some(existing));
    }
    let search_norm = build_search_norm(
        &existing.kind,
        &existing.quoted_text,
        &existing.note_markdown,
        &cleaned,
        &existing.context_text,
    );
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "UPDATE file_annotations
         SET ink_transcript = ?1, search_norm = ?2,
             embed_light_blob = NULL, embed_quality_blob = NULL,
             updated_at = ?3
         WHERE id = ?4",
        params![cleaned, search_norm, now, id],
    )?;
    get_annotation_by_id(conn, id)
}

/// Updates only the extracted `quoted_text` for a scanned highlight/snip annotation
/// (background page-region OCR job), rebuilding `search_norm` and invalidating cached
/// embeddings so the highlighted passage becomes immediately searchable.
pub fn set_annotation_quoted_text(
    conn: &Connection,
    id: i64,
    quoted_text: &str,
) -> Result<Option<FileAnnotation>> {
    set_annotation_quoted_text_checked(conn, id, quoted_text, None)
}

/// Optimistic variant of [`set_annotation_quoted_text`]: skips overwriting a manually edited
/// quote if the annotation changed while background region OCR was running.
pub fn set_annotation_quoted_text_checked(
    conn: &Connection,
    id: i64,
    quoted_text: &str,
    expected_updated_at: Option<i64>,
) -> Result<Option<FileAnnotation>> {
    let Some(existing) = get_annotation_by_id(conn, id)? else {
        return Ok(None);
    };
    if let Some(expected_ts) = expected_updated_at {
        if existing.updated_at != expected_ts && !existing.quoted_text.trim().is_empty() {
            return Ok(None);
        }
    }
    let cleaned = quoted_text.trim().to_string();
    if cleaned == existing.quoted_text {
        return Ok(Some(existing));
    }
    let search_norm = build_search_norm(
        &existing.kind,
        &cleaned,
        &existing.note_markdown,
        &existing.ink_transcript,
        &existing.context_text,
    );
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "UPDATE file_annotations
         SET quoted_text = ?1, search_norm = ?2,
             embed_light_blob = NULL, embed_quality_blob = NULL,
             updated_at = ?3
         WHERE id = ?4",
        params![cleaned, search_norm, now, id],
    )?;
    get_annotation_by_id(conn, id)
}

pub fn delete_annotation(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM file_annotations WHERE id = ?1", params![id])?;
    Ok(())
}

/// Toggles a page-level bookmark on `(file_id, page_ord)`. Returns `Some(created)` when added,
/// or `None` when an existing bookmark on that page was removed.
pub fn toggle_page_bookmark(
    conn: &Connection,
    file_id: i64,
    page_ord: u32,
    label: Option<&str>,
) -> Result<Option<FileAnnotation>> {
    let hash = lookup_file_hash(conn, file_id)?;
    let page = page_ord.max(1);
    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM file_annotations
             WHERE blake3_hash = ?1 AND page_ord = ?2 AND kind = 'bookmark'
             ORDER BY id ASC LIMIT 1",
            params![hash, page as i64],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing_id {
        delete_annotation(conn, id)?;
        return Ok(None);
    }
    let created = create_annotation_for_hash(
        conn,
        &hash,
        &NewFileAnnotation {
            page_ord: page,
            kind: "bookmark".to_string(),
            color: "blue".to_string(),
            rects: Vec::new(),
            quoted_text: String::new(),
            note_markdown: label.unwrap_or("").trim().to_string(),
            image_data_url: None,
            strokes: Vec::new(),
            ink_transcript: String::new(),
            context_text: String::new(),
            text_style: None,
        },
    )?;
    Ok(Some(created))
}

/// Returns the total count of persisted annotations (highlights, bookmarks, notes, snips, ink).
pub fn count_total_annotations(conn: &Connection) -> Result<usize> {
    let cnt: i64 = conn.query_row("SELECT COUNT(*) FROM file_annotations", [], |r| r.get(0))?;
    Ok(cnt.max(0) as usize)
}

/// Computes and persists the local ONNX embedding for a single annotation if it has searchable text.
/// No-ops immediately when `count_total_annotations == 0`.
pub fn embed_single_annotation<L>(
    db: &Database,
    annotation_id: i64,
    profile: ModelProfile,
    embedder_slot: &LazyModelSlot<OnnxEmbedder>,
    loader: L,
) -> Result<bool>
where
    L: FnOnce() -> Result<OnnxEmbedder>,
{
    let text_opt: Option<String> = {
        let r = db.reader();
        if count_total_annotations(&r)? == 0 {
            return Ok(false);
        }
        r.query_row(
            "SELECT a.quoted_text, a.note_markdown, a.ink_transcript, a.context_text,
                    COALESCE((SELECT d.title FROM files f JOIN documents d ON d.id = f.document_id WHERE f.blake3_hash = a.blake3_hash LIMIT 1), '')
             FROM file_annotations a
             WHERE a.id = ?1",
            params![annotation_id],
            |row| {
                let quoted: String = row.get(0)?;
                let note: String = row.get(1)?;
                let ink: String = row.get(2)?;
                let ctx: String = row.get(3)?;
                let title: String = row.get(4)?;
                Ok(build_annotation_embed_text(&quoted, &note, &ink, &ctx, &title))
            },
        )
        .optional()?
    };

    let Some(text) = text_opt.filter(|s| !s.is_empty()) else {
        return Ok(false);
    };

    let mut vecs = embedder_slot.with_model(loader, |m| m.embed_passages(&[text.as_str()]))?;
    let Some(vec) = vecs.pop().filter(|v| !v.is_empty()) else {
        return Ok(false);
    };
    let blob = pack_f32_vec(&vec);
    let col = embed_column_for_profile(profile);
    let sql = format!("UPDATE file_annotations SET {col} = ?1 WHERE id = ?2");
    let w = db.writer();
    w.execute(&sql, params![blob, annotation_id])?;
    Ok(true)
}

/// Lazily computes missing local ONNX embeddings for annotations in `file_annotations`
/// (including pre-existing highlights, notes, snips, and new ink notes).
/// Strict fast-path: returns `Ok(0)` without loading any model when there are 0 annotations.
pub fn embed_missing_annotations<L>(
    db: &Database,
    profile: ModelProfile,
    embedder_slot: &LazyModelSlot<OnnxEmbedder>,
    loader: L,
) -> Result<usize>
where
    L: FnOnce() -> Result<OnnxEmbedder>,
{
    let col = embed_column_for_profile(profile);
    let pending: Vec<(i64, String)> = {
        let r = db.reader();
        if count_total_annotations(&r)? == 0 {
            return Ok(0);
        }
        let sql = format!(
            "SELECT a.id, a.quoted_text, a.note_markdown, a.ink_transcript, a.context_text,
                    COALESCE((SELECT d.title FROM files f JOIN documents d ON d.id = f.document_id WHERE f.blake3_hash = a.blake3_hash LIMIT 1), '')
             FROM file_annotations a
             WHERE a.{col} IS NULL
               AND (a.quoted_text != '' OR a.note_markdown != '' OR a.ink_transcript != '' OR a.context_text != '')
             ORDER BY a.updated_at DESC
             LIMIT 512"
        );
        let mut stmt = r.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            let id: i64 = row.get(0)?;
            let quoted: String = row.get(1)?;
            let note: String = row.get(2)?;
            let ink: String = row.get(3)?;
            let ctx: String = row.get(4)?;
            let title: String = row.get(5)?;
            Ok((id, build_annotation_embed_text(&quoted, &note, &ink, &ctx, &title)))
        })?;
        rows.filter_map(std::result::Result::ok)
            .filter(|(_, t)| !t.is_empty())
            .collect()
    };

    if pending.is_empty() {
        return Ok(0);
    }

    let mut embedded_count = 0usize;
    let refs: Vec<&str> = pending.iter().map(|(_, t)| t.as_str()).collect();
    let vectors = embedder_slot.with_model(loader, |m| {
        let mut all = Vec::with_capacity(refs.len());
        for chunk in refs.chunks(32) {
            let batch = m.embed_passages(chunk)?;
            all.extend(batch);
        }
        Ok(all)
    })?;

    if vectors.len() == pending.len() {
        let w = db.writer();
        let tx = w.unchecked_transaction()?;
        let sql = format!("UPDATE file_annotations SET {col} = ?1 WHERE id = ?2");
        {
            let mut upd = tx.prepare(&sql)?;
            for ((id, _), vec) in pending.iter().zip(vectors.iter()) {
                if !vec.is_empty() {
                    let blob = pack_f32_vec(vec);
                    upd.execute(params![blob, id])?;
                    embedded_count += 1;
                }
            }
        }
        tx.commit()?;
    }

    Ok(embedded_count)
}

struct AnnotationCandidateRow {
    hit: AnnotationSearchHit,
    primary_norm: String,
    secondary_norm: String,
    search_norm: String,
    embed_blob: Option<Vec<u8>>,
}

/// Scores a single annotation lexically against normalized query tokens, including
/// OCR-tolerant fuzzy word matching via `strsim::normalized_levenshtein` (`>= 0.80`)
/// so minor mouse-handwriting OCR typos still match cleanly.
fn lexical_fuzzy_score(
    tokens: &[&str],
    primary_norm: &str,
    secondary_norm: &str,
    search_norm: &str,
) -> Option<f32> {
    if tokens.is_empty() {
        return Some(1.0);
    }
    let mut words_cache: Option<Vec<&str>> = None;
    let mut total_score = 0.0_f32;

    for &tok in tokens {
        if primary_norm.contains(tok) {
            total_score += 2.0;
        } else if secondary_norm.contains(tok) {
            total_score += 1.1;
        } else if tok.chars().count() >= 5 {
            // OCR typo tolerance (e.g. "compateza" <-> "compattezza")
            let words = words_cache.get_or_insert_with(|| {
                search_norm
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.chars().count() >= 4)
                    .collect()
            });
            let best_sim = words
                .iter()
                .map(|w| normalized_levenshtein(tok, w))
                .fold(0.0_f64, f64::max);
            if best_sim >= 0.80 {
                total_score += 0.85 * (best_sim as f32);
            } else {
                return None;
            }
        } else {
            return None;
        }
    }
    Some(total_score)
}

fn load_annotation_candidates(
    conn: &Connection,
    file_id: Option<i64>,
    profile_for_blob: Option<ModelProfile>,
) -> Result<Vec<AnnotationCandidateRow>> {
    let hash_filter = match file_id {
        Some(fid) => Some(lookup_file_hash(conn, fid)?),
        None => None,
    };

    let blob_col = match profile_for_blob {
        Some(ModelProfile::Light) => "a.embed_light_blob",
        Some(ModelProfile::Quality) => "a.embed_quality_blob",
        None => "NULL",
    };

    let where_clause = if hash_filter.is_some() {
        "WHERE a.blake3_hash = ?1"
    } else {
        ""
    };
    let order_clause = if hash_filter.is_some() {
        "ORDER BY a.page_ord ASC, a.updated_at DESC"
    } else {
        "ORDER BY a.updated_at DESC, a.page_ord ASC"
    };

    let sql = format!(
        "SELECT a.id, a.blake3_hash, a.page_ord, a.kind, a.color, a.rects_json,
                a.quoted_text, a.note_markdown, a.created_at, a.updated_at, a.image_data_url,
                a.strokes_json, a.ink_transcript, a.context_text, a.style_json, a.search_norm,
                (SELECT f.document_id FROM files f WHERE f.blake3_hash = a.blake3_hash LIMIT 1),
                (SELECT f.id FROM files f WHERE f.blake3_hash = a.blake3_hash LIMIT 1),
                COALESCE((SELECT d.title FROM files f JOIN documents d ON d.id = f.document_id WHERE f.blake3_hash = a.blake3_hash LIMIT 1), ''),
                {blob_col}
         FROM file_annotations a
         {where_clause}
         {order_clause}"
    );

    let mut stmt = conn.prepare(&sql)?;
    let mut rows = if let Some(ref h) = hash_filter {
        stmt.query(params![h])?
    } else {
        stmt.query([])?
    };

    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let ann = row_to_annotation(r)?;
        let search_norm: String = r.get(15)?;
        let document_id: Option<i64> = r.get(16)?;
        let fid: Option<i64> = r.get(17)?;
        let doc_title: String = r.get(18)?;
        let embed_blob: Option<Vec<u8>> = r.get(19)?;

        let primary_norm = normalize_math_text(&format!(
            "{} {} {}",
            ann.note_markdown, ann.ink_transcript, ann.quoted_text
        ));
        let secondary_norm = normalize_math_text(&format!("{} {}", ann.context_text, doc_title));

        out.push(AnnotationCandidateRow {
            hit: AnnotationSearchHit {
                annotation: ann,
                document_id,
                file_id: fid,
                doc_title,
            },
            primary_norm,
            secondary_norm,
            search_norm,
            embed_blob,
        });
    }
    Ok(out)
}

/// Accent/diacritic-tolerant and OCR-fuzzy search over highlights, bookmarks, snips,
/// handwritten ink notes, and Markdown/LaTeX notes.
/// Strict zero-note fast-path: returns empty immediately when `count_total_annotations == 0`.
pub fn search_annotations(
    conn: &Connection,
    query: &str,
    file_id: Option<i64>,
) -> Result<Vec<AnnotationSearchHit>> {
    if count_total_annotations(conn)? == 0 {
        return Ok(Vec::new());
    }

    let candidates = load_annotation_candidates(conn, file_id, None)?;
    let norm_q = normalize_math_text(query);
    let tokens: Vec<&str> = norm_q
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .collect();

    if tokens.is_empty() {
        return Ok(candidates.into_iter().take(200).map(|c| c.hit).collect());
    }

    let mut matched: Vec<(f32, i64, AnnotationSearchHit)> = Vec::new();
    for c in candidates {
        if let Some(score) =
            lexical_fuzzy_score(&tokens, &c.primary_norm, &c.secondary_norm, &c.search_norm)
        {
            let ts = c.hit.annotation.updated_at;
            matched.push((score, ts, c.hit));
        }
    }
    matched.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    Ok(matched.into_iter().take(200).map(|(_, _, h)| h).collect())
}

/// Hybrid contextual search over all saved notes & annotations:
/// 1. Strict zero-note gate: returns empty immediately without loading any ML model when `count == 0`.
/// 2. Empty query: returns the 200 most recently updated notes without touching ML models.
/// 3. Lexical + fuzzy OCR branch (always active).
/// 4. Local ONNX semantic branch (`OnnxEmbedder` with lazy embedding backfill) fused via RRF
///    and optionally refined with `OnnxReranker` on top-15 candidates.
pub fn search_annotations_hybrid<FE, FR>(
    db: &Database,
    query: &str,
    file_id: Option<i64>,
    semantic_ctx: Option<AnnotationSemanticSearchContext<'_, FE, FR>>,
) -> Result<Vec<AnnotationSearchHit>>
where
    FE: FnOnce() -> Result<OnnxEmbedder>,
    FR: FnOnce() -> Result<OnnxReranker>,
{
    {
        let r = db.reader();
        if count_total_annotations(&r)? == 0 {
            return Ok(Vec::new());
        }
    }

    let trimmed = query.trim();
    if trimmed.is_empty() {
        let r = db.reader();
        return search_annotations(&r, "", file_id);
    }

    let Some(ctx) = semantic_ctx else {
        let r = db.reader();
        return search_annotations(&r, trimmed, file_id);
    };

    // 1. Lazily backfill any un-embedded annotations for the active profile
    let mut query_vec: Option<Vec<f32>> = None;
    let backfill_needed: bool = {
        let r = db.reader();
        let col = embed_column_for_profile(ctx.profile);
        let sql = format!(
            "SELECT 1 FROM file_annotations
             WHERE {col} IS NULL
               AND (quoted_text != '' OR note_markdown != '' OR ink_transcript != '' OR context_text != '')
             LIMIT 1"
        );
        r.query_row(&sql, [], |_| Ok(true)).optional()?.unwrap_or(false)
    };

    // Run both backfill and query embedding in a single `with_model` lock acquisition!
    type BackfillEmbedOutput = (Vec<(i64, Vec<u8>)>, Vec<f32>);
    let embed_res: Result<BackfillEmbedOutput> = {
        let pending_texts: Vec<(i64, String)> = if backfill_needed {
            let r = db.reader();
            let col = embed_column_for_profile(ctx.profile);
            let sql = format!(
                "SELECT a.id, a.quoted_text, a.note_markdown, a.ink_transcript, a.context_text,
                        COALESCE((SELECT d.title FROM files f JOIN documents d ON d.id = f.document_id WHERE f.blake3_hash = a.blake3_hash LIMIT 1), '')
                 FROM file_annotations a
                 WHERE a.{col} IS NULL
                   AND (a.quoted_text != '' OR a.note_markdown != '' OR a.ink_transcript != '' OR a.context_text != '')
                 ORDER BY a.updated_at DESC
                 LIMIT 512"
            );
            let mut stmt = r.prepare(&sql)?;
            let rows = stmt.query_map([], |row| {
                let id: i64 = row.get(0)?;
                let quoted: String = row.get(1)?;
                let note: String = row.get(2)?;
                let ink: String = row.get(3)?;
                let ctx_txt: String = row.get(4)?;
                let title: String = row.get(5)?;
                Ok((id, build_annotation_embed_text(&quoted, &note, &ink, &ctx_txt, &title)))
            })?;
            rows.filter_map(std::result::Result::ok)
                .filter(|(_, t)| !t.is_empty())
                .collect()
        } else {
            Vec::new()
        };

        ctx.embedder_slot.with_model(ctx.embedder_loader, |embedder| {
            let mut new_blobs = Vec::with_capacity(pending_texts.len());
            if !pending_texts.is_empty() {
                let refs: Vec<&str> = pending_texts.iter().map(|(_, t)| t.as_str()).collect();
                let mut all_vecs = Vec::with_capacity(refs.len());
                for chunk in refs.chunks(32) {
                    all_vecs.extend(embedder.embed_passages(chunk)?);
                }
                for ((id, _), v) in pending_texts.iter().zip(all_vecs.iter()) {
                    if !v.is_empty() {
                        new_blobs.push((*id, pack_f32_vec(v)));
                    }
                }
            }
            let qv = embedder.embed_query(trimmed)?;
            Ok((new_blobs, qv))
        })
    };

    if let Ok((new_blobs, qv)) = embed_res {
        if !new_blobs.is_empty() {
            let col = embed_column_for_profile(ctx.profile);
            let w = db.writer();
            if let Ok(tx) = w.unchecked_transaction() {
                let sql = format!("UPDATE file_annotations SET {col} = ?1 WHERE id = ?2");
                if let Ok(mut upd) = tx.prepare(&sql) {
                    for (id, blob) in &new_blobs {
                        let _ = upd.execute(params![blob, id]);
                    }
                }
                let _ = tx.commit();
            };
        }
        if !qv.is_empty() {
            query_vec = Some(qv);
        }
    }

    let candidates = {
        let r = db.reader();
        load_annotation_candidates(&r, file_id, Some(ctx.profile))?
    };
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let norm_q = normalize_math_text(trimmed);
    let tokens: Vec<&str> = norm_q
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .collect();

    // Branch 1: Lexical + Fuzzy OCR scores
    let mut lex_ranked: Vec<(usize, f32)> = Vec::new();
    let mut lex_set: HashSet<usize> = HashSet::new();
    for (idx, c) in candidates.iter().enumerate() {
        if let Some(score) =
            lexical_fuzzy_score(&tokens, &c.primary_norm, &c.secondary_norm, &c.search_norm)
        {
            lex_ranked.push((idx, score));
            lex_set.insert(idx);
        }
    }
    lex_ranked.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| candidates[b.0].hit.annotation.updated_at.cmp(&candidates[a.0].hit.annotation.updated_at))
    });

    // Branch 2: Semantic cosine similarity against cached ONNX embeddings
    let mut sem_ranked: Vec<(usize, f32)> = Vec::new();
    if let Some(ref qv) = query_vec {
        let (abs_floor, rel_band) = match ctx.profile {
            ModelProfile::Light => (0.78_f32, 0.06_f32),
            ModelProfile::Quality => (0.42_f32, 0.12_f32),
        };
        let mut raw_sem: Vec<(usize, f32)> = Vec::new();
        for (idx, c) in candidates.iter().enumerate() {
            if let Some(ref blob) = c.embed_blob {
                let dv = unpack_f32_vec(blob);
                let cos = dot_product(qv, &dv);
                if cos >= abs_floor {
                    raw_sem.push((idx, cos));
                }
            }
        }
        raw_sem.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Some(&(_, best_cos)) = raw_sem.first() {
            let cutoff = abs_floor.max(best_cos - rel_band);
            sem_ranked = raw_sem
                .into_iter()
                .filter(|(_, cos)| *cos >= cutoff)
                .take(40)
                .collect();
        }
    }

    // Fuse via Reciprocal Rank Fusion (with slight lexical priority boost)
    let mut rrf_scores: HashMap<usize, f32> = HashMap::new();
    for (rank, (idx, _)) in lex_ranked.iter().enumerate() {
        *rrf_scores.entry(*idx).or_insert(0.0) += 1.15 / (NOTE_RRF_K + rank as f32 + 1.0);
    }
    for (rank, (idx, _)) in sem_ranked.iter().enumerate() {
        *rrf_scores.entry(*idx).or_insert(0.0) += 1.0 / (NOTE_RRF_K + rank as f32 + 1.0);
    }

    let mut fused: Vec<(usize, f32)> = rrf_scores.into_iter().collect();
    fused.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| candidates[b.0].hit.annotation.updated_at.cmp(&candidates[a.0].hit.annotation.updated_at))
    });

    // Optional cross-encoder reranking on top-15 when pure-semantic candidates exist
    let has_pure_semantic = fused.iter().take(15).any(|(idx, _)| !lex_set.contains(idx));
    if has_pure_semantic {
        if let (Some(reranker_slot), Some(reranker_loader)) = (ctx.reranker_slot, ctx.reranker_loader) {
            let top_m = fused.len().min(15);
            let texts: Vec<String> = fused[..top_m]
                .iter()
                .map(|(idx, _)| {
                    let h = &candidates[*idx].hit;
                    build_annotation_embed_text(
                        &h.annotation.quoted_text,
                        &h.annotation.note_markdown,
                        &h.annotation.ink_transcript,
                        &h.annotation.context_text,
                        &h.doc_title,
                    )
                })
                .collect();
            let refs: Vec<&str> = texts.iter().map(|s| s.as_str()).collect();
            if let Ok(probs) = reranker_slot.with_model(reranker_loader, |rr| rr.score_pairs(trimmed, &refs)) {
                if probs.len() == top_m {
                    let mut reranked_head: Vec<(usize, f32)> = Vec::with_capacity(top_m);
                    for ((idx, base_rrf), prob) in fused[..top_m].iter().copied().zip(probs) {
                        let is_lex = lex_set.contains(&idx);
                        // Filter noisy pure-semantic false positives that the cross-encoder rejects
                        if !is_lex && prob < 0.25 {
                            continue;
                        }
                        let blended = prob + base_rrf * 8.0 + if is_lex { 0.25 } else { 0.0 };
                        reranked_head.push((idx, blended));
                    }
                    reranked_head.sort_by(|a, b| b.1.total_cmp(&a.1));
                    let tail = fused.split_off(top_m);
                    fused = reranked_head;
                    fused.extend(tail);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(fused.len().min(200));
    let mut by_idx: HashMap<usize, AnnotationSearchHit> = candidates
        .into_iter()
        .enumerate()
        .map(|(i, c)| (i, c.hit))
        .collect();
    for (idx, _) in fused.into_iter().take(200) {
        if let Some(hit) = by_idx.remove(&idx) {
            out.push(hit);
        }
    }
    Ok(out)
}

/// Exports annotations (for a single file or the entire library) as clean Markdown preserving LaTeX.
pub fn export_annotations_markdown(conn: &Connection, file_id: Option<i64>) -> Result<String> {
    if let Some(fid) = file_id {
        let (hash, title): (String, String) = conn
            .query_row(
                "SELECT f.blake3_hash, d.title
                 FROM files f
                 JOIN documents d ON d.id = f.document_id
                 WHERE f.id = ?1",
                params![fid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("file {fid}")))?;
        let anns = list_annotations_for_hash(conn, &hash)?;
        return Ok(format_doc_annotations_markdown(&title, &anns));
    }

    let mut stmt = conn.prepare(
        "SELECT a.id, a.blake3_hash, a.page_ord, a.kind, a.color, a.rects_json,
                a.quoted_text, a.note_markdown, a.created_at, a.updated_at, a.image_data_url,
                a.strokes_json, a.ink_transcript, a.context_text, a.style_json,
                COALESCE((SELECT d.title FROM files f JOIN documents d ON d.id = f.document_id WHERE f.blake3_hash = a.blake3_hash LIMIT 1), a.blake3_hash)
         FROM file_annotations a
         ORDER BY a.blake3_hash ASC, a.page_ord ASC, a.created_at ASC",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(15)?, row_to_annotation(r)?)))?;
    let mut grouped: BTreeMap<String, Vec<FileAnnotation>> = BTreeMap::new();
    for r in rows {
        let (title, ann) = r?;
        grouped.entry(title).or_default().push(ann);
    }

    let mut sections = Vec::with_capacity(grouped.len());
    for (title, anns) in grouped {
        sections.push(format_doc_annotations_markdown(&title, &anns));
    }
    Ok(sections.join("\n\n---\n\n"))
}

fn format_doc_annotations_markdown(title: &str, anns: &[FileAnnotation]) -> String {
    let mut out = String::new();
    out.push_str("# ");
    out.push_str(title.trim());
    out.push('\n');
    if anns.is_empty() {
        out.push_str("\n_Nessuna annotazione._\n");
        return out;
    }
    for a in anns {
        out.push('\n');
        let kind_label = match a.kind.as_str() {
            "bookmark" => "Segnalibro",
            "note" => "Nota",
            "snip" => "Ritaglio pagina",
            "ink" => "Nota a mano",
            _ => "Evidenziazione",
        };
        out.push_str(&format!("### {kind_label} — p. {}\n", a.page_ord));
        if let Some(ref img) = a.image_data_url {
            let alt = if a.kind == "ink" {
                format!("Nota a mano p. {}", a.page_ord)
            } else {
                format!("Ritaglio p. {}", a.page_ord)
            };
            out.push_str(&format!("![{alt}]({img})\n"));
            if !a.quoted_text.trim().is_empty()
                || !a.ink_transcript.trim().is_empty()
                || !a.context_text.trim().is_empty()
                || !a.note_markdown.trim().is_empty()
            {
                out.push('\n');
            }
        }
        if !a.ink_transcript.trim().is_empty() {
            out.push_str(&format!("_Trascrizione:_ {}\n", a.ink_transcript.trim()));
            if !a.quoted_text.trim().is_empty()
                || !a.context_text.trim().is_empty()
                || !a.note_markdown.trim().is_empty()
            {
                out.push('\n');
            }
        }
        if !a.quoted_text.trim().is_empty() {
            for line in a.quoted_text.trim().lines() {
                out.push_str("> ");
                out.push_str(line);
                out.push('\n');
            }
            if !a.note_markdown.trim().is_empty() || !a.context_text.trim().is_empty() {
                out.push('\n');
            }
        } else if !a.context_text.trim().is_empty() {
            out.push_str(&format!("> _Contesto:_ {}\n", a.context_text.trim()));
            if !a.note_markdown.trim().is_empty() {
                out.push('\n');
            }
        }
        if !a.note_markdown.trim().is_empty() {
            out.push_str(a.note_markdown.trim());
            out.push('\n');
        }
    }
    out
}

pub fn get_reading_state_for_hash(
    conn: &Connection,
    blake3_hash: &str,
) -> Result<Option<FileReadingState>> {
    conn.query_row(
        "SELECT blake3_hash, last_page_ord, last_opened_at, zoom_mode, custom_zoom, rotation_deg, updated_at
         FROM file_reading_state
         WHERE blake3_hash = ?1",
        params![blake3_hash],
        |r| {
            Ok(FileReadingState {
                blake3_hash: r.get(0)?,
                last_page_ord: r.get::<_, i64>(1)?.max(1) as u32,
                last_opened_at: r.get(2)?,
                zoom_mode: r.get(3)?,
                custom_zoom: r.get::<_, f64>(4)? as f32,
                rotation_deg: normalize_rotation(r.get::<_, i64>(5)? as i32),
                updated_at: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn get_reading_state_for_file(
    conn: &Connection,
    file_id: i64,
) -> Result<Option<FileReadingState>> {
    let hash = lookup_file_hash(conn, file_id)?;
    get_reading_state_for_hash(conn, &hash)
}

pub fn upsert_reading_state_for_file(
    conn: &Connection,
    file_id: i64,
    patch: &ReadingStatePatch,
) -> Result<FileReadingState> {
    let hash = lookup_file_hash(conn, file_id)?;
    let existing = get_reading_state_for_hash(conn, &hash)?;
    let now = chrono::Utc::now().timestamp();

    let last_page_ord = patch
        .last_page_ord
        .map(|p| p.max(1))
        .or_else(|| existing.as_ref().map(|e| e.last_page_ord))
        .unwrap_or(1);
    let last_opened_at = if patch.touch_opened {
        Some(now)
    } else {
        existing
            .as_ref()
            .and_then(|e| e.last_opened_at)
            .or(Some(now))
    };
    let zoom_mode = patch
        .zoom_mode
        .as_deref()
        .map(normalize_zoom_mode)
        .or_else(|| existing.as_ref().map(|e| e.zoom_mode.as_str()))
        .unwrap_or("fit-width")
        .to_string();
    let custom_zoom = patch
        .custom_zoom
        .map(|z| z.clamp(0.35, 4.0))
        .or_else(|| existing.as_ref().map(|e| e.custom_zoom))
        .unwrap_or(1.0);
    let rotation_deg = patch
        .rotation_deg
        .map(normalize_rotation)
        .or_else(|| existing.as_ref().map(|e| e.rotation_deg))
        .unwrap_or(0);

    conn.execute(
        "INSERT INTO file_reading_state (
            blake3_hash, last_page_ord, last_opened_at, zoom_mode, custom_zoom, rotation_deg, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(blake3_hash) DO UPDATE SET
            last_page_ord = excluded.last_page_ord,
            last_opened_at = COALESCE(excluded.last_opened_at, file_reading_state.last_opened_at),
            zoom_mode = excluded.zoom_mode,
            custom_zoom = excluded.custom_zoom,
            rotation_deg = excluded.rotation_deg,
            updated_at = excluded.updated_at",
        params![
            hash,
            last_page_ord as i64,
            last_opened_at,
            zoom_mode,
            custom_zoom as f64,
            rotation_deg as i64,
            now
        ],
    )?;

    Ok(FileReadingState {
        blake3_hash: hash,
        last_page_ord,
        last_opened_at,
        zoom_mode,
        custom_zoom,
        rotation_deg,
        updated_at: now,
    })
}

pub fn set_document_reading_status(conn: &Connection, document_id: i64, status: &str) -> Result<()> {
    let norm = normalize_reading_status(status);
    let now = chrono::Utc::now().timestamp();
    let updated = conn.execute(
        "UPDATE documents SET reading_status = ?1, updated_at = ?2 WHERE id = ?3",
        params![norm, now, document_id],
    )?;
    if updated == 0 {
        return Err(CoreError::NotFound(format!("document {document_id}")));
    }
    Ok(())
}

pub fn set_document_starred(conn: &Connection, document_id: i64, starred: bool) -> Result<()> {
    let now = chrono::Utc::now().timestamp();
    let updated = conn.execute(
        "UPDATE documents SET is_starred = ?1, updated_at = ?2 WHERE id = ?3",
        params![starred as i64, now, document_id],
    )?;
    if updated == 0 {
        return Err(CoreError::NotFound(format!("document {document_id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::repos::docs::{
        create_heuristic_document, insert_file_record, update_file_location, NewFileRecord,
    };
    use crate::db::repos::roots::{insert_source_root, NewSourceRoot};
    use crate::db::Database;
    use crate::extract::types::pack_bboxes;

    fn setup_db_with_file() -> (Database, i64, i64) {
        let db = Database::in_memory().unwrap();
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Math".into(),
                root_path: "/tmp/math".into(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let doc_id = create_heuristic_document(&w, "Poincaré Duality").unwrap();
        let file_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: "poincare.pdf",
                format: "pdf",
                size_bytes: 2048,
                mtime_ns: 1,
                blake3_hash: "hash_poincare_001",
                index_state: "ready",
            },
        )
        .unwrap();
        drop(w);
        (db, doc_id, file_id)
    }

    #[test]
    fn zero_notes_guard_skips_ml_and_rejects_empty_ink() {
        let (db, _doc_id, file_id) = setup_db_with_file();
        let slot: LazyModelSlot<OnnxEmbedder> = LazyModelSlot::new();
        let mut loader_called = false;

        let hits = search_annotations_hybrid(
            &db,
            "compactness",
            None,
            Some(AnnotationSemanticSearchContext {
                profile: ModelProfile::Light,
                embedder_slot: &slot,
                embedder_loader: || {
                    loader_called = true;
                    Err(CoreError::Config("must not load embedder with 0 notes".into()))
                },
                reranker_slot: None,
                reranker_loader: None::<fn() -> Result<OnnxReranker>>,
            }),
        )
        .unwrap();
        assert!(hits.is_empty());
        assert!(!loader_called, "embedder must never load when count_total_annotations == 0");

        let w = db.writer();
        let err = create_annotation_for_file(
            &w,
            file_id,
            &NewFileAnnotation {
                page_ord: 1,
                kind: "ink".into(),
                color: "ink".into(),
                ..Default::default()
            },
        );
        assert!(err.is_err(), "empty ink annotations must be rejected");
        assert_eq!(count_total_annotations(&w).unwrap(), 0);
    }

    #[test]
    fn ink_note_anchors_to_margin_theorem_and_matches_fuzzy_ocr_and_exports() {
        let (db, doc_id, file_id) = setup_db_with_file();
        let w = db.writer();

        let thm_boxes = pack_bboxes(&[NormalizedRect {
            x: 0.12,
            y: 0.30,
            w: 0.68,
            h: 0.08,
        }]);
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, is_alt_formula, token_count, text_content, bboxes_blob, statement_kind, statement_label)
             VALUES (?1, ?2, 5, 0, 0, 24, ?3, ?4, 'theorem', 'Theorem 3.2')",
            params![
                doc_id,
                file_id,
                "Let X be a compact Kahler manifold. Then harmonic forms represent cohomology classes.",
                thm_boxes
            ],
        )
        .unwrap();

        // Write a margin ink note on the right margin next to Theorem 3.2 (y = 0.31..0.36)
        let stroke = InkStroke {
            id: "st1".into(),
            tool: "pen".into(),
            color: "ink".into(),
            width_norm: 0.003,
            points: vec![[0.84, 0.31, 0.6], [0.92, 0.35, 0.7]],
        };
        let created = create_annotation_for_file(
            &w,
            file_id,
            &NewFileAnnotation {
                page_ord: 5,
                kind: "ink".into(),
                color: "ink".into(),
                strokes: vec![stroke],
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(created.kind, "ink");
        assert_eq!(created.color, "ink");
        assert_eq!(created.rects.len(), 1);
        assert!(
            created.context_text.contains("[Theorem 3.2]"),
            "expected margin note to anchor to Theorem 3.2, got: {:?}",
            created.context_text
        );
        assert!(created.context_text.contains("Kahler"));

        // Simulate noisy handwriting OCR transcript ("compatezza" missing one 't')
        let updated = set_annotation_ink_transcript(&w, created.id, "controllare compatezza")
            .unwrap()
            .unwrap();
        assert_eq!(updated.ink_transcript, "controllare compatezza");

        // 1. Search by adjacent PDF theorem/context works even without typed note
        let ctx_hits = search_annotations(&w, "Theorem 3.2 Kahler", None).unwrap();
        assert_eq!(ctx_hits.len(), 1);
        assert_eq!(ctx_hits[0].annotation.id, created.id);

        // 2. Fuzzy OCR tolerance matches "compattezza" against "compatezza"
        let fuzzy_hits = search_annotations(&w, "compattezza", None).unwrap();
        assert_eq!(fuzzy_hits.len(), 1);
        assert_eq!(fuzzy_hits[0].annotation.id, created.id);

        // 3. Markdown export includes ink label, transcript, and context
        let md = export_annotations_markdown(&w, Some(file_id)).unwrap();
        assert!(md.contains("### Nota a mano — p. 5"));
        assert!(md.contains("_Trascrizione:_ controllare compatezza"));
        assert!(md.contains("[Theorem 3.2]"));

        // 4. Visual on-page typed keyboard note (no selected quoted_text, anchored by resizable box rect + text_style)
        let pinned = create_annotation_for_file(
            &w,
            file_id,
            &NewFileAnnotation {
                page_ord: 5,
                kind: "note".into(),
                color: "blue".into(),
                rects: vec![NormalizedRect {
                    x: 0.68,
                    y: 0.30,
                    w: 0.28,
                    h: 0.10,
                }],
                note_markdown: "Recall Hodge decomposition here.".into(),
                text_style: Some(TextNoteStyle {
                    font_family: Some("serif".into()),
                    font_size_pt: Some(14.0),
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(pinned.context_text.contains("[Theorem 3.2]"));
        assert_eq!(
            pinned.text_style,
            Some(TextNoteStyle {
                font_family: Some("serif".into()),
                font_size_pt: Some(14.0),
            })
        );
        let resized = update_annotation(
            &w,
            pinned.id,
            &UpdateFileAnnotation {
                rects: Some(vec![NormalizedRect {
                    x: 0.60,
                    y: 0.30,
                    w: 0.35,
                    h: 0.14,
                }]),
                text_style: Some(TextNoteStyle {
                    font_family: Some("mono".into()),
                    font_size_pt: Some(16.0),
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(resized.rects[0].w, 0.35);
        assert_eq!(
            resized.text_style,
            Some(TextNoteStyle {
                font_family: Some("mono".into()),
                font_size_pt: Some(16.0),
            })
        );
        let pinned_hits = search_annotations(&w, "Hodge", None).unwrap();
        assert_eq!(pinned_hits.len(), 1);
        assert_eq!(pinned_hits[0].annotation.id, pinned.id);

        // 5. Freehand highlighter ink note with exact DOM-extracted quoted_text preserves it cleanly
        let hi_ink = create_annotation_for_file(
            &w,
            file_id,
            &NewFileAnnotation {
                page_ord: 5,
                kind: "ink".into(),
                color: "yellow".into(),
                rects: vec![NormalizedRect {
                    x: 0.14,
                    y: 0.31,
                    w: 0.35,
                    h: 0.03,
                }],
                quoted_text: "compact Kahler manifold".into(),
                note_markdown: String::new(),
                image_data_url: None,
                strokes: vec![InkStroke {
                    id: "hi1".into(),
                    tool: "highlighter".into(),
                    color: "yellow".into(),
                    width_norm: 0.022,
                    points: vec![[0.14, 0.325, 0.5], [0.49, 0.325, 0.5]],
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hi_ink.quoted_text, "compact Kahler manifold");
        assert!(hi_ink.context_text.is_empty());
    }

    #[test]
    fn annotations_survive_file_rename_search_with_diacritics_and_export_markdown() {
        let (db, _doc_id, file_id) = setup_db_with_file();
        let w = db.writer();

        let h = create_annotation_for_file(
            &w,
            file_id,
            &NewFileAnnotation {
                page_ord: 12,
                kind: "highlight".into(),
                color: "yellow".into(),
                rects: vec![NormalizedRect {
                    x: 0.1,
                    y: 0.25,
                    w: 0.7,
                    h: 0.04,
                }],
                quoted_text: "By Poincaré duality and Erdős theorem".into(),
                note_markdown: "Verify $H^k(M) \\cong H_{n-k}(M)$.".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(h.page_ord, 12);
        assert_eq!(h.rects.len(), 1);

        let bm = toggle_page_bookmark(&w, file_id, 42, Some("Main theorem")).unwrap();
        assert!(bm.is_some());

        // Move/rename file: blake3_hash stays identical -> annotations remain attached!
        update_file_location(&w, file_id, "r1", "topology/poincare_renamed.pdf", 2048, 2).unwrap();
        let listed = list_annotations_for_file(&w, file_id).unwrap();
        assert_eq!(listed.len(), 2);

        // Diacritic-tolerant search
        let hits = search_annotations(&w, "Poincare Erdos", Some(file_id)).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].annotation.id, h.id);

        // Markdown export
        let md = export_annotations_markdown(&w, Some(file_id)).unwrap();
        assert!(md.contains("# Poincaré Duality"));
        assert!(md.contains("> By Poincaré duality and Erdős theorem"));
        assert!(md.contains("$H^k(M) \\cong H_{n-k}(M)$"));
        assert!(md.contains("Segnalibro — p. 42"));

        // Toggle bookmark again removes it
        let removed = toggle_page_bookmark(&w, file_id, 42, None).unwrap();
        assert!(removed.is_none());
        assert_eq!(list_annotations_for_file(&w, file_id).unwrap().len(), 1);
    }

    #[test]
    fn reading_state_and_status_persist_cleanly() {
        let (db, doc_id, file_id) = setup_db_with_file();
        let w = db.writer();

        let st = upsert_reading_state_for_file(
            &w,
            file_id,
            &ReadingStatePatch {
                last_page_ord: Some(77),
                zoom_mode: Some("custom".into()),
                custom_zoom: Some(1.35),
                rotation_deg: Some(90),
                touch_opened: true,
            },
        )
        .unwrap();
        assert_eq!(st.last_page_ord, 77);
        assert_eq!(st.zoom_mode, "custom");
        assert_eq!(st.rotation_deg, 90);
        assert!(st.last_opened_at.is_some());

        set_document_reading_status(&w, doc_id, "reading").unwrap();
        set_document_starred(&w, doc_id, true).unwrap();

        let (rs, star): (String, i64) = w
            .query_row(
                "SELECT reading_status, is_starred FROM documents WHERE id = ?1",
                params![doc_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(rs, "reading");
        assert_eq!(star, 1);
    }

    #[test]
    fn scanned_highlighter_quoted_text_updates_search_index_and_empty_ocr_filter() {
        let (db, _doc_id, file_id) = setup_db_with_file();
        let w = db.writer();

        let ann = create_annotation_for_file(
            &w,
            file_id,
            &NewFileAnnotation {
                page_ord: 10,
                kind: "ink".into(),
                color: "yellow".into(),
                rects: vec![NormalizedRect {
                    x: 0.48,
                    y: 0.26,
                    w: 0.43,
                    h: 0.07,
                }],
                strokes: vec![InkStroke {
                    id: "hi1".into(),
                    tool: "highlighter".into(),
                    color: "yellow".into(),
                    width_norm: 0.023,
                    points: vec![[0.50, 0.28, 0.55], [0.89, 0.28, 0.55]],
                }],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ann.quoted_text.is_empty());

        // Before region OCR, `only_empty = true` lists this highlighter annotation
        let pending_before = list_all_ink_annotations(&w, true).unwrap();
        assert_eq!(pending_before.len(), 1);
        assert_eq!(pending_before[0].id, ann.id);

        // Region OCR populates `quoted_text` and makes the note searchable
        let updated = set_annotation_quoted_text(
            &w,
            ann.id,
            "A modified Chebyshev pseudospectral method achieves O(N^-1) time step",
        )
        .unwrap()
        .unwrap();
        assert!(updated.quoted_text.contains("Chebyshev pseudospectral"));

        // After region OCR, `only_empty = true` no longer redundantly re-queues it
        let pending_after = list_all_ink_annotations(&w, true).unwrap();
        assert!(pending_after.is_empty());

        let hits = search_annotations(&w, "Chebyshev pseudospectral", None).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].annotation.id, ann.id);
    }
}
