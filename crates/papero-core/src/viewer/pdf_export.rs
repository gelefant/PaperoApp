use crate::db::repos::annotations::{FileAnnotation, InkStroke};
use crate::error::{CoreError, Result};
use crate::extract::pdf::{open_pdf_document, with_pdfium};
use crate::extract::types::NormalizedRect;
use crate::metadata::io::assert_path_outside_source_roots;
use pdfium_render::prelude::*;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct AnnotatedPdfExportReport {
    pub output_path: String,
    pub pages_annotated: usize,
    pub annotations_rendered: usize,
}

fn highlight_fill_color(name: &str) -> PdfColor {
    match name.trim().to_ascii_lowercase().as_str() {
        "green" => PdfColor::new(74, 222, 128, 102),
        "blue" => PdfColor::new(96, 165, 250, 102),
        "pink" => PdfColor::new(244, 114, 182, 102),
        "red" => PdfColor::new(248, 113, 113, 102),
        "ink" => PdfColor::new(148, 163, 184, 92),
        _ => PdfColor::new(250, 204, 21, 108), // yellow default
    }
}

fn pen_stroke_color(name: &str) -> PdfColor {
    match name.trim().to_ascii_lowercase().as_str() {
        "red" => PdfColor::new(220, 38, 38, 245),
        "blue" => PdfColor::new(37, 99, 235, 245),
        "green" => PdfColor::new(22, 163, 74, 245),
        "pink" => PdfColor::new(219, 39, 119, 245),
        "yellow" => PdfColor::new(202, 138, 4, 245),
        _ => PdfColor::new(30, 41, 59, 245), // ink dark slate
    }
}

fn note_badge_color(name: &str) -> PdfColor {
    match name.trim().to_ascii_lowercase().as_str() {
        "green" => PdfColor::new(34, 197, 94, 255),
        "blue" => PdfColor::new(59, 130, 246, 255),
        "pink" => PdfColor::new(236, 72, 153, 255),
        "red" => PdfColor::new(239, 68, 68, 255),
        "ink" => PdfColor::new(71, 85, 105, 255),
        _ => PdfColor::new(234, 179, 8, 255),
    }
}

fn snip_border_color(name: &str) -> PdfColor {
    match name.trim().to_ascii_lowercase().as_str() {
        "green" => PdfColor::new(22, 163, 74, 220),
        "blue" => PdfColor::new(37, 99, 235, 220),
        "pink" => PdfColor::new(219, 39, 119, 220),
        "red" => PdfColor::new(220, 38, 38, 220),
        "ink" => PdfColor::new(71, 85, 105, 220),
        _ => PdfColor::new(202, 138, 4, 220),
    }
}

fn wrap_text_for_box(text: &str, max_chars_per_line: usize, max_lines: usize) -> Vec<String> {
    let cap = max_chars_per_line.max(8);
    let mut lines: Vec<String> = Vec::new();
    for para in text.lines() {
        let trimmed = para.trim_end();
        if trimmed.is_empty() {
            if !lines.is_empty() && lines.len() < max_lines {
                lines.push(String::new());
            }
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let w_chars = word.chars().count();
            let cur_chars = current.chars().count();
            if cur_chars == 0 {
                if w_chars <= cap {
                    current.push_str(word);
                } else {
                    let mut chunk = String::new();
                    for ch in word.chars() {
                        chunk.push(ch);
                        if chunk.chars().count() >= cap {
                            lines.push(std::mem::take(&mut chunk));
                            if lines.len() >= max_lines {
                                return lines;
                            }
                        }
                    }
                    current = chunk;
                }
            } else if cur_chars + 1 + w_chars <= cap {
                current.push(' ');
                current.push_str(word);
            } else {
                lines.push(std::mem::take(&mut current));
                if lines.len() >= max_lines {
                    return lines;
                }
                current.push_str(word);
            }
        }
        if !current.is_empty() {
            lines.push(current);
            if lines.len() >= max_lines {
                return lines;
            }
        }
    }
    lines
}

struct PageCoordMapper {
    virtual_w: i32,
    virtual_h: i32,
    render_cfg: PdfRenderConfig,
    min_dim_pts: f32,
}

