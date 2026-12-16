use super::merge::load_locked_fields;
use super::{GuidedSearchHints, MetadataLookupScope};
use crate::config::AppConfig;
use crate::db::Database;
use crate::error::Result;
use crate::extract::djvu::extract_djvu_front_matter;
use crate::extract::pdf::extract_pdf_front_matter;
use crate::fs::roots::resolve_rel_path;
use crate::metadata::extract::{
    extract_identifiers_and_heuristics_with_front_pages, extract_isbn_from_filename_stem,
    extract_prose_core_title, looks_like_garbage_title, strip_inline_markup_tags,
};
use crate::metadata::models::{normalize_doi, normalize_mr_digits, ExtractedIdentifiers};
use crate::text_norm::normalize_math_text;
use rusqlite::{params, OptionalExtension};
use std::collections::HashSet;

pub(super) struct DocIdRow {
    title: String,
    first_author: String,
    year: Option<i64>,
    doi: Option<String>,
    arxiv_id: Option<String>,
    arxiv_ver: Option<String>,
    mr_num: Option<String>,
    zbl_num: Option<String>,
    isbn: Option<String>,
    work_type: String,
    metadata_source: Option<String>,
    file_format: Option<String>,
    root_path: Option<String>,
    rel_path: Option<String>,
    file_available: bool,
    page_count: u32,
}

pub(super) struct GatheredDocContext {
    pub(super) ids: ExtractedIdentifiers,
    pub(super) db_title: Option<String>,
    pub(super) verify_text: Option<String>,
    pub(super) is_guided: bool,
    pub(super) locked_title: bool,
    pub(super) locked_authors: bool,
    pub(super) strict_author_filter: bool,
    pub(super) locked_year: bool,
    pub(super) locked_book: bool,
    pub(super) page_count: u32,
    pub(super) isbn_from_filename: bool,
}

pub(super) fn build_guided_context_from_hints(
    db: &Database,
    document_id: i64,
    hints: GuidedSearchHints,
) -> Result<GatheredDocContext> {
    let conn = db.reader();
    let locked = load_locked_fields(&conn, document_id)?;
    let (db_work_type, page_count, rel_path): (String, u32, Option<String>) = conn
        .query_row(
            "SELECT d.work_type,
                    COALESCE((SELECT MAX(f.page_count) FROM files f WHERE f.document_id = d.id), 0),
                    (SELECT f.rel_path FROM files f WHERE f.document_id = d.id ORDER BY f.is_available DESC, f.id ASC LIMIT 1)
             FROM documents d WHERE d.id = ?1",
            params![document_id],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u32, r.get(2)?)),
        )
        .optional()?
        .unwrap_or_else(|| ("article".to_string(), 0, None));

    let effective_work_type = hints.work_type.as_deref().unwrap_or(db_work_type.as_str());
    let looks_like_book = effective_work_type == "book" || page_count >= 80;
    let locked_book = locked.contains("work_type") && effective_work_type == "book";

    let explicit_isbn = hints
        .isbn
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let (effective_isbn, isbn_from_filename) = if explicit_isbn.is_some() {
        (explicit_isbn, false)
    } else if looks_like_book {
        let fn_isbn = rel_path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_stem())
            .and_then(|s| s.to_str())
            .and_then(extract_isbn_from_filename_stem);
        let from_fn = fn_isbn.is_some();
        (fn_isbn, from_fn)
    } else {
        (None, false)
    };

    let clean_title = hints
        .title
        .as_deref()
        .map(strip_inline_markup_tags)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let guided_alt_titles: Vec<String> = clean_title
        .as_deref()
        .and_then(extract_prose_core_title)
        .into_iter()
        .collect();

    let formatted_authors: Vec<String> = hints
        .authors
        .iter()
        .map(|a| {
            let fam = a.family_name.trim();
            let giv = a.given_name.trim();
            if fam.is_empty() && giv.is_empty() {
                String::new()
            } else if giv.is_empty() {
                fam.to_string()
            } else if fam.is_empty() {
                giv.to_string()
            } else {
                format!("{fam}, {giv}")
            }
        })
        .filter(|s| !s.is_empty())
        .collect();
    let first_author = formatted_authors.first().cloned();

    let locked_title_flag = locked.contains("title");
    let locked_authors_flag = locked.contains("authors");
    let locked_year_flag = locked.contains("year");

    Ok(GatheredDocContext {
        ids: ExtractedIdentifiers {
            doi: hints.doi.as_deref().and_then(normalize_doi),
            pii: None,
            arxiv_id: hints.arxiv_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned),
            arxiv_version: None,
            isbn: effective_isbn,
            mr_number: hints.mr_number.as_deref().and_then(normalize_mr_digits),
            zbl_number: hints.zbl_number.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned),
            heuristic_title: clean_title.clone(),
            alt_heuristic_titles: guided_alt_titles,
            heuristic_first_author: first_author,
            heuristic_authors: formatted_authors,
            heuristic_year: hints.year,
            filename_keywords: Vec::new(),
            looks_like_book,
            is_user_query: !locked_title_flag,
        },
        db_title: clean_title,
        verify_text: None,
        is_guided: true,
        locked_title: locked_title_flag,
        locked_authors: locked_authors_flag,
        strict_author_filter: hints.strict_author_filter || locked_authors_flag,
        locked_year: locked_year_flag,
        locked_book,
        page_count,
        isbn_from_filename,
    })
}

