use crate::config::configure_background_command;
use crate::error::{CoreError, Result};
use crate::extract::types::InkStroke;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemInkOcrStatus {
    pub available: bool,
    pub engine: String,
}

/// Reports whether a zero-bundle OS-native handwriting recognizer is available on the current OS.
pub fn system_ink_ocr_status() -> SystemInkOcrStatus {
    #[cfg(target_os = "macos")]
    {
        SystemInkOcrStatus {
            available: true,
            engine: "Apple Vision".to_string(),
        }
    }
    #[cfg(target_os = "windows")]
    {
        SystemInkOcrStatus {
            available: true,
            engine: "Windows Ink / OCR".to_string(),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        SystemInkOcrStatus {
            available: false,
            engine: "none".to_string(),
        }
    }
}

/// Returns true if the stroke list contains at least one non-empty handwriting `pen` stroke.
pub fn has_pen_strokes(strokes: &[InkStroke]) -> bool {
    strokes
        .iter()
        .any(|s| s.tool.eq_ignore_ascii_case("pen") && !s.points.is_empty())
}

/// Returns true if the stroke list contains at least one non-empty `highlighter` stroke.
pub fn has_highlighter_strokes(strokes: &[InkStroke]) -> bool {
    strokes
        .iter()
        .any(|s| s.tool.eq_ignore_ascii_case("highlighter") && !s.points.is_empty())
}

/// Filters strokes suitable for handwriting OCR.
/// When pen strokes exist, freehand highlighter bands are ignored so they do not obscure text.
fn select_ocr_strokes(strokes: &[InkStroke]) -> Vec<&InkStroke> {
    let pen_only: Vec<&InkStroke> = strokes
        .iter()
        .filter(|s| s.tool.eq_ignore_ascii_case("pen") && !s.points.is_empty())
        .collect();
    pen_only
}

struct RasterizedInk {
    width: u32,
    height: u32,
    /// Row-major `RGBA8` pixels (black ink on pure white `#FFFFFF` background).
    rgba: Vec<u8>,
}

/// Rasterizes vector ink strokes onto a clean high-contrast white canvas with smooth anti-aliased
/// black capsule segments so OS bitmap recognizers (Apple Vision / Windows Media OCR fallback)
/// receive sharp handwriting even for tiny margin notes.
fn rasterize_strokes_to_rgba(strokes: &[&InkStroke], page_aspect: f32) -> Option<RasterizedInk> {
    if strokes.is_empty() {
        return None;
    }
    let aspect = if page_aspect.is_finite() {
        page_aspect.clamp(0.35, 3.0)
    } else {
        0.707
    };

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut total_pts = 0usize;

    for st in strokes {
        for &[px, py, _] in &st.points {
            if !px.is_finite() || !py.is_finite() {
                continue;
            }
            let ax = px.clamp(0.0, 1.0) * aspect;
            let ay = py.clamp(0.0, 1.0);
            min_x = min_x.min(ax);
            min_y = min_y.min(ay);
            max_x = max_x.max(ax);
            max_y = max_y.max(ay);
            total_pts += 1;
        }
    }
    if total_pts == 0 || !min_x.is_finite() {
        return None;
    }

    let span_x = (max_x - min_x).max(0.015);
    let span_y = (max_y - min_y).max(0.015);

    // Target a crisp glyph height (at least 180 px vertically, capped at 1200 px max dimension)
    let pad: f32 = 32.0;
    let max_inner: f32 = 1136.0;
    let desired_scale = (220.0 / span_y).max(320.0 / span_x).clamp(600.0, 4200.0);
    let max_allowed_scale = (max_inner / span_x).min(max_inner / span_y);
    let scale = desired_scale.min(max_allowed_scale).max(120.0);

    let width = ((span_x * scale + pad * 2.0).ceil() as u32).clamp(64, 1280);
    let height = ((span_y * scale + pad * 2.0).ceil() as u32).clamp(64, 1280);

    let mut luma = vec![255u8; (width as usize) * (height as usize)];

    let draw_capsule = |buf: &mut [u8], x0: f32, y0: f32, x1: f32, y1: f32, radius: f32| {
        let r = radius.clamp(1.6, 8.5);
        let feather = r + 1.25;
        let bx0 = ((x0.min(x1) - feather).floor() as i32).max(0);
        let by0 = ((y0.min(y1) - feather).floor() as i32).max(0);
        let bx1 = ((x0.max(x1) + feather).ceil() as i32).min(width as i32 - 1);
        let by1 = ((y0.max(y1) + feather).ceil() as i32).min(height as i32 - 1);

        let dx = x1 - x0;
        let dy = y1 - y0;
        let seg_len_sq = dx * dx + dy * dy;

        for py in by0..=by1 {
            let cy = py as f32 + 0.5;
            let row_off = (py as usize) * (width as usize);
            for px in bx0..=bx1 {
                let cx = px as f32 + 0.5;
                let t = if seg_len_sq > 1e-6 {
                    (((cx - x0) * dx + (cy - y0) * dy) / seg_len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let proj_x = x0 + t * dx;
                let proj_y = y0 + t * dy;
                let dist = ((cx - proj_x).powi(2) + (cy - proj_y).powi(2)).sqrt();
                if dist <= feather {
                    let cov = if dist <= r - 0.5 {
                        1.0
                    } else {
                        (1.0 - (dist - (r - 0.5)) / 1.75).clamp(0.0, 1.0)
                    };
                    let val = ((1.0 - cov) * 255.0).round() as u8;
                    let idx = row_off + px as usize;
                    if val < buf[idx] {
                        buf[idx] = val;
                    }
                }
            }
        }
    };

    for st in strokes {
        let base_r = (st.width_norm * scale * 0.55).clamp(2.2, 5.5);
        if st.points.len() == 1 {
            let [x0, y0, _] = st.points[0];
            let sx = (x0.clamp(0.0, 1.0) * aspect - min_x) * scale + pad;
            let sy = (y0.clamp(0.0, 1.0) - min_y) * scale + pad;
            draw_capsule(&mut luma, sx, sy, sx, sy, base_r);
            continue;
        }
        for pair in st.points.windows(2) {
            let [x0, y0, p0] = pair[0];
            let [x1, y1, p1] = pair[1];
            if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
                continue;
            }
            let sx0 = (x0.clamp(0.0, 1.0) * aspect - min_x) * scale + pad;
            let sy0 = (y0.clamp(0.0, 1.0) - min_y) * scale + pad;
            let sx1 = (x1.clamp(0.0, 1.0) * aspect - min_x) * scale + pad;
            let sy1 = (y1.clamp(0.0, 1.0) - min_y) * scale + pad;
            let p_avg = ((p0 + p1) * 0.5).clamp(0.25, 1.0);
            let r = base_r * (0.75 + 0.35 * p_avg);
            draw_capsule(&mut luma, sx0, sy0, sx1, sy1, r);
        }
    }

    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for v in luma {
        rgba.push(v);
        rgba.push(v);
        rgba.push(v);
        rgba.push(255);
    }
    Some(RasterizedInk {
        width,
        height,
        rgba,
    })
}

/// Encodes ink strokes into a high-contrast PNG byte buffer suitable for OCR or diagnostics.
pub fn rasterize_strokes_to_png(strokes: &[InkStroke], page_aspect: f32) -> Result<Option<Vec<u8>>> {
    let selected = select_ocr_strokes(strokes);
    let Some(img) = rasterize_strokes_to_rgba(&selected, page_aspect) else {
        return Ok(None);
    };
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut out), img.width, img.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| CoreError::Extract(format!("ink PNG header encode failed: {e}")))?;
        writer
            .write_image_data(&img.rgba)
            .map_err(|e| CoreError::Extract(format!("ink PNG data encode failed: {e}")))?;
    }
    Ok(Some(out))
}

