use crate::state::{read_file_range_at, AppState, ViewerFileError};
use http::{header, Request, Response, StatusCode};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64, // inclusive
}

/// Parses an HTTP `Range: bytes=...` header against `total_len`.
/// Returns `Ok(None)` if no valid bytes range is specified, `Err(())` if unsatisfiable.
pub fn parse_byte_range(header_val: &str, total_len: u64) -> Result<Option<ByteRange>, ()> {
    let trimmed = header_val.trim();
    let Some(spec) = trimmed.strip_prefix("bytes=") else {
        return Ok(None);
    };
    // Only handle single range requests (standard for pdf.js range chunking)
    let first_range = spec.split(',').next().unwrap_or("").trim();
    let Some((start_s, end_s)) = first_range.split_once('-') else {
        return Err(());
    };
    if total_len == 0 {
        return Err(());
    }

    if start_s.is_empty() {
        // Suffix byte range: `-500` -> last 500 bytes
        let suffix: u64 = end_s.trim().parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = total_len.saturating_sub(suffix);
        return Ok(Some(ByteRange {
            start,
            end: total_len - 1,
        }));
    }

    let start: u64 = start_s.trim().parse().map_err(|_| ())?;
    if start >= total_len {
        return Err(());
    }
    let end = if end_s.trim().is_empty() {
        total_len - 1
    } else {
        let parsed_end: u64 = end_s.trim().parse().map_err(|_| ())?;
        if parsed_end < start {
            return Err(());
        }
        parsed_end.min(total_len - 1)
    };

    Ok(Some(ByteRange { start, end }))
}

/// Exact allowlist of Tauri WebView window origins allowed to access `papero-doc://`.
fn default_tauri_origin() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "http://tauri.localhost"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "tauri://localhost"
    }
}

/// Resolves and validates the `Origin` header for `papero-doc://` requests.
/// - Trusted Tauri WebView origins (and local Vite dev origin in debug builds) are echoed verbatim.
/// - Requests without an `Origin` header (e.g. same-origin direct `<img>` loads) receive the
///   platform's exact Tauri window origin (never `*`).
/// - Any unrecognized external origin is rejected with `Err(())`.
pub fn resolve_allowed_origin(request: &Request<Vec<u8>>) -> Result<&'static str, ()> {
    let Some(raw) = request.headers().get(header::ORIGIN) else {
        return Ok(default_tauri_origin());
    };
    let Ok(origin) = raw.to_str() else {
        return Err(());
    };
    let trimmed = origin.trim();
    match trimmed {
        "tauri://localhost" => Ok("tauri://localhost"),
        "http://tauri.localhost" => Ok("http://tauri.localhost"),
        "https://tauri.localhost" => Ok("https://tauri.localhost"),
        #[cfg(debug_assertions)]
        "http://localhost:1420" => Ok("http://localhost:1420"),
        #[cfg(debug_assertions)]
        "http://127.0.0.1:1420" => Ok("http://127.0.0.1:1420"),
        _ => Err(()),
    }
}

pub fn handle_papero_doc_request(
    state: Arc<AppState>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let Ok(allowed_origin) = resolve_allowed_origin(&request) else {
        return Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::VARY, "Origin")
            .body(b"origin not allowed".to_vec())
            .unwrap();
    };

    if request.method() == http::Method::OPTIONS {
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
            .header(header::VARY, "Origin")
            .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range, Content-Type")
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "Accept-Ranges, Content-Range, Content-Length",
            )
            .body(Vec::new())
            .unwrap();
    }

    let path = request.uri().path();
    let query = request.uri().query().unwrap_or("");
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();

    match segments.as_slice() {
        ["pdf", file_id_str] => {
            let Ok(file_id) = file_id_str.parse::<i64>() else {
                return error_response(StatusCode::BAD_REQUEST, "invalid file_id", allowed_origin);
            };
            serve_pdf_range(&state, file_id, &request, allowed_origin)
        }
        ["djvu-page", file_id_str, page_ord_str] => {
            let (Ok(file_id), Ok(page_ord)) =
                (file_id_str.parse::<i64>(), page_ord_str.parse::<u32>())
            else {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid djvu page parameters",
                    allowed_origin,
                );
            };
            let dpi = parse_query_u32(query, "dpi").unwrap_or(150);
            serve_djvu_page(&state, file_id, page_ord.max(1), dpi, allowed_origin)
        }
        _ => error_response(
            StatusCode::NOT_FOUND,
            "unknown papero-doc route",
            allowed_origin,
        ),
    }
}