impl PageCoordMapper {
    fn new(page: &PdfPage<'_>) -> Self {
        let w_pts = page.width().value.max(1.0);
        let h_pts = page.height().value.max(1.0);
        let virtual_w: i32 = 100_000;
        let virtual_h: i32 = ((h_pts / w_pts) * virtual_w as f32)
            .round()
            .clamp(1_000.0, 400_000.0) as i32;
        let render_cfg = PdfRenderConfig::new().set_fixed_size(virtual_w, virtual_h);
        Self {
            virtual_w,
            virtual_h,
            render_cfg,
            min_dim_pts: w_pts.min(h_pts),
        }
    }

    fn point(&self, page: &PdfPage<'_>, nx: f32, ny: f32) -> (PdfPoints, PdfPoints) {
        let cx = nx.clamp(0.0, 1.0);
        let cy = ny.clamp(0.0, 1.0);
        let px = (cx * self.virtual_w as f32).round() as Pixels;
        let py = (cy * self.virtual_h as f32).round() as Pixels;
        page.pixels_to_points(px, py, &self.render_cfg)
            .unwrap_or_else(|_| {
                let w = page.width().value;
                let h = page.height().value;
                (PdfPoints::new(cx * w), PdfPoints::new((1.0 - cy) * h))
            })
    }

    fn rect(&self, page: &PdfPage<'_>, r: &NormalizedRect) -> PdfRect {
        let (x1, y1) = self.point(page, r.x, r.y);
        let (x2, y2) = self.point(page, r.x + r.w, r.y + r.h);
        PdfRect::new(
            PdfPoints::new(y1.value.min(y2.value)),
            PdfPoints::new(x1.value.min(x2.value)),
            PdfPoints::new(y1.value.max(y2.value)),
            PdfPoints::new(x1.value.max(x2.value)),
        )
    }

    fn sticky_rect_at(&self, page: &PdfPage<'_>, nx: f32, ny: f32) -> PdfRect {
        let (cx, cy) = self.point(page, nx, ny);
        let half = 9.0_f32;
        PdfRect::new(
            PdfPoints::new(cy.value - half),
            PdfPoints::new(cx.value - half),
            PdfPoints::new(cy.value + half),
            PdfPoints::new(cx.value + half),
        )
    }
}

fn add_sticky_note(
    page: &mut PdfPage<'_>,
    rect: PdfRect,
    color_name: &str,
    text: &str,
) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Ok(mut note) = page.annotations_mut().create_text_annotation(trimmed) {
        let _ = note.set_bounds(rect);
        let _ = note.set_stroke_color(note_badge_color(color_name));
        let _ = note.set_creator("Papero");
        let _ = note.set_is_printed(true);
        return true;
    }
    false
}

fn compose_note_comment(ann: &FileAnnotation) -> String {
    let mut parts: Vec<String> = Vec::new();
    let note = ann.note_markdown.trim();
    let transcript = ann.ink_transcript.trim();
    let quote = ann.quoted_text.trim();
    if !quote.is_empty() && ann.kind == "note" {
        parts.push(format!("“{quote}”"));
    }
    if !note.is_empty() {
        parts.push(note.to_string());
    }
    if !transcript.is_empty() && !note.contains(transcript) {
        parts.push(format!("[OCR] {transcript}"));
    }
    parts.join("\n\n")
}

fn strokes_anchor_point(strokes: &[InkStroke]) -> Option<(f32, f32)> {
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut found = false;
    for s in strokes {
        for &[x, y, _] in &s.points {
            if x.is_finite() && y.is_finite() {
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                found = true;
            }
        }
    }
    found.then_some((max_x.clamp(0.02, 0.96), min_y.clamp(0.02, 0.96)))
}

#[derive(Clone, Copy)]
struct BuiltinNoteFonts {
    sans: PdfFontToken,
    serif: PdfFontToken,
    mono: PdfFontToken,
    hand: PdfFontToken,
}