fn clean_ocr_transcript(raw: &str) -> String {
    raw.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

struct TempInkImage {
    path: PathBuf,
}

impl Drop for TempInkImage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Splits a CLI command template into `(program, args)` respecting single/double quotes
/// without ever invoking an OS shell (`sh -c` / `cmd /C`).
pub fn parse_command_template(template: &str, image_path: &str) -> Option<(String, Vec<String>)> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = template.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
            }
            '"' if !in_single => {
                in_double = !in_double;
            }
            '\\' if in_double => {
                if let Some(&next) = chars.peek() {
                    if next == '"' || next == '\\' {
                        cur.push(chars.next().unwrap());
                    } else {
                        cur.push(c);
                    }
                } else {
                    cur.push(c);
                }
            }
            ch if ch.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return None;
    }

    let mut replaced_placeholder = false;
    let program = tokens.remove(0);
    let mut args = Vec::with_capacity(tokens.len() + 1);
    for tok in tokens {
        if tok.contains("{image}") {
            replaced_placeholder = true;
            args.push(tok.replace("{image}", image_path));
        } else {
            args.push(tok);
        }
    }
    if !replaced_placeholder {
        args.push(image_path.to_string());
    }
    Some((program, args))
}

/// Transcribes handwritten ink strokes using a user-configured external local CLI command
/// (available on Linux/Ubuntu, macOS, and Windows — e.g. TrOCR, EasyOCR, PaddleOCR,
/// RapidLaTeXOCR, Pix2Tex, or Tesseract). Writes the rasterized ink PNG to a temporary file,
/// substitutes `{image}` (or appends the path), enforces a 30s timeout, and deletes the temp PNG.
pub fn transcribe_ink_with_custom_command(
    strokes: &[InkStroke],
    page_aspect: f32,
    command_template: &str,
) -> Result<String> {
    let trimmed_cmd = command_template.trim();
    if trimmed_cmd.is_empty() {
        return Ok(String::new());
    }
    let Some(png_bytes) = rasterize_strokes_to_png(strokes, page_aspect)? else {
        return Ok(String::new());
    };

    let tmp_path = std::env::temp_dir().join(format!("papero-ink-{}.png", uuid::Uuid::new_v4()));
    std::fs::write(&tmp_path, &png_bytes)?;
    let _tmp_guard = TempInkImage {
        path: tmp_path.clone(),
    };

    let img_str = tmp_path.to_string_lossy().into_owned();
    let Some((program, args)) = parse_command_template(trimmed_cmd, &img_str) else {
        return Ok(String::new());
    };

    let mut cmd = Command::new(&program);
    configure_background_command(&mut cmd);
    cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(program = %program, error = %err, "custom ink OCR command failed to spawn");
            return Ok(String::new());
        }
    };

    // Drain stdout and stderr concurrently on background threads so verbose CLI output (>64 KB)
    // can never deadlock the child process while we poll `try_wait()` with a 30s timeout.
    let stdout_handle = child.stdout.take().map(|mut out| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|mut err_pipe| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = err_pipe.read_to_end(&mut buf);
            buf
        })
    });

    let deadline = Instant::now() + Duration::from_secs(30);
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    tracing::warn!(program = %program, "custom ink OCR command timed out after 30s");
                    return Ok(String::new());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                tracing::warn!(program = %program, error = %err, "custom ink OCR command wait failed");
                return Ok(String::new());
            }
        }
    };

    let stdout_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if !exit_status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        tracing::debug!(
            program = %program,
            status = ?exit_status.code(),
            stderr = %stderr.trim(),
            "custom ink OCR command returned non-zero status"
        );
        return Ok(String::new());
    }

    let stdout = String::from_utf8_lossy(&stdout_bytes);
    Ok(clean_ocr_transcript(&stdout))
}