struct DocDbSnapshot {
    locked: HashSet<String>,
    locked_title_flag: bool,
    locked_authors_flag: bool,
    locked_year_flag: bool,
    stripped_title: String,
    db_title: Option<String>,
    db_authors: Vec<String>,
    year: Option<i64>,
    doi: Option<String>,
    arxiv_id: Option<String>,
    arxiv_ver: Option<String>,
    mr_num: Option<String>,
    zbl_num: Option<String>,
    isbn: Option<String>,
    work_type: String,
    metadata_source: Option<String>,
    file_format: Option<String>,
    root_path: Option<String>,
    rel_path: Option<String>,
    file_available: bool,
    page_count: u32,
    db_first_pages: Vec<String>,
    db_last_page: Option<String>,
}

enum DocContextPrep {
    Guided(Box<GatheredDocContext>),
    NeedsFinalize(Box<DocDbSnapshot>),
}

#[cfg(test)]
pub(super) fn gather_document_identifiers(
    db: &Database,
    config: &AppConfig,
    document_id: i64,
) -> Result<ExtractedIdentifiers> {
    Ok(gather_document_context(db, config, document_id)?.ids)
}

#[cfg(test)]
pub(super) fn gather_document_context(
    db: &Database,
    config: &AppConfig,
    document_id: i64,
) -> Result<GatheredDocContext> {
    match prepare_doc_context(db, document_id)? {
        DocContextPrep::Guided(ctx) => Ok(*ctx),
        DocContextPrep::NeedsFinalize(snap) => {
            let fm = if snap.file_available {
                match (
                    snap.file_format.as_deref(),
                    snap.root_path.as_deref(),
                    snap.rel_path.as_deref(),
                ) {
                    (Some(fmt), Some(rp), Some(rel)) => extract_front_matter_blocking(
                        fmt,
                        rp,
                        rel,
                        config.pdfium_lib_path.as_deref(),
                        config.djvused_bin.as_deref(),
                    ),
                    _ => None,
                }
            } else {
                None
            };
            Ok(finalize_doc_context(*snap, fm))
        }
    }
}