fn render_annotation_on_page<'a>(
    doc: &PdfDocument<'a>,
    page: &mut PdfPage<'a>,
    mapper: &PageCoordMapper,
    ann: &FileAnnotation,
    note_fonts: Option<&BuiltinNoteFonts>,
    margin_note_slot: &mut usize,
) -> bool {
    let mut rendered = false;
    match ann.kind.as_str() {
        "highlight" => {
            let fill = highlight_fill_color(&ann.color);
            for r in &ann.rects {
                if r.w <= 0.0 || r.h <= 0.0 {
                    continue;
                }
                let pdf_rect = mapper.rect(page, r);
                if let Ok(mut path) =
                    PdfPagePathObject::new_rect(doc, pdf_rect, None, None, Some(fill))
                {
                    let _ = path.set_blend_mode(PdfPageObjectBlendMode::Multiply);
                    if page.objects_mut().add_path_object(path).is_ok() {
                        rendered = true;
                    }
                }
            }
            let comment = compose_note_comment(ann);
            if !comment.is_empty() {
                let (nx, ny) = ann
                    .rects
                    .first()
                    .map(|r| ((r.x + r.w).clamp(0.03, 0.97), r.y.clamp(0.03, 0.97)))
                    .unwrap_or_else(|| {
                        let slot = *margin_note_slot;
                        *margin_note_slot += 1;
                        (0.95, (0.05 + slot as f32 * 0.045).min(0.94))
                    });
                let rect = mapper.sticky_rect_at(page, nx, ny);
                rendered |= add_sticky_note(page, rect, &ann.color, &comment);
            }
        }
        "ink" => {
            for stroke in &ann.strokes {
                if stroke.points.is_empty() {
                    continue;
                }
                let is_hl = stroke.tool.eq_ignore_ascii_case("highlighter");
                let color_name = if stroke.color.trim().is_empty() {
                    ann.color.as_str()
                } else {
                    stroke.color.as_str()
                };
                let stroke_color = if is_hl {
                    highlight_fill_color(color_name)
                } else {
                    pen_stroke_color(color_name)
                };
                let width_pts = (stroke.width_norm * mapper.min_dim_pts).clamp(0.6, 48.0);
                if stroke.points.len() == 1 {
                    let [x0, y0, _] = stroke.points[0];
                    let (px, py) = mapper.point(page, x0, y0);
                    if let Ok(mut dot) = PdfPagePathObject::new_circle_at(
                        doc,
                        px,
                        py,
                        PdfPoints::new((width_pts * 0.5).max(0.5)),
                        None,
                        None,
                        Some(stroke_color),
                    ) {
                        if is_hl {
                            let _ = dot.set_blend_mode(PdfPageObjectBlendMode::Multiply);
                        }
                        if page.objects_mut().add_path_object(dot).is_ok() {
                            rendered = true;
                        }
                    }
                    continue;
                }
                let [x0, y0, _] = stroke.points[0];
                let (p0x, p0y) = mapper.point(page, x0, y0);
                if let Ok(mut path) = PdfPagePathObject::new(
                    doc,
                    p0x,
                    p0y,
                    Some(stroke_color),
                    Some(PdfPoints::new(width_pts)),
                    None,
                ) {
                    let _ = path.set_line_cap(PdfPageObjectLineCap::Round);
                    let _ = path.set_line_join(PdfPageObjectLineJoin::Round);
                    if is_hl {
                        let _ = path.set_blend_mode(PdfPageObjectBlendMode::Multiply);
                    }
                    for &[xi, yi, _] in &stroke.points[1..] {
                        if xi.is_finite() && yi.is_finite() {
                            let (px, py) = mapper.point(page, xi, yi);
                            let _ = path.line_to(px, py);
                        }
                    }
                    if page.objects_mut().add_path_object(path).is_ok() {
                        rendered = true;
                    }
                }
            }
            let comment = compose_note_comment(ann);
            if !comment.is_empty() {
                let (nx, ny) = strokes_anchor_point(&ann.strokes)
                    .or_else(|| {
                        ann.rects
                            .first()
                            .map(|r| ((r.x + r.w).clamp(0.03, 0.97), r.y.clamp(0.03, 0.97)))
                    })
                    .unwrap_or_else(|| {
                        let slot = *margin_note_slot;
                        *margin_note_slot += 1;
                        (0.95, (0.05 + slot as f32 * 0.045).min(0.94))
                    });
                let rect = mapper.sticky_rect_at(page, nx, ny);
                rendered |= add_sticky_note(page, rect, &ann.color, &comment);
            }
        }
        "note" => {
            if !ann.quoted_text.trim().is_empty() && !ann.rects.is_empty() {
                let fill = highlight_fill_color(&ann.color);
                for r in &ann.rects {
                    if r.w <= 0.0 || r.h <= 0.0 {
                        continue;
                    }
                    let pdf_rect = mapper.rect(page, r);
                    if let Ok(mut path) =
                        PdfPagePathObject::new_rect(doc, pdf_rect, None, None, Some(fill))
                    {
                        let _ = path.set_blend_mode(PdfPageObjectBlendMode::Multiply);
                        let _ = page.objects_mut().add_path_object(path);
                    }
                }
            } else if let Some(r) = ann.rects.first() {
                if r.w >= 0.04 && r.h >= 0.025 && !ann.note_markdown.trim().is_empty() {
                    let pdf_rect = mapper.rect(page, r);
                    let border = snip_border_color(&ann.color);
                    let fill = PdfColor::new(255, 255, 255, 218);
                    if let Ok(box_obj) = PdfPagePathObject::new_rect(
                        doc,
                        pdf_rect,
                        Some(border),
                        Some(PdfPoints::new(0.85)),
                        Some(fill),
                    ) {
                        if page.objects_mut().add_path_object(box_obj).is_ok() {
                            rendered = true;
                        }
                    }

                    let font_size = ann
                        .text_style
                        .as_ref()
                        .and_then(|s| s.font_size_pt)
                        .unwrap_or(12.0)
                        .clamp(6.0, 48.0);
                    let family = ann
                        .text_style
                        .as_ref()
                        .and_then(|s| s.font_family.as_deref())
                        .unwrap_or("sans");
                    let font = note_fonts.map(|nf| match family {
                        "serif" => nf.serif,
                        "mono" => nf.mono,
                        "hand" => nf.hand,
                        _ => nf.sans,
                    });
                    let text_color = pen_stroke_color(&ann.color);
                    let box_w_pts = (pdf_rect.right().value - pdf_rect.left().value).max(24.0);
                    let box_h_pts = (pdf_rect.top().value - pdf_rect.bottom().value).max(14.0);
                    let pad = 4.5_f32;
                    let line_h = (font_size * 1.28).max(7.5);
                    let avg_char_w = (font_size * if family == "mono" { 0.60 } else { 0.50 }).max(3.2);
                    let max_chars = (((box_w_pts - pad * 2.0).max(16.0)) / avg_char_w).floor() as usize;
                    let max_lines = (((box_h_pts - pad * 2.0).max(line_h)) / line_h).floor().max(1.0) as usize;
                    let wrapped = wrap_text_for_box(ann.note_markdown.trim(), max_chars, max_lines);

                    if let Some(font_tok) = font {
                        for (idx, line) in wrapped.iter().enumerate() {
                            if line.is_empty() {
                                continue;
                            }
                            let baseline_y =
                                pdf_rect.top().value - pad - font_size * 0.88 - (idx as f32) * line_h;
                            if baseline_y < pdf_rect.bottom().value + 1.5 {
                                break;
                            }
                            if let Ok(mut txt_obj) = PdfPageTextObject::new(
                                doc,
                                line,
                                font_tok,
                                PdfPoints::new(font_size),
                            ) {
                                let _ = txt_obj.set_fill_color(text_color);
                                if txt_obj
                                    .translate(
                                        PdfPoints::new(pdf_rect.left().value + pad),
                                        PdfPoints::new(baseline_y),
                                    )
                                    .is_ok()
                                    && page.objects_mut().add_text_object(txt_obj).is_ok()
                                {
                                    rendered = true;
                                }
                            }
                        }
                    }
                }
            }
            let comment = compose_note_comment(ann);
            let body = if comment.is_empty() {
                "Nota".to_string()
            } else {
                comment
            };
            let (nx, ny) = ann
                .rects
                .first()
                .map(|r| {
                    if ann.quoted_text.trim().is_empty() && r.w >= 0.04 {
                        ((r.x + r.w).clamp(0.03, 0.96), r.y.clamp(0.03, 0.96))
                    } else {
                        (r.x.clamp(0.03, 0.96), r.y.clamp(0.03, 0.96))
                    }
                })
                .unwrap_or_else(|| {
                    let slot = *margin_note_slot;
                    *margin_note_slot += 1;
                    (0.95, (0.05 + slot as f32 * 0.045).min(0.94))
                });
            let rect = mapper.sticky_rect_at(page, nx, ny);
            rendered |= add_sticky_note(page, rect, &ann.color, &body);
        }
        "snip" => {
            let border = snip_border_color(&ann.color);
            let fill = PdfColor::new(border.red(), border.green(), border.blue(), 28);
            for r in &ann.rects {
                if r.w <= 0.0 || r.h <= 0.0 {
                    continue;
                }
                let pdf_rect = mapper.rect(page, r);
                if let Ok(mut path) = PdfPagePathObject::new_rect(
                    doc,
                    pdf_rect,
                    Some(border),
                    Some(PdfPoints::new(1.25)),
                    Some(fill),
                ) {
                    let _ = path.set_dash_array(
                        &[PdfPoints::new(4.0), PdfPoints::new(3.0)],
                        PdfPoints::ZERO,
                    );
                    if page.objects_mut().add_path_object(path).is_ok() {
                        rendered = true;
                    }
                }
            }
            let comment = compose_note_comment(ann);
            if !comment.is_empty() {
                let (nx, ny) = ann
                    .rects
                    .first()
                    .map(|r| ((r.x + r.w).clamp(0.03, 0.97), r.y.clamp(0.03, 0.97)))
                    .unwrap_or_else(|| {
                        let slot = *margin_note_slot;
                        *margin_note_slot += 1;
                        (0.95, (0.05 + slot as f32 * 0.045).min(0.94))
                    });
                let rect = mapper.sticky_rect_at(page, nx, ny);
                rendered |= add_sticky_note(page, rect, &ann.color, &comment);
            }
        }
        "bookmark" => {
            let comment = compose_note_comment(ann);
            if !comment.is_empty() {
                let slot = *margin_note_slot;
                *margin_note_slot += 1;
                let rect = mapper.sticky_rect_at(page, 0.95, (0.05 + slot as f32 * 0.045).min(0.94));
                rendered |= add_sticky_note(page, rect, &ann.color, &format!("🔖 {comment}"));
            }
        }
        _ => {}
    }
    rendered
}