/// Runs the host OS's built-in bitmap OCR directly on an `RGBA8` image crop
/// (Apple Vision `VNRecognizeTextRequest` on macOS, `Windows.Media.Ocr` on Windows;
/// graceful empty no-op on Linux where Tesseract handles bitmap OCR).
pub fn recognize_rgba_image_native(
    width: u32,
    height: u32,
    rgba: &[u8],
    preferred_lang: &str,
) -> Result<String> {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if width == 0 || height == 0 || expected == 0 || rgba.len() < expected {
        return Ok(String::new());
    }
    let slice = &rgba[..expected];

    #[cfg(target_os = "macos")]
    {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(Cursor::new(&mut png_bytes), width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder
                .write_header()
                .map_err(|e| CoreError::Extract(format!("native OCR PNG header error: {e}")))?;
            writer
                .write_image_data(slice)
                .map_err(|e| CoreError::Extract(format!("native OCR PNG write error: {e}")))?;
        }
        macos_vision_recognize_png(&png_bytes, preferred_lang)
    }

    #[cfg(target_os = "windows")]
    {
        let _ = preferred_lang;
        Ok(windows_recognize_rgba(width, height, slice))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (slice, preferred_lang);
        Ok(String::new())
    }
}

/// Transcribes handwritten ink strokes using the host OS's built-in handwriting recognizer
/// (Apple Vision on macOS, Windows Ink / Media OCR on Windows; graceful empty no-op on Linux).
///
/// Never returns an error when optional OS handwriting packs are absent — degrades gracefully
/// to an empty transcript so spatial PDF context and typed captions continue working seamlessly.
pub fn transcribe_ink_strokes(
    strokes: &[InkStroke],
    page_aspect: f32,
    preferred_lang: &str,
) -> Result<String> {
    let selected = select_ocr_strokes(strokes);
    if selected.is_empty() {
        return Ok(String::new());
    }

    #[cfg(target_os = "macos")]
    {
        let Some(png_bytes) = rasterize_strokes_to_png(strokes, page_aspect)? else {
            return Ok(String::new());
        };
        macos_vision_recognize_png(&png_bytes, preferred_lang)
    }

    #[cfg(target_os = "windows")]
    {
        Ok(windows_recognize_ink(&selected, page_aspect, preferred_lang))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (page_aspect, preferred_lang);
        Ok(String::new())
    }
}