fn serve_pdf_range(
    state: &AppState,
    file_id: i64,
    request: &Request<Vec<u8>>,
    allowed_origin: &'static str,
) -> Response<Vec<u8>> {
    let cached = match state.get_or_open_viewer_file(file_id) {
        Ok(c) => c,
        Err(ViewerFileError::NotFound) => {
            return error_response(StatusCode::NOT_FOUND, "file not found", allowed_origin)
        }
        Err(ViewerFileError::Unreachable) => {
            return error_response(
                StatusCode::NOT_FOUND,
                "source folder unreachable",
                allowed_origin,
            )
        }
        Err(ViewerFileError::Forbidden(msg)) => {
            return error_response(StatusCode::FORBIDDEN, &msg, allowed_origin)
        }
        Err(ViewerFileError::Io(msg)) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, &msg, allowed_origin)
        }
    };

    let total_len = cached.len;

    if let Some(range_val) = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
    {
        match parse_byte_range(range_val, total_len) {
            Ok(Some(mut range)) => {
                // Cap open-ended probes (`Range: bytes=0-`) on large PDFs to 2 MB so the WebView
                // never buffers a 200 MB book into RAM before switching to 64 KB range chunks.
                if range_val.trim_end().ends_with('-') && total_len > 2 * 1024 * 1024 {
                    range.end = (range.start + 2 * 1024 * 1024 - 1).min(total_len - 1);
                }
                let len = (range.end - range.start + 1) as usize;
                let buf = match read_file_range_at(&cached.file, range.start, len) {
                    Ok(b) => b,
                    Err(e) => {
                        return error_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            &e.to_string(),
                            allowed_origin,
                        )
                    }
                };
                return Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_TYPE, "application/pdf")
                    .header(header::ACCEPT_RANGES, "bytes")
                    .header(
                        header::CONTENT_RANGE,
                        format!("bytes {}-{}/{total_len}", range.start, range.end),
                    )
                    .header(header::CONTENT_LENGTH, len.to_string())
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
                    .header(header::VARY, "Origin")
                    .header(
                        header::ACCESS_CONTROL_EXPOSE_HEADERS,
                        "Accept-Ranges, Content-Range, Content-Length",
                    )
                    .body(buf)
                    .unwrap();
            }
            Ok(None) => {}
            Err(()) => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total_len}"))
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
                    .header(header::VARY, "Origin")
                    .body(Vec::new())
                    .unwrap();
            }
        }
    }

    // Full file fallback (still advertises Accept-Ranges: bytes so pdf.js switches to Range requests)
    if request.method() == http::Method::HEAD {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/pdf")
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, total_len.to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
            .header(header::VARY, "Origin")
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "Accept-Ranges, Content-Range, Content-Length",
            )
            .body(Vec::new())
            .unwrap();
    }

    const MAX_UNRANGED_PDF_BYTES: u64 = 256 * 1024 * 1024;
    if total_len > MAX_UNRANGED_PDF_BYTES {
        return error_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "PDF exceeds unranged transfer cap; use HTTP Range requests",
            allowed_origin,
        );
    }

    let full = match read_file_range_at(&cached.file, 0, total_len as usize) {
        Ok(b) => b,
        Err(e) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &e.to_string(),
                allowed_origin,
            )
        }
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/pdf")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, full.len().to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
        .header(header::VARY, "Origin")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "Accept-Ranges, Content-Range, Content-Length",
        )
        .body(full)
        .unwrap()
}

fn serve_djvu_page(
    state: &AppState,
    file_id: i64,
    page_ord: u32,
    dpi: u32,
    allowed_origin: &'static str,
) -> Response<Vec<u8>> {
    let info = match state.get_viewer_stream_info(file_id) {
        Ok(i) => i,
        Err(ViewerFileError::NotFound) => {
            return error_response(StatusCode::NOT_FOUND, "file not found", allowed_origin)
        }
        Err(ViewerFileError::Unreachable) => {
            return error_response(
                StatusCode::NOT_FOUND,
                "source folder unreachable",
                allowed_origin,
            )
        }
        Err(ViewerFileError::Forbidden(msg)) => {
            return error_response(StatusCode::FORBIDDEN, &msg, allowed_origin)
        }
        Err(ViewerFileError::Io(msg)) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, &msg, allowed_origin)
        }
    };

    let ddjvu_bin = state
        .config
        .read()
        .expect("config rwlock poisoned")
        .ddjvu_bin
        .clone();

    match state.djvu_cache.render_page_png(
        &info.abs_path,
        &info.blake3_hash,
        page_ord,
        dpi,
        ddjvu_bin.as_deref(),
    ) {
        Ok(png_bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CONTENT_LENGTH, png_bytes.len().to_string())
            .header(header::CACHE_CONTROL, "max-age=3600")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
            .header(header::VARY, "Origin")
            .body(png_bytes)
            .unwrap(),
        Err(e) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &e.to_string(),
            allowed_origin,
        ),
    }
}