/// Exports a **new** annotated copy of `source_pdf_path` to `output_path` with Papero's highlights,
/// handwritten ink strokes, typed sticky notes, and snips baked in.
///
/// Strictly enforces Papero's read-only contract:
/// 1. Refuses writing inside any configured `source_root_paths`,
/// 2. Refuses overwriting `source_pdf_path`,
/// 3. Writes to a temporary sibling file and atomically renames on success.
pub fn export_annotated_pdf_copy(
    source_pdf_path: &Path,
    output_path: &Path,
    annotations: &[FileAnnotation],
    source_root_paths: &[String],
    pdfium_lib_path: Option<&Path>,
) -> Result<AnnotatedPdfExportReport> {
    assert_path_outside_source_roots(output_path, source_root_paths, "annotated PDF copy")?;

    if !source_pdf_path.is_file() {
        return Err(CoreError::NotFound(format!(
            "source PDF not found: {}",
            source_pdf_path.display()
        )));
    }

    if let (Ok(canon_src), Ok(canon_out)) = (
        std::fs::canonicalize(source_pdf_path),
        std::fs::canonicalize(output_path),
    ) {
        if canon_src == canon_out {
            return Err(CoreError::Config(
                "Strictly read-only guard: destination cannot overwrite the original PDF file"
                    .into(),
            ));
        }
    }

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let base_name = output_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("annotated.pdf");
    let tmp_path =
        output_path.with_file_name(format!(".{base_name}.{}.tmp", uuid::Uuid::new_v4()));

    let src_owned = source_pdf_path.to_path_buf();
    let tmp_owned = tmp_path.clone();
    let anns_owned = annotations.to_vec();

    let (pages_annotated, annotations_rendered) =
        with_pdfium(pdfium_lib_path, move |pdfium| -> Result<(usize, usize)> {
            let mut doc = open_pdf_document(pdfium, &src_owned)?;
            let page_count = doc.pages().len() as u32;

            let mut by_page: BTreeMap<u32, Vec<&FileAnnotation>> = BTreeMap::new();
            for ann in &anns_owned {
                if ann.page_ord >= 1 && ann.page_ord <= page_count {
                    by_page.entry(ann.page_ord).or_default().push(ann);
                }
            }

            let note_fonts = if anns_owned.iter().any(|a| a.kind == "note") {
                Some(BuiltinNoteFonts {
                    sans: doc.fonts_mut().helvetica(),
                    serif: doc.fonts_mut().times_roman(),
                    mono: doc.fonts_mut().courier(),
                    hand: doc.fonts_mut().helvetica_oblique(),
                })
            } else {
                None
            };

            let mut pages_touched = 0usize;
            let mut anns_rendered = 0usize;

            for (page_ord, page_anns) in by_page {
                let Ok(mut page) = doc.pages_mut().get((page_ord - 1) as u16) else {
                    continue;
                };
                page.set_content_regeneration_strategy(
                    PdfPageContentRegenerationStrategy::Manual,
                );
                let mapper = PageCoordMapper::new(&page);
                let mut margin_note_slot = 0usize;
                let mut page_had_render = false;

                for ann in page_anns {
                    if render_annotation_on_page(
                        &doc,
                        &mut page,
                        &mapper,
                        ann,
                        note_fonts.as_ref(),
                        &mut margin_note_slot,
                    ) {
                        anns_rendered += 1;
                        page_had_render = true;
                    }
                }

                if page_had_render {
                    page.regenerate_content().map_err(|e| {
                        CoreError::Extract(format!(
                            "failed regenerating annotated PDF page {page_ord}: {e:?}"
                        ))
                    })?;
                    pages_touched += 1;
                }
            }

            doc.save_to_file(&tmp_owned).map_err(|e| {
                CoreError::Extract(format!(
                    "failed saving annotated PDF copy to {}: {e:?}",
                    tmp_owned.display()
                ))
            })?;
            Ok((pages_touched, anns_rendered))
        })?;

    // Atomic rename (with Windows overwrite retry)
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..10 {
        match std::fs::rename(&tmp_path, output_path) {
            Ok(()) => {
                return Ok(AnnotatedPdfExportReport {
                    output_path: output_path.to_string_lossy().to_string(),
                    pages_annotated,
                    annotations_rendered,
                });
            }
            Err(e) => {
                #[cfg(target_os = "windows")]
                if output_path.exists() {
                    let _ = std::fs::remove_file(output_path);
                    if std::fs::rename(&tmp_path, output_path).is_ok() {
                        return Ok(AnnotatedPdfExportReport {
                            output_path: output_path.to_string_lossy().to_string(),
                            pages_annotated,
                            annotations_rendered,
                        });
                    }
                }
                last_err = Some(e);
                if attempt < 9 {
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
        }
    }
    let _ = std::fs::remove_file(&tmp_path);
    Err(CoreError::Io(last_err.unwrap_or_else(|| {
        std::io::Error::other("atomic annotated PDF write failed")
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::repos::annotations::{InkStroke, TextNoteStyle};

    fn sample_annotations() -> Vec<FileAnnotation> {
        vec![
            FileAnnotation {
                id: 1,
                blake3_hash: "h".into(),
                page_ord: 1,
                kind: "highlight".into(),
                color: "yellow".into(),
                rects: vec![NormalizedRect {
                    x: 0.1,
                    y: 0.15,
                    w: 0.45,
                    h: 0.04,
                }],
                quoted_text: "Theorem 1".into(),
                note_markdown: "Key lemma".into(),
                image_data_url: None,
                strokes: vec![],
                ink_transcript: String::new(),
                context_text: String::new(),
                text_style: None,
                created_at: 0,
                updated_at: 0,
            },
            FileAnnotation {
                id: 2,
                blake3_hash: "h".into(),
                page_ord: 1,
                kind: "ink".into(),
                color: "blue".into(),
                rects: vec![],
                quoted_text: String::new(),
                note_markdown: String::new(),
                image_data_url: None,
                strokes: vec![InkStroke {
                    id: "s1".into(),
                    tool: "pen".into(),
                    color: "blue".into(),
                    width_norm: 0.004,
                    points: vec![[0.2, 0.3, 0.5], [0.3, 0.32, 0.5], [0.4, 0.28, 0.5]],
                }],
                ink_transcript: "check boundary".into(),
                context_text: String::new(),
                text_style: None,
                created_at: 0,
                updated_at: 0,
            },
            FileAnnotation {
                id: 3,
                blake3_hash: "h".into(),
                page_ord: 1,
                kind: "note".into(),
                color: "green".into(),
                rects: vec![NormalizedRect {
                    x: 0.62,
                    y: 0.22,
                    w: 0.30,
                    h: 0.12,
                }],
                quoted_text: String::new(),
                note_markdown: "Verify $L^2$ compactness here.".into(),
                image_data_url: None,
                strokes: vec![],
                ink_transcript: String::new(),
                context_text: String::new(),
                text_style: Some(TextNoteStyle {
                    font_family: Some("serif".into()),
                    font_size_pt: Some(13.0),
                }),
                created_at: 0,
                updated_at: 0,
            },
        ]
    }

    #[test]
    fn refuses_export_inside_source_roots() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("paper.pdf");
        std::fs::write(&src, b"%PDF-1.4\n").unwrap();
        let out_inside = dir.path().join("sub").join("paper_annot.pdf");
        let roots = vec![dir.path().to_string_lossy().to_string()];

        let err = export_annotated_pdf_copy(&src, &out_inside, &[], &roots, None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("Strictly read-only guard"), "got: {msg}");
        assert!(!out_inside.exists());
    }

    #[test]
    fn exports_annotated_pdf_copy_with_paths_and_sticky_notes() {
        let src_dir = tempfile::tempdir().unwrap();
        let out_dir = tempfile::tempdir().unwrap();
        let src_pdf = src_dir.path().join("original.pdf");
        let out_pdf = out_dir.path().join("original_annotato.pdf");

        let src_for_create = src_pdf.clone();
        let created = with_pdfium(None, move |pdfium| {
            let mut doc = pdfium
                .create_new_pdf()
                .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            let font = doc.fonts_mut().helvetica();
            let mut page = doc
                .pages_mut()
                .create_page_at_end(PdfPagePaperSize::a4())
                .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            let mut text_obj =
                PdfPageTextObject::new(&doc, "Theorem 1. Compactness.", font, PdfPoints::new(14.0))
                    .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            text_obj
                .translate(PdfPoints::new(72.0), PdfPoints::new(720.0))
                .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            page.objects_mut()
                .add_text_object(text_obj)
                .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            doc.save_to_file(&src_for_create)
                .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            Ok(())
        });

        if let Err(CoreError::MissingExternalTool { .. }) = created {
            // Bare CI runners without staged libpdfium skip cleanly.
            return;
        }
        created.expect("created sample source PDF");
        let orig_bytes = std::fs::read(&src_pdf).unwrap();

        let roots = vec![src_dir.path().to_string_lossy().to_string()];
        let anns = sample_annotations();
        let report = export_annotated_pdf_copy(&src_pdf, &out_pdf, &anns, &roots, None).unwrap();

        assert_eq!(report.pages_annotated, 1);
        assert_eq!(report.annotations_rendered, 3);
        assert!(out_pdf.is_file());
        // Source file must remain bit-for-bit untouched
        assert_eq!(std::fs::read(&src_pdf).unwrap(), orig_bytes);

        // Verify exported PDF opens cleanly and contains the new path objects + sticky annotations
        let out_check = out_pdf.clone();
        let (path_count, annot_count) = with_pdfium(None, move |pdfium| {
            let doc = open_pdf_document(pdfium, &out_check)?;
            let page = doc
                .pages()
                .get(0)
                .map_err(|e| CoreError::Extract(format!("{e:?}")))?;
            let paths = page
                .objects()
                .iter()
                .filter(|o| o.object_type() == PdfPageObjectType::Path)
                .count();
            let annots = page.annotations().len();
            Ok((paths, annots))
        })
        .unwrap();

        assert!(path_count >= 2, "expected highlight + ink path objects, got {path_count}");
        assert!(annot_count >= 3, "expected 3 sticky note annotations, got {annot_count}");
    }
}