#[cfg(target_os = "macos")]
fn macos_vision_recognize_png(png_bytes: &[u8], preferred_lang: &str) -> Result<String> {
    use objc2::rc::{autoreleasepool, Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSRect, NSString};

    #[link(name = "Vision", kind = "framework")]
    extern "C" {
        static VNImageOptionProperties: *const AnyObject;
    }

    autoreleasepool(|_| {
        // Ensure ld64 retains `-framework Vision` even with LTO / dead-strip enabled.
        let _vision_linked = std::hint::black_box(unsafe { VNImageOptionProperties });
        let Some(handler_cls) = AnyClass::get(c"VNImageRequestHandler") else {
            return Ok(String::new());
        };
        let Some(req_cls) = AnyClass::get(c"VNRecognizeTextRequest") else {
            return Ok(String::new());
        };

        let ns_data = NSData::with_bytes(png_bytes);
        let empty_opts = NSDictionary::<NSString, AnyObject>::new();

        // SAFETY: `VNImageRequestHandler` and `VNRecognizeTextRequest` are standard macOS Vision
        // classes; every pointer is checked for null and owned via `Retained` inside an autoreleasepool.
        unsafe {
            let handler_alloc: Allocated<AnyObject> = msg_send![handler_cls, alloc];
            let handler: Option<Retained<AnyObject>> =
                msg_send![handler_alloc, initWithData: &*ns_data, options: &*empty_opts];
            let Some(handler) = handler else {
                return Ok(String::new());
            };

            let req: Option<Retained<AnyObject>> = msg_send![req_cls, new];
            let Some(req) = req else {
                return Ok(String::new());
            };

            // 0 = VNRequestTextRecognitionLevelAccurate (supports handwriting on macOS)
            let _: () = msg_send![&*req, setRecognitionLevel: 0_isize];
            let _: () = msg_send![&*req, setUsesLanguageCorrection: Bool::YES];
            let _: () = msg_send![&*req, setMinimumTextHeight: 0.0_f32];

            // Configure preferred language priority (Italian / English / French / German)
            let langs: Vec<Retained<NSString>> = if preferred_lang.eq_ignore_ascii_case("en") {
                vec![
                    NSString::from_str("en-US"),
                    NSString::from_str("it-IT"),
                    NSString::from_str("fr-FR"),
                    NSString::from_str("de-DE"),
                ]
            } else {
                vec![
                    NSString::from_str("it-IT"),
                    NSString::from_str("en-US"),
                    NSString::from_str("fr-FR"),
                    NSString::from_str("de-DE"),
                ]
            };
            let lang_arr = NSArray::from_retained_slice(&langs);
            let _: () = msg_send![&*req, setRecognitionLanguages: &*lang_arr];

            let supports_auto_lang: Bool =
                msg_send![&*req, respondsToSelector: sel!(setAutomaticallyDetectsLanguage:)];
            if supports_auto_lang.as_bool() {
                let _: () = msg_send![&*req, setAutomaticallyDetectsLanguage: Bool::YES];
            }

            let req_arr = NSArray::from_retained_slice(std::slice::from_ref(&req));
            let mut err_ptr: *mut NSError = std::ptr::null_mut();
            let ok: Bool = msg_send![&*handler, performRequests: &*req_arr, error: &mut err_ptr];
            if !ok.as_bool() {
                if !err_ptr.is_null() {
                    let desc: Retained<NSString> = msg_send![err_ptr, localizedDescription];
                    tracing::debug!("Apple Vision handwriting OCR failed: {}", desc);
                }
                return Ok(String::new());
            }

            let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*req, results];
            let Some(results) = results else {
                return Ok(String::new());
            };

            let count = results.count();
            let mut items: Vec<(f64, f64, f64, String)> = Vec::with_capacity(count);
            for idx in 0..count {
                let obs = results.objectAtIndex(idx);
                let bbox: NSRect = msg_send![&*obs, boundingBox];
                let cands: Option<Retained<NSArray<AnyObject>>> =
                    msg_send![&*obs, topCandidates: 1_usize];
                if let Some(cands) = cands {
                    if cands.count() > 0 {
                        let first = cands.objectAtIndex(0);
                        let text: Option<Retained<NSString>> = msg_send![&*first, string];
                        if let Some(text) = text {
                            let s = text.to_string();
                            let trimmed = s.trim();
                            if !trimmed.is_empty() {
                                // Vision origin is bottom-left; convert to top-down Y
                                let top_y = 1.0 - (bbox.origin.y + bbox.size.height);
                                let left_x = bbox.origin.x;
                                let h = bbox.size.height.max(0.01);
                                items.push((top_y, left_x, h, trimmed.to_string()));
                            }
                        }
                    }
                }
            }

            // Total-order two-pass visual line clustering (avoids non-transitive sort_by panics)
            items.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            let mut ordered: Vec<String> = Vec::with_capacity(items.len());
            let mut line_buf: Vec<(f64, f64, f64, String)> = Vec::new();
            let mut anchor_y = 0.0_f64;
            let mut anchor_h = 0.0_f64;
            for item in items {
                if line_buf.is_empty() {
                    anchor_y = item.0;
                    anchor_h = item.2;
                    line_buf.push(item);
                } else {
                    let line_tol = (anchor_h.min(item.2) * 0.6).max(0.02);
                    if (item.0 - anchor_y).abs() <= line_tol {
                        line_buf.push(item);
                    } else {
                        line_buf.sort_by(|a, b| a.1.total_cmp(&b.1));
                        ordered.extend(line_buf.drain(..).map(|(_, _, _, t)| t));
                        anchor_y = item.0;
                        anchor_h = item.2;
                        line_buf.push(item);
                    }
                }
            }
            if !line_buf.is_empty() {
                line_buf.sort_by(|a, b| a.1.total_cmp(&b.1));
                ordered.extend(line_buf.drain(..).map(|(_, _, _, t)| t));
            }

            let joined = ordered.join(" ");
            Ok(clean_ocr_transcript(&joined))
        }
    })
}