pub(super) async fn gather_document_context_async(
    db: &Database,
    config: &AppConfig,
    document_id: i64,
    scope: MetadataLookupScope,
) -> Result<GatheredDocContext> {
    let prep = prepare_doc_context(db, document_id)?;
    let snap = match prep {
        DocContextPrep::Guided(ctx) => return Ok(*ctx),
        DocContextPrep::NeedsFinalize(s) => s,
    };

    // Never run synchronous PDFium / `djvused` subprocesses on Tokio's async worker threads!
    // Also skip re-spawning external `djvused` processes in bulk mode when DjVu front pages are already in SQLite.
    let skip_djvu_reextract = scope == MetadataLookupScope::BulkBackgroundScan
        && snap.file_format.as_deref() == Some("djvu")
        && !snap.db_first_pages.is_empty();

    let front_matter = if snap.file_available && !skip_djvu_reextract {
        match (
            snap.file_format.clone(),
            snap.root_path.clone(),
            snap.rel_path.clone(),
        ) {
            (Some(fmt), Some(rp), Some(rel)) => {
                let pdfium_lib = config.pdfium_lib_path.clone();
                let djvused_bin = config.djvused_bin.clone();
                tokio::task::spawn_blocking(move || {
                    extract_front_matter_blocking(
                        &fmt,
                        &rp,
                        &rel,
                        pdfium_lib.as_deref(),
                        djvused_bin.as_deref(),
                    )
                })
                .await
                .ok()
                .flatten()
            }
            _ => None,
        }
    } else {
        None
    };

    Ok(finalize_doc_context(*snap, front_matter))
}

fn extract_front_matter_blocking(
    fmt: &str,
    rp: &str,
    rel: &str,
    pdfium_lib: Option<&std::path::Path>,
    djvused_bin: Option<&str>,
) -> Option<crate::extract::types::ExtractedDocument> {
    let abs = resolve_rel_path(std::path::Path::new(rp), rel).ok()?;
    if !abs.exists() {
        return None;
    }
    match fmt {
        "pdf" => extract_pdf_front_matter(&abs, pdfium_lib).ok(),
        "djvu" => extract_djvu_front_matter(&abs, djvused_bin).ok(),
        _ => None,
    }
}