fn parse_query_u32(query: &str, key: &str) -> Option<u32> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return v.parse::<u32>().ok();
            }
        }
    }
    None
}

fn error_response(
    status: StatusCode,
    msg: &str,
    allowed_origin: &'static str,
) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed_origin)
        .header(header::VARY, "Origin")
        .body(msg.as_bytes().to_vec())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_byte_ranges_accurately() {
        assert_eq!(
            parse_byte_range("bytes=0-1023", 5000),
            Ok(Some(ByteRange { start: 0, end: 1023 }))
        );
        assert_eq!(
            parse_byte_range("bytes=4500-99999", 5000),
            Ok(Some(ByteRange { start: 4500, end: 4999 }))
        );
        assert_eq!(
            parse_byte_range("bytes=100-", 5000),
            Ok(Some(ByteRange { start: 100, end: 4999 }))
        );
        assert_eq!(
            parse_byte_range("bytes=-500", 5000),
            Ok(Some(ByteRange { start: 4500, end: 4999 }))
        );
        assert_eq!(parse_byte_range("bytes=6000-7000", 5000), Err(()));
        assert_eq!(parse_byte_range("bytes=300-100", 5000), Err(()));
    }

    #[test]
    fn serves_206_partial_content_for_pdf_range_requests() {
        use papero_core::config::AppPaths;
        use papero_core::db::repos::docs::{
            create_heuristic_document, insert_file_record, NewFileRecord,
        };
        use papero_core::db::repos::roots::{insert_source_root, NewSourceRoot};
        use papero_core::fs::roots::new_root_id;

        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let lib_dir = tmp.path().join("lib");
        std::fs::create_dir_all(&lib_dir).unwrap();

        let pdf_file = lib_dir.join("big.pdf");
        let payload: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&pdf_file, &payload).unwrap();

        let state = Arc::new(AppState::from_paths_without_logging(AppPaths::from_data_dir(data_dir)).unwrap());
        let root_id = new_root_id();
        let file_id = {
            let w = state.db.writer();
            insert_source_root(
                &w,
                &NewSourceRoot {
                    id: root_id.clone(),
                    label: "Lib".into(),
                    root_path: lib_dir.to_string_lossy().into_owned(),
                    is_network_or_cloud: false,
                },
            )
            .unwrap();
            let doc_id = create_heuristic_document(&w, "Big Book").unwrap();
            insert_file_record(
                &w,
                &NewFileRecord {
                    document_id: doc_id,
                    root_id: &root_id,
                    rel_path: "big.pdf",
                    format: "pdf",
                    size_bytes: payload.len() as u64,
                    mtime_ns: 0,
                    blake3_hash: "abc",
                    index_state: "ready",
                },
            )
            .unwrap()
        };

        let req = Request::builder()
            .method(http::Method::GET)
            .uri(format!("papero-doc://localhost/pdf/{file_id}"))
            .header(header::ORIGIN, "tauri://localhost")
            .header(header::RANGE, "bytes=100-199")
            .body(Vec::new())
            .unwrap();

        let resp = handle_papero_doc_request(Arc::clone(&state), req);
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            resp.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap()
                .to_str()
                .unwrap(),
            "tauri://localhost"
        );
        assert_eq!(
            resp.headers().get(header::CONTENT_RANGE).unwrap().to_str().unwrap(),
            "bytes 100-199/4096"
        );
        assert_eq!(resp.body(), &payload[100..200]);

        // Windows WebView2 origin is echoed verbatim (never wildcard `*`)
        let win_req = Request::builder()
            .method(http::Method::OPTIONS)
            .uri(format!("http://papero-doc.localhost/pdf/{file_id}"))
            .header(header::ORIGIN, "http://tauri.localhost")
            .body(Vec::new())
            .unwrap();
        let win_resp = handle_papero_doc_request(Arc::clone(&state), win_req);
        assert_eq!(win_resp.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            win_resp
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap()
                .to_str()
                .unwrap(),
            "http://tauri.localhost"
        );

        // Untrusted external origin is rejected with 403 and no CORS allow header
        let evil_req = Request::builder()
            .method(http::Method::GET)
            .uri(format!("papero-doc://localhost/pdf/{file_id}"))
            .header(header::ORIGIN, "https://evil.example")
            .body(Vec::new())
            .unwrap();
        let evil_resp = handle_papero_doc_request(Arc::clone(&state), evil_req);
        assert_eq!(evil_resp.status(), StatusCode::FORBIDDEN);
        assert!(evil_resp
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
    }
}