#[cfg(target_os = "windows")]
enum WinInkJob {
    RecognizeStrokes {
        strokes: Vec<InkStroke>,
        page_aspect: f32,
        preferred_lang: String,
        reply_tx: std::sync::mpsc::SyncSender<String>,
    },
    RecognizeRgba {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        reply_tx: std::sync::mpsc::SyncSender<String>,
    },
}

#[cfg(target_os = "windows")]
type WinInkSender = std::sync::Mutex<std::sync::mpsc::Sender<WinInkJob>>;

#[cfg(target_os = "windows")]
fn windows_ink_worker_sender() -> Option<&'static WinInkSender> {
    use std::sync::{mpsc, Mutex, OnceLock};
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    static WORKER_TX: OnceLock<std::result::Result<WinInkSender, String>> = OnceLock::new();

    let init = WORKER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WinInkJob>();
        std::thread::Builder::new()
            .name("papero-win-ink".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                // SAFETY: Permanently pin the process-wide MTA usage count >= 1 and bind this
                // dedicated immortal worker thread to MTA without EVER calling `RoUninitialize()`.
                // `windows-rs` caches `IAgileObject` activation factories statically via
                // `FactoryCache` (`mem::forget`), and `RecognizeAsync` completion callbacks
                // unwind on WinRT threadpool threads after signaling completion; calling
                // `RoUninitialize()` drops MTA refcount to 0 and unloads `Windows.UI.Input.Inking.dll`
                // / `inkobj.dll` / `Windows.Media.Ocr.dll`, causing `0xc0000005` (`STATUS_ACCESS_VIOLATION`).
                let _ = unsafe { CoIncrementMTAUsage() };
                let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };

                while let Ok(job) = rx.recv() {
                    match job {
                        WinInkJob::RecognizeStrokes {
                            strokes,
                            page_aspect,
                            preferred_lang,
                            reply_tx,
                        } => {
                            let outcome =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    let refs: Vec<&InkStroke> = strokes.iter().collect();
                                    windows_recognize_ink_on_worker(
                                        &refs,
                                        page_aspect,
                                        &preferred_lang,
                                    )
                                }))
                                .unwrap_or_default();
                            let _ = reply_tx.send(outcome);
                        }
                        WinInkJob::RecognizeRgba {
                            width,
                            height,
                            rgba,
                            reply_tx,
                        } => {
                            let outcome =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    windows_media_ocr_rgba_buffer(width, height, &rgba)
                                        .map(|t| clean_ocr_transcript(&t))
                                        .unwrap_or_default()
                                }))
                                .unwrap_or_default();
                            let _ = reply_tx.send(outcome);
                        }
                    }
                }
            })
            .map(|_| Mutex::new(tx))
            .map_err(|e| format!("failed spawning Windows ink worker thread: {e}"))
    });

    init.as_ref().ok()
}