fn prepare_doc_context(db: &Database, document_id: i64) -> Result<DocContextPrep> {
    let conn = db.reader();
    let locked = load_locked_fields(&conn, document_id)?;
    let DocIdRow {
        title,
        first_author,
        year,
        doi,
        arxiv_id,
        arxiv_ver,
        mr_num,
        zbl_num,
        isbn,
        work_type,
        metadata_source,
        file_format,
        root_path,
        rel_path,
        file_available,
        page_count,
    } = conn.query_row(
        "SELECT d.title, d.authors_norm_summary, d.year, d.doi, d.arxiv_id, d.arxiv_version,
                d.mr_number, d.zbl_number, d.isbn, d.work_type, d.metadata_source,
                (SELECT f.format FROM files f WHERE f.document_id = d.id ORDER BY f.is_available DESC, f.id ASC LIMIT 1),
                (SELECT sr.root_path FROM files f JOIN source_roots sr ON sr.id = f.root_id WHERE f.document_id = d.id ORDER BY f.is_available DESC, f.id ASC LIMIT 1),
                (SELECT f.rel_path FROM files f WHERE f.document_id = d.id ORDER BY f.is_available DESC, f.id ASC LIMIT 1),
                COALESCE((SELECT f.is_available FROM files f WHERE f.document_id = d.id ORDER BY f.is_available DESC, f.id ASC LIMIT 1), 0),
                COALESCE((SELECT MAX(f.page_count) FROM files f WHERE f.document_id = d.id), 0)
         FROM documents d WHERE d.id = ?1",
        params![document_id],
        |r| {
            Ok(DocIdRow {
                title: r.get(0)?,
                first_author: r.get(1)?,
                year: r.get(2)?,
                doi: r.get(3)?,
                arxiv_id: r.get(4)?,
                arxiv_ver: r.get(5)?,
                mr_num: r.get(6)?,
                zbl_num: r.get(7)?,
                isbn: r.get(8)?,
                work_type: r.get(9)?,
                metadata_source: r.get(10)?,
                file_format: r.get(11)?,
                root_path: r.get(12)?,
                rel_path: r.get(13)?,
                file_available: r.get::<_, i64>(14)? != 0,
                page_count: r.get::<_, i64>(15)? as u32,
            })
        },
    )?;

    let mut db_authors: Vec<String> = {
        let mut a_stmt = conn.prepare(
            "SELECT family_name, given_name
             FROM document_authors
             WHERE document_id = ?1 AND role = 'author'
             ORDER BY position ASC",
        )?;
        let rows = a_stmt.query_map(params![document_id], |r| {
            let fam: String = r.get(0)?;
            let giv: String = r.get(1)?;
            let fam_t = fam.trim();
            let giv_t = giv.trim();
            if fam_t.is_empty() && giv_t.is_empty() {
                Ok(String::new())
            } else if giv_t.is_empty() {
                Ok(fam_t.to_string())
            } else if fam_t.is_empty() {
                Ok(giv_t.to_string())
            } else {
                Ok(format!("{fam_t}, {giv_t}"))
            }
        })?;
        rows.filter_map(std::result::Result::ok)
            .filter(|s| !s.is_empty())
            .collect()
    };
    if db_authors.is_empty() && !first_author.trim().is_empty() {
        if let Some(first_part) = first_author.split(';').next().map(str::trim).filter(|s| !s.is_empty()) {
            db_authors.push(first_part.to_string());
        }
    }

    let stripped_title = strip_inline_markup_tags(&title);
    let db_title = (!stripped_title.trim().is_empty() && !looks_like_garbage_title(&stripped_title))
        .then_some(stripped_title.clone());
    let locked_title_flag = locked.contains("title");
    let locked_authors_flag = locked.contains("authors");
    let locked_year_flag = locked.contains("year");
    let has_locked_anchor = locked.iter().any(|f| {
        matches!(
            f.as_str(),
            "title" | "authors" | "doi" | "arxiv_id" | "mr_number" | "zbl_number" | "isbn"
        )
    });

    // Guided lookup mode: when the user explicitly locked any identifying field (e.g. Title and/or Authors),
    // search strictly using the user's locked fields and ignore noisy PDF headers/filenames/unlocked stale IDs.
    if has_locked_anchor {
        let locked_authors = if locked_authors_flag {
            db_authors
        } else {
            Vec::new()
        };
        let locked_first_author = locked_authors.first().cloned();
        let locked_title = if locked_title_flag && !stripped_title.trim().is_empty() {
            Some(stripped_title)
        } else {
            None
        };
        let looks_like_book = if locked.contains("work_type") {
            work_type == "book"
        } else {
            work_type == "book" || page_count >= 80
        };
        let locked_book = locked.contains("work_type") && work_type == "book";
        let (effective_isbn, isbn_from_filename) = if locked.contains("isbn") {
            (isbn, false)
        } else if looks_like_book {
            let fn_isbn = rel_path
                .as_deref()
                .and_then(|p| std::path::Path::new(p).file_stem())
                .and_then(|s| s.to_str())
                .and_then(extract_isbn_from_filename_stem);
            let from_fn = fn_isbn.is_some();
            (fn_isbn, from_fn)
        } else {
            (None, false)
        };
        let guided_alt_titles = locked_title
            .as_deref()
            .and_then(extract_prose_core_title)
            .into_iter()
            .collect();
        return Ok(DocContextPrep::Guided(Box::new(GatheredDocContext {
            ids: ExtractedIdentifiers {
                doi: if locked.contains("doi") {
                    doi.as_deref().and_then(normalize_doi)
                } else {
                    None
                },
                pii: None,
                arxiv_id: if locked.contains("arxiv_id") {
                    arxiv_id
                } else {
                    None
                },
                arxiv_version: if locked.contains("arxiv_id") {
                    arxiv_ver
                } else {
                    None
                },
                isbn: effective_isbn,
                mr_number: if locked.contains("mr_number") {
                    mr_num.as_deref().and_then(normalize_mr_digits)
                } else {
                    None
                },
                zbl_number: if locked.contains("zbl_number") {
                    zbl_num
                } else {
                    None
                },
                heuristic_title: locked_title,
                alt_heuristic_titles: guided_alt_titles,
                heuristic_first_author: locked_first_author,
                heuristic_authors: locked_authors,
                heuristic_year: if locked_year_flag { year } else { None },
                filename_keywords: Vec::new(),
                looks_like_book,
                is_user_query: !locked_title_flag,
            },
            db_title,
            verify_text: None,
            is_guided: true,
            locked_title: locked_title_flag,
            locked_authors: locked_authors_flag,
            strict_author_filter: locked_authors_flag,
            locked_year: locked_year_flag,
            locked_book,
            page_count,
            isbn_from_filename,
        })));
    }

    let max_ord: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(page_ord), 0) FROM passages WHERE document_id = ?1",
            params![document_id],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let mut stmt = conn.prepare(
        "SELECT page_ord, text_content FROM passages
         WHERE document_id = ?1 AND (page_ord <= 6 OR page_ord = ?2)
         ORDER BY page_ord ASC, chunk_index ASC",
    )?;
    let rows = stmt.query_map(params![document_id, max_ord], |r| {
        Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?))
    })?;

    let mut db_first_pages: Vec<String> = Vec::new();
    let mut db_last_page: Option<String> = None;
    for (ord, txt) in rows.filter_map(std::result::Result::ok) {
        if ord <= 6 {
            db_first_pages.push(txt);
        } else {
            db_last_page = Some(txt);
        }
    }
    drop(stmt);
    drop(conn);

    Ok(DocContextPrep::NeedsFinalize(Box::new(DocDbSnapshot {
        locked,
        locked_title_flag,
        locked_authors_flag,
        locked_year_flag,
        stripped_title,
        db_title,
        db_authors,
        year,
        doi,
        arxiv_id,
        arxiv_ver,
        mr_num,
        zbl_num,
        isbn,
        work_type,
        metadata_source,
        file_format,
        root_path,
        rel_path,
        file_available,
        page_count,
        db_first_pages,
        db_last_page,
    })))
}