#[cfg(target_os = "windows")]
fn windows_recognize_ink(strokes: &[&InkStroke], page_aspect: f32, preferred_lang: &str) -> String {
    if strokes.is_empty() {
        return String::new();
    }
    let Some(sender_mutex) = windows_ink_worker_sender() else {
        return String::new();
    };
    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel::<String>(1);
    let job = WinInkJob::RecognizeStrokes {
        strokes: strokes.iter().copied().cloned().collect(),
        page_aspect,
        preferred_lang: preferred_lang.to_string(),
        reply_tx,
    };
    let sent = {
        let tx = sender_mutex.lock().unwrap_or_else(|e| e.into_inner());
        tx.send(job).is_ok()
    };
    if !sent {
        return String::new();
    }
    reply_rx.recv().unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn windows_recognize_rgba(width: u32, height: u32, rgba: &[u8]) -> String {
    let Some(sender_mutex) = windows_ink_worker_sender() else {
        return String::new();
    };
    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel::<String>(1);
    let job = WinInkJob::RecognizeRgba {
        width,
        height,
        rgba: rgba.to_vec(),
        reply_tx,
    };
    let sent = {
        let tx = sender_mutex.lock().unwrap_or_else(|e| e.into_inner());
        tx.send(job).is_ok()
    };
    if !sent {
        return String::new();
    }
    reply_rx.recv().unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn windows_recognize_ink_on_worker(
    strokes: &[&InkStroke],
    page_aspect: f32,
    preferred_lang: &str,
) -> String {
    // Primary: Online stroke recognition via Windows.UI.Input.Inking (uses stroke order + direction!)
    if let Ok(text) = windows_ink_recognizer(strokes, page_aspect, preferred_lang) {
        let cleaned = clean_ocr_transcript(&text);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }

    // Fallback: Bitmap OCR via Windows.Media.Ocr if no handwriting recognizer pack is installed
    if let Ok(text) = windows_media_ocr_fallback(strokes, page_aspect) {
        return clean_ocr_transcript(&text);
    }

    String::new()
}

#[cfg(target_os = "windows")]
fn windows_ink_recognizer(
    strokes: &[&InkStroke],
    page_aspect: f32,
    preferred_lang: &str,
) -> windows::core::Result<String> {
    use windows::Foundation::Point;
    use windows::UI::Input::Inking::{
        InkPoint, InkRecognitionTarget, InkRecognizerContainer, InkStrokeBuilder,
        InkStrokeContainer,
    };
    use windows_collections::IIterable;
    use windows_numerics::Matrix3x2;

    let recognizer_container = InkRecognizerContainer::new()?;
    let recognizers = recognizer_container.GetRecognizers()?;
    let rec_count = recognizers.Size()?;
    if rec_count == 0 {
        return Ok(String::new());
    }

    // Prefer a recognizer matching UI language when installed (otherwise OS default stays active)
    for i in 0..rec_count {
        let Ok(rec) = recognizers.GetAt(i) else {
            continue;
        };
        let Ok(name) = rec.Name() else {
            continue;
        };
        let low = name.to_string_lossy().to_ascii_lowercase();
        let matches_pref = if preferred_lang.eq_ignore_ascii_case("en") {
            low.contains("english")
        } else {
            low.contains("italian") || low.contains("italiano")
        };
        if matches_pref {
            let _ = recognizer_container.SetDefaultRecognizer(&rec);
            break;
        }
    }

    let aspect = if page_aspect.is_finite() {
        page_aspect.clamp(0.35, 3.0)
    } else {
        0.707
    };

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for st in strokes {
        for &[px, py, _] in &st.points {
            if !px.is_finite() || !py.is_finite() {
                continue;
            }
            let ax = px.clamp(0.0, 1.0) * aspect;
            let ay = py.clamp(0.0, 1.0);
            min_x = min_x.min(ax);
            min_y = min_y.min(ay);
            max_x = max_x.max(ax);
            max_y = max_y.max(ay);
        }
    }
    if !min_x.is_finite() {
        return Ok(String::new());
    }

    // Normalize cluster into ~120-900 DIPs so Windows Ink sees comfortable writing scale
    let span_x = (max_x - min_x).max(0.015);
    let span_y = (max_y - min_y).max(0.015);
    let scale = (180.0 / span_y).max(240.0 / span_x).clamp(400.0, 2600.0);
    let pad = 24.0_f32;

    let builder = InkStrokeBuilder::new()?;
    let stroke_container = InkStrokeContainer::new()?;
    let identity = Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: 0.0,
        M32: 0.0,
    };

    let mut added_any = false;
    for st in strokes {
        let mut pts: Vec<Option<InkPoint>> = Vec::with_capacity(st.points.len());
        for &[px, py, pressure] in &st.points {
            if !px.is_finite() || !py.is_finite() {
                continue;
            }
            let x = (px.clamp(0.0, 1.0) * aspect - min_x) * scale + pad;
            let y = (py.clamp(0.0, 1.0) - min_y) * scale + pad;
            let p = if pressure.is_finite() {
                pressure.clamp(0.1, 1.0)
            } else {
                0.5
            };
            if let Ok(ip) = InkPoint::CreateInkPoint(Point { X: x, Y: y }, p) {
                pts.push(Some(ip));
            }
        }
        if pts.is_empty() {
            continue;
        }
        let iterable = IIterable::<InkPoint>::from(pts);
        if let Ok(ink_stroke) = builder.CreateStrokeFromInkPoints(&iterable, identity) {
            stroke_container.AddStroke(&ink_stroke)?;
            added_any = true;
        }
    }

    if !added_any {
        return Ok(String::new());
    }

    let results = recognizer_container
        .RecognizeAsync(&stroke_container, InkRecognitionTarget::All)?
        .join()?;
    let count = results.Size()?;
    let mut words = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Ok(res) = results.GetAt(i) else {
            continue;
        };
        let Ok(cands) = res.GetTextCandidates() else {
            continue;
        };
        if cands.Size().unwrap_or(0) == 0 {
            continue;
        }
        let Ok(best) = cands.GetAt(0) else {
            continue;
        };
        let s = best.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            words.push(trimmed.to_string());
        }
    }
    Ok(words.join(" "))
}

#[cfg(target_os = "windows")]
fn windows_media_ocr_fallback(
    strokes: &[&InkStroke],
    page_aspect: f32,
) -> windows::core::Result<String> {
    let Some(img) = rasterize_strokes_to_rgba(strokes, page_aspect) else {
        return Ok(String::new());
    };
    windows_media_ocr_rgba_buffer(img.width, img.height, &img.rgba)
}

#[cfg(target_os = "windows")]
fn windows_media_ocr_rgba_buffer(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> windows::core::Result<String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    if width == 0 || height == 0 {
        return Ok(String::new());
    }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).clamp(512, 2600);

    // Downscale wide/upscaled crops to respect `OcrEngine::MaxImageDimension` (2600 px)
    let (eff_w, eff_h, bgra) = if width > max_dim || height > max_dim {
        let scale = (max_dim as f32 / width as f32).min(max_dim as f32 / height as f32);
        let dst_w = ((width as f32 * scale).floor() as u32).clamp(1, max_dim);
        let dst_h = ((height as f32 * scale).floor() as u32).clamp(1, max_dim);
        let mut out = Vec::with_capacity((dst_w as usize) * (dst_h as usize) * 4);
        for dy in 0..dst_h {
            let sy = (((dy as u64) * (height as u64)) / (dst_h as u64)).min((height - 1) as u64)
                as usize;
            let row_off = sy * (width as usize);
            for dx in 0..dst_w {
                let sx = (((dx as u64) * (width as u64)) / (dst_w as u64)).min((width - 1) as u64)
                    as usize;
                let idx = (row_off + sx) * 4;
                out.push(rgba[idx + 2]);
                out.push(rgba[idx + 1]);
                out.push(rgba[idx]);
                out.push(rgba[idx + 3]);
            }
        }
        (dst_w, dst_h, out)
    } else {
        // Convert RGBA8 -> BGRA8 so colored page scans retain accurate channels
        let mut out = Vec::with_capacity(rgba.len());
        for px in rgba.as_chunks::<4>().0 {
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
        (width, height, out)
    };

    let writer = DataWriter::new()?;
    writer.WriteBytes(&bgra)?;
    let buf = writer.DetachBuffer()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buf,
        BitmapPixelFormat::Bgra8,
        eff_w as i32,
        eff_h as i32,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    Ok(result.Text()?.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_letter_strokes() -> Vec<InkStroke> {
        // Draw crisp block word "TEST" in canonical page coordinates
        vec![
            // 'T'
            InkStroke {
                id: "t1".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.10, 0.10, 0.7], [0.18, 0.10, 0.7]],
            },
            InkStroke {
                id: "t2".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.14, 0.10, 0.7], [0.14, 0.22, 0.7]],
            },
            // 'E'
            InkStroke {
                id: "e1".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.22, 0.10, 0.7], [0.22, 0.22, 0.7]],
            },
            InkStroke {
                id: "e2".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.22, 0.10, 0.7], [0.29, 0.10, 0.7]],
            },
            InkStroke {
                id: "e3".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.22, 0.16, 0.7], [0.28, 0.16, 0.7]],
            },
            InkStroke {
                id: "e4".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.22, 0.22, 0.7], [0.29, 0.22, 0.7]],
            },
            // 'S'
            InkStroke {
                id: "s1".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![
                    [0.40, 0.11, 0.7],
                    [0.37, 0.10, 0.7],
                    [0.33, 0.11, 0.7],
                    [0.33, 0.15, 0.7],
                    [0.37, 0.16, 0.7],
                    [0.40, 0.18, 0.7],
                    [0.40, 0.21, 0.7],
                    [0.37, 0.22, 0.7],
                    [0.33, 0.21, 0.7],
                ],
            },
            // 'T'
            InkStroke {
                id: "t3".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.44, 0.10, 0.7], [0.52, 0.10, 0.7]],
            },
            InkStroke {
                id: "t4".into(),
                tool: "pen".into(),
                color: "ink".into(),
                width_norm: 0.005,
                points: vec![[0.48, 0.10, 0.7], [0.48, 0.22, 0.7]],
            },
            // Highlighter stroke should be ignored by OCR selector
            InkStroke {
                id: "h1".into(),
                tool: "highlighter".into(),
                color: "yellow".into(),
                width_norm: 0.02,
                points: vec![[0.08, 0.16, 0.5], [0.54, 0.16, 0.5]],
            },
        ]
    }

    #[test]
    fn parse_command_template_handles_quotes_and_placeholder() {
        let (prog, args) = parse_command_template(
            r#"python3 "/home/user/my scripts/ink_ocr.py" --img {image} --lang it"#,
            "/tmp/test.png",
        )
        .unwrap();
        assert_eq!(prog, "python3");
        assert_eq!(
            args,
            vec!["/home/user/my scripts/ink_ocr.py", "--img", "/tmp/test.png", "--lang", "it"]
        );

        // When {image} placeholder is omitted, image path is appended as the final argument
        let (prog2, args2) = parse_command_template("rapid-latex-ocr", "/tmp/a.png").unwrap();
        assert_eq!(prog2, "rapid-latex-ocr");
        assert_eq!(args2, vec!["/tmp/a.png"]);
    }

    #[test]
    fn rasterizer_produces_valid_png_and_ignores_highlighter() {
        let strokes = sample_letter_strokes();
        assert_eq!(select_ocr_strokes(&strokes).len(), 9);
        let png_bytes = rasterize_strokes_to_png(&strokes, 0.707)
            .unwrap()
            .expect("png bytes");
        assert!(png_bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));
        assert!(png_bytes.len() > 200);
    }

    #[test]
    fn transcribe_ink_strokes_does_not_panic_and_handles_empty() {
        let empty = transcribe_ink_strokes(&[], 0.707, "it").unwrap();
        assert!(empty.is_empty());

        let strokes = sample_letter_strokes();
        let recognized = std::thread::spawn({
            let strokes = strokes.clone();
            move || transcribe_ink_strokes(&strokes, 0.707, "en").unwrap()
        })
        .join()
        .unwrap();

        // Exercise a second call from another ephemeral thread to verify cached OS/WinRT factories
        let second = std::thread::spawn(move || transcribe_ink_strokes(&strokes, 0.707, "en").unwrap())
            .join()
            .unwrap();
        let _ = second;

        #[cfg(target_os = "macos")]
        {
            let compact = recognized.replace(' ', "").to_ascii_uppercase();
            // Headless macOS CI VMs may lack GPU/ANE acceleration for Vision; verify strictly when
            // running locally or whenever Vision produces output.
            if std::env::var_os("CI").is_none() || !compact.is_empty() {
                assert!(
                    compact.contains("TEST"),
                    "expected Apple Vision to recognize 'TEST', got: {recognized:?}"
                );
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = recognized;
        }
    }
}