fn finalize_doc_context(
    snap: DocDbSnapshot,
    front_matter: Option<crate::extract::types::ExtractedDocument>,
) -> GatheredDocContext {
    let DocDbSnapshot {
        locked,
        locked_title_flag,
        locked_authors_flag,
        locked_year_flag,
        stripped_title,
        db_title,
        db_authors,
        year,
        doi,
        arxiv_id,
        arxiv_ver,
        mr_num,
        zbl_num,
        isbn,
        work_type,
        metadata_source,
        file_format: _,
        root_path: _,
        rel_path,
        file_available: _,
        page_count,
        db_first_pages,
        db_last_page,
    } = snap;

    let fm_has_text = front_matter.as_ref().is_some_and(|fm| {
        fm.has_text_layer && fm.pages.iter().any(|p| !p.raw_text.trim().is_empty())
    });

    let fm_first_pages: Vec<&str> = if fm_has_text {
        front_matter
            .as_ref()
            .map(|fm| {
                fm.pages
                    .iter()
                    .filter(|p| p.page_ord <= 6)
                    .map(|p| p.raw_text.as_str())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let fm_last_page: Option<&str> = if fm_has_text {
        front_matter.as_ref().and_then(|fm| {
            fm.pages
                .iter()
                .find(|p| p.page_ord > 6)
                .map(|p| p.raw_text.as_str())
        })
    } else {
        None
    };

    let db_first_refs: Vec<&str> = db_first_pages.iter().map(String::as_str).collect();
    let effective_first_pages: &[&str] = if !fm_first_pages.is_empty() {
        &fm_first_pages
    } else {
        &db_first_refs
    };
    let effective_last_page = fm_last_page.or(db_last_page.as_deref());
    let effective_page_count = front_matter
        .as_ref()
        .map(|fm| fm.page_count.max(page_count))
        .unwrap_or(page_count);
    let page1_layout = front_matter
        .as_ref()
        .and_then(|fm| fm.pages.iter().find(|p| p.page_ord == 1 && !p.spans.is_empty()));
    let page2_layout = front_matter
        .as_ref()
        .and_then(|fm| fm.pages.iter().find(|p| p.page_ord == 2 && !p.spans.is_empty()));

    let is_heuristic = metadata_source.as_deref().unwrap_or("heuristic") == "heuristic";

    // Only pass DB title/author as authoritative when confirmed/locked; otherwise use actual PDF/DjVu header fields
    let doc_title_hint = if (!is_heuristic || locked_title_flag)
        && !stripped_title.trim().is_empty()
        && !looks_like_garbage_title(&stripped_title)
    {
        Some(stripped_title.as_str())
    } else {
        front_matter
            .as_ref()
            .and_then(|fm| fm.doc_title.as_deref())
    };

    let structured_first_author = db_authors.first().map(String::as_str).unwrap_or("");
    let doc_author_hint = if (!is_heuristic || locked_authors_flag)
        && !structured_first_author.is_empty()
    {
        Some(structured_first_author)
    } else {
        front_matter
            .as_ref()
            .and_then(|fm| fm.doc_author.as_deref())
    };

    let filename_stem = rel_path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_stem())
        .and_then(|s| s.to_str());

    let mut extracted = extract_identifiers_and_heuristics_with_front_pages(
        front_matter.as_ref().and_then(|fm| fm.xmp_xml.as_deref()),
        doc_title_hint,
        doc_author_hint,
        effective_first_pages,
        effective_last_page,
        effective_page_count,
        filename_stem,
        page1_layout,
        page2_layout,
    );

    // Last-resort fallback when PDF/DjVu front matter and filename yielded no usable title
    if extracted.heuristic_title.is_none()
        && !stripped_title.trim().is_empty()
        && !looks_like_garbage_title(&stripped_title)
    {
        extracted.heuristic_title = Some(stripped_title.clone());
    }

    let has_extracted_pages = !effective_first_pages.is_empty() || fm_has_text;

    // Preserve DB identifiers when already confirmed/manual OR when row is synthetic/textless;
    // when re-scanning a heuristic PDF with text pages, trust fresh page-1/2 extraction so old
    // broken/bibliography DOIs get healed instead of sticking forever.
    if !is_heuristic || locked.contains("doi") || !has_extracted_pages {
        if let Some(norm_d) = doi.as_deref().and_then(normalize_doi) {
            extracted.doi = Some(norm_d);
        }
    }
    if (!is_heuristic || locked.contains("arxiv_id") || !has_extracted_pages) && arxiv_id.is_some() {
        extracted.arxiv_id = arxiv_id;
        extracted.arxiv_version = arxiv_ver;
    }
    if !is_heuristic || locked.contains("mr_number") || !has_extracted_pages {
        if let Some(norm_mr) = mr_num.as_deref().and_then(normalize_mr_digits) {
            extracted.mr_number = Some(norm_mr);
        }
    }
    if (!is_heuristic || locked.contains("zbl_number") || !has_extracted_pages) && zbl_num.is_some()
    {
        extracted.zbl_number = zbl_num;
    }
    if (!is_heuristic || locked.contains("isbn") || !has_extracted_pages) && isbn.is_some() {
        extracted.isbn = isbn;
    }
    if ((!is_heuristic || locked_year_flag) && year.is_some())
        || (extracted.heuristic_year.is_none()
            && filename_stem.is_none()
            && effective_first_pages.is_empty())
    {
        extracted.heuristic_year = year;
    }
    if work_type == "book" {
        extracted.looks_like_book = true;
    }

    // Build normalized pages 1-4 verification text (covering repository cover / series half-title + pages 1-4)
    let mut verify_raw = String::new();
    if !fm_first_pages.is_empty() {
        for p in fm_first_pages.iter().take(4) {
            verify_raw.push_str(p);
            verify_raw.push('\n');
        }
    } else {
        for p in db_first_pages.iter() {
            verify_raw.push_str(p);
            verify_raw.push('\n');
        }
    }
    if let Some(stem) = filename_stem {
        verify_raw.push(' ');
        verify_raw.push_str(stem);
    }
    let verify_norm = normalize_math_text(&verify_raw);
    let alpha_count = verify_norm
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .count();
    let verify_text = (alpha_count >= 60).then_some(verify_norm);

    GatheredDocContext {
        ids: extracted,
        db_title,
        verify_text,
        is_guided: false,
        locked_title: locked_title_flag,
        locked_authors: locked_authors_flag,
        strict_author_filter: locked_authors_flag,
        locked_year: locked_year_flag,
        locked_book: locked.contains("work_type") && work_type == "book",
        page_count: effective_page_count,
        isbn_from_filename: false,
    }
}
