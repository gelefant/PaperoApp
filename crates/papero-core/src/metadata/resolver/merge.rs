use super::batch::clear_metadata_jobs_for_doc;
use super::search::{clean_opt, split_heuristic_author};
use super::GuidedSearchHints;
use crate::db::repos::archive::archive_if_manual;
use crate::db::Database;
use crate::error::{CoreError, Result};
use crate::metadata::extract::{looks_like_garbage_title, strip_inline_markup_tags};
use crate::metadata::journal_abbrev::{
    is_preprint_or_generic_venue, looks_abbreviated_journal, lookup_curated_journal_abbrev,
    normalize_record_journals_locally, resolve_local_journal_abbrev,
};
use crate::metadata::models::{
    normalize_doi, normalize_mr_digits, normalize_pages, BibliographicAuthor, BibliographicRecord,
    CandidateRow, DocumentMetadataView, ExtractedIdentifiers, WorkType,
};
use crate::text_norm::normalize_math_text;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub fn is_document_metadata_verified(conn: &Connection, document_id: i64) -> Result<bool> {
    let flag: i64 = conn.query_row(
        "SELECT COALESCE(metadata_verified, 0) FROM documents WHERE id = ?1",
        params![document_id],
        |r| r.get(0),
    )?;
    Ok(flag != 0)
}

/// Applies local extracted identifiers/heuristics (always respecting `manual_locked_fields`
/// and never modifying documents whose metadata has been confirmed/verified)
/// without making any network requests.
pub fn apply_extracted_identifiers_to_doc(
    conn: &Connection,
    document_id: i64,
    ids: &ExtractedIdentifiers,
    work_type_hint: Option<WorkType>,
) -> Result<()> {
    let (cur_source, cur_title, verified): (Option<String>, String, i64) = conn.query_row(
        "SELECT metadata_source, title, COALESCE(metadata_verified, 0) FROM documents WHERE id = ?1",
        params![document_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if verified != 0 {
        return Ok(());
    }

    let locked = load_locked_fields(conn, document_id)?;
    let now = chrono::Utc::now().timestamp();

    let is_heuristic_doc = cur_source.as_deref().unwrap_or("heuristic") == "heuristic";
    let can_update_heuristic_title = is_heuristic_doc && !locked.contains("title");
    let new_title = if can_update_heuristic_title {
        ids.heuristic_title
            .as_deref()
            .filter(|s| s.len() >= 4)
            .unwrap_or(&cur_title)
            .to_string()
    } else {
        cur_title
    };
    let new_title_norm = normalize_math_text(&new_title);
    let wt = work_type_hint
        .unwrap_or(if ids.looks_like_book { WorkType::Book } else { WorkType::Article })
        .as_str();

    conn.execute(
        "UPDATE documents SET
            work_type = CASE WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' AND ?2 = 0 THEN ?3 ELSE work_type END,
            title = ?4,
            title_norm = ?5,
            doi = CASE
                WHEN ?6 != 0 THEN doi
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN ?7
                ELSE COALESCE(doi, ?7)
            END,
            arxiv_id = CASE
                WHEN ?8 != 0 THEN arxiv_id
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN ?9
                ELSE COALESCE(arxiv_id, ?9)
            END,
            arxiv_version = CASE
                WHEN ?8 != 0 THEN arxiv_version
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN ?10
                ELSE COALESCE(arxiv_version, ?10)
            END,
            isbn = CASE
                WHEN ?11 != 0 THEN isbn
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN ?12
                ELSE COALESCE(isbn, ?12)
            END,
            mr_number = CASE
                WHEN ?13 != 0 THEN mr_number
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN ?14
                ELSE COALESCE(mr_number, ?14)
            END,
            zbl_number = CASE
                WHEN ?15 != 0 THEN zbl_number
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN ?16
                ELSE COALESCE(zbl_number, ?16)
            END,
            year = CASE
                WHEN ?17 != 0 THEN year
                WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN COALESCE(?18, year)
                ELSE COALESCE(year, ?18)
            END,
            updated_at = ?19
         WHERE id = ?1",
        params![
            document_id,
            locked.contains("work_type") as i64,
            wt,
            new_title,
            new_title_norm,
            locked.contains("doi") as i64,
            ids.doi,
            locked.contains("arxiv_id") as i64,
            ids.arxiv_id,
            ids.arxiv_version,
            locked.contains("isbn") as i64,
            ids.isbn,
            locked.contains("mr_number") as i64,
            ids.mr_number,
            locked.contains("zbl_number") as i64,
            ids.zbl_number,
            locked.contains("year") as i64,
            ids.heuristic_year,
            now
        ],
    )?;

    if !locked.contains("authors") {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM document_authors WHERE document_id = ?1",
            params![document_id],
            |r| r.get(0),
        )?;
        let mut author_list: Vec<&str> = ids
            .heuristic_authors
            .iter()
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .collect();
        if author_list.is_empty() {
            if let Some(au) = ids
                .heuristic_first_author
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                author_list.push(au);
            }
        }
        if !author_list.is_empty() && (count == 0 || is_heuristic_doc) {
            conn.execute(
                "DELETE FROM document_authors WHERE document_id = ?1",
                params![document_id],
            )?;
            let mut summary_parts = Vec::with_capacity(author_list.len());
            for (pos, raw_au) in author_list.iter().enumerate() {
                let parsed = split_heuristic_author(raw_au);
                let norm = normalize_math_text(&format!("{} {}", parsed.given_name, parsed.family_name));
                if !norm.is_empty() {
                    summary_parts.push(norm.clone());
                }
                conn.execute(
                    "INSERT INTO document_authors (document_id, position, family_name, given_name, name_norm, role)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'author')",
                    params![document_id, pos as i64, parsed.family_name, parsed.given_name, norm],
                )?;
            }
            let summary = summary_parts.join("; ");
            conn.execute(
                "UPDATE documents SET authors_norm_summary = ?1 WHERE id = ?2",
                params![summary, document_id],
            )?;
        }
    }

    Ok(())
}

pub(super) fn load_locked_fields(conn: &Connection, document_id: i64) -> Result<HashSet<String>> {
    let raw: String = conn
        .query_row(
            "SELECT manual_locked_fields FROM documents WHERE id = ?1",
            params![document_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| "[]".to_string());
    let vec: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
    Ok(vec.into_iter().collect())
}

/// Applies a fetched `BibliographicRecord` to `documents` while NEVER overwriting any field
/// listed in `manual_locked_fields` or any document whose metadata has been confirmed (`metadata_verified != 0`)
/// (unless `ignore_locks` is true).
pub fn apply_record_respecting_locks(
    conn: &Connection,
    document_id: i64,
    rec: &BibliographicRecord,
    ignore_locks: bool,
) -> Result<()> {
    if !ignore_locks && is_document_metadata_verified(conn, document_id)? {
        return Ok(());
    }
    let locked = if ignore_locks {
        HashSet::new()
    } else {
        load_locked_fields(conn, document_id)?
    };
    let now = chrono::Utc::now().timestamp();

    let tx = conn.unchecked_transaction()?;

    let has_bibtex_field_lock = !ignore_locks
        && locked.iter().any(|f| {
            matches!(
                f.as_str(),
                "work_type"
                    | "title"
                    | "authors"
                    | "year"
                    | "journal_abbrev"
                    | "journal_full"
                    | "booktitle"
                    | "series"
                    | "volume"
                    | "issue_number"
                    | "pages"
                    | "edition"
                    | "publisher"
                    | "address"
                    | "isbn"
                    | "issn"
                    | "doi"
                    | "mr_number"
                    | "mr_reviewer"
                    | "msc_primary"
                    | "msc_secondary"
                    | "url"
            )
        });
    let effective_raw_bibtex = if has_bibtex_field_lock {
        None
    } else {
        rec.raw_mrlookup_bibtex.as_deref()
    };

    // Update scalar fields respecting per-field locks; unlocked fields reflect the newly matched record
    // directly so stale values from a previously misidentified paper never persist.
    let current_work_type: String = tx
        .query_row(
            "SELECT work_type FROM documents WHERE id = ?1",
            params![document_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| "article".to_string());
    let strip_journal_for_book = (!ignore_locks
        && locked.contains("work_type")
        && current_work_type == "book")
        || rec.work_type == WorkType::Book;
    let effective_journal_abbrev = if strip_journal_for_book {
        None
    } else {
        rec.journal_abbrev.as_deref()
    };
    let effective_journal_full = if strip_journal_for_book {
        None
    } else {
        rec.journal_full.as_deref()
    };
    let effective_issue_number = if strip_journal_for_book {
        None
    } else {
        rec.issue_number.as_deref()
    };
    let effective_issn = if strip_journal_for_book {
        None
    } else {
        rec.issn.as_deref()
    };

    let title_norm = normalize_math_text(&rec.title);
    let pages_norm = rec.pages.as_deref().map(normalize_pages);
    let doi_norm = rec.doi.as_deref().and_then(normalize_doi);
    let mr_norm = rec.mr_number.as_deref().and_then(normalize_mr_digits);

    tx.execute(
        "UPDATE documents SET
            work_type = CASE WHEN ?2 = 0 THEN ?3 ELSE work_type END,
            title = CASE WHEN ?4 = 0 AND ?5 != '' THEN ?5 ELSE title END,
            title_norm = CASE WHEN ?4 = 0 AND ?5 != '' THEN ?6 ELSE title_norm END,
            journal_abbrev = CASE WHEN ?7 = 0 THEN ?8 ELSE journal_abbrev END,
            journal_full = CASE WHEN ?9 = 0 THEN ?10 ELSE journal_full END,
            booktitle = CASE WHEN ?11 = 0 THEN ?12 ELSE booktitle END,
            series = CASE WHEN ?13 = 0 THEN ?14 ELSE series END,
            volume = CASE WHEN ?15 = 0 THEN ?16 ELSE volume END,
            issue_number = CASE WHEN ?17 = 0 THEN ?18 ELSE issue_number END,
            year = CASE WHEN ?19 = 0 THEN COALESCE(?20, CASE WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN year ELSE NULL END) ELSE year END,
            pages = CASE WHEN ?21 = 0 THEN ?22 ELSE pages END,
            edition = CASE WHEN ?23 = 0 THEN ?24 ELSE edition END,
            publisher = CASE WHEN ?25 = 0 THEN ?26 ELSE publisher END,
            address = CASE WHEN ?27 = 0 THEN ?28 ELSE address END,
            isbn = CASE WHEN ?29 = 0 THEN COALESCE(?30, CASE WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN isbn ELSE NULL END) ELSE isbn END,
            issn = CASE WHEN ?31 = 0 THEN ?32 ELSE issn END,
            doi = CASE WHEN ?33 = 0 THEN COALESCE(?34, CASE WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN doi ELSE NULL END) ELSE doi END,
            arxiv_id = CASE WHEN ?35 = 0 THEN COALESCE(?36, CASE WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN arxiv_id ELSE NULL END) ELSE arxiv_id END,
            arxiv_version = CASE WHEN ?35 = 0 THEN COALESCE(?37, CASE WHEN COALESCE(metadata_source, 'heuristic') = 'heuristic' THEN arxiv_version ELSE NULL END) ELSE arxiv_version END,
            mr_number = CASE WHEN ?38 = 0 THEN ?39 ELSE mr_number END,
            mr_number_display = CASE WHEN ?38 = 0 THEN ?40 ELSE mr_number_display END,
            mr_reviewer = CASE WHEN ?41 = 0 THEN ?42 ELSE mr_reviewer END,
            zbl_number = CASE WHEN ?43 = 0 THEN ?44 ELSE zbl_number END,
            url = CASE WHEN ?45 = 0 THEN ?46 ELSE url END,
            abstract_text = CASE WHEN ?47 = 0 THEN ?48 ELSE abstract_text END,
            raw_mrlookup_bibtex = ?49,
            metadata_source = ?50,
            metadata_license_note = ?51,
            updated_at = ?52
         WHERE id = ?1",
        params![
            document_id,
            locked.contains("work_type") as i64,
            rec.work_type.as_str(),
            locked.contains("title") as i64,
            rec.title,
            title_norm,
            locked.contains("journal_abbrev") as i64,
            effective_journal_abbrev,
            locked.contains("journal_full") as i64,
            effective_journal_full,
            locked.contains("booktitle") as i64,
            rec.booktitle,
            locked.contains("series") as i64,
            rec.series,
            locked.contains("volume") as i64,
            rec.volume,
            locked.contains("issue_number") as i64,
            effective_issue_number,
            locked.contains("year") as i64,
            rec.year,
            locked.contains("pages") as i64,
            pages_norm,
            locked.contains("edition") as i64,
            rec.edition,
            locked.contains("publisher") as i64,
            rec.publisher,
            locked.contains("address") as i64,
            rec.address,
            locked.contains("isbn") as i64,
            rec.isbn,
            locked.contains("issn") as i64,
            effective_issn,
            locked.contains("doi") as i64,
            doi_norm,
            locked.contains("arxiv_id") as i64,
            rec.arxiv_id,
            rec.arxiv_version,
            locked.contains("mr_number") as i64,
            mr_norm,
            rec.mr_number_display,
            locked.contains("mr_reviewer") as i64,
            rec.mr_reviewer,
            locked.contains("zbl_number") as i64,
            rec.zbl_number,
            locked.contains("url") as i64,
            rec.url,
            locked.contains("abstract_text") as i64,
            rec.abstract_text,
            effective_raw_bibtex,
            rec.source,
            rec.license_note,
            now
        ],
    )?;

    if !locked.contains("authors") && !rec.authors.is_empty() {
        replace_authors_in_tx(&tx, document_id, &rec.authors)?;
    }

    if !locked.contains("msc_primary") {
        let cur_status: String = tx
            .query_row(
                "SELECT msc_primary_status FROM documents WHERE id = ?1",
                params![document_id],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| "none".to_string());
        if cur_status != "confirmed" {
            if let Some(msc) = rec.msc_primary.as_deref() {
                tx.execute(
                    "UPDATE documents SET msc_primary = ?1, msc_primary_status = 'metadata' WHERE id = ?2",
                    params![msc, document_id],
                )?;
            } else {
                tx.execute(
                    "UPDATE documents SET msc_primary = NULL, msc_primary_status = 'none' WHERE id = ?1",
                    params![document_id],
                )?;
            }
        }
    }

    if !locked.contains("msc_secondary") {
        tx.execute(
            "DELETE FROM document_msc_secondary WHERE document_id = ?1 AND status != 'confirmed'",
            params![document_id],
        )?;
        for code in &rec.msc_secondary {
            tx.execute(
                "INSERT OR IGNORE INTO document_msc_secondary (document_id, msc_code, status)
                 VALUES (?1, ?2, 'metadata')",
                params![document_id, code],
            )?;
        }
    }

    if !locked.is_empty() {
        let hashes: Vec<String> = {
            let mut st = tx.prepare("SELECT DISTINCT blake3_hash FROM files WHERE document_id = ?1")?;
            let iter = st.query_map(params![document_id], |r| r.get(0))?;
            iter.filter_map(std::result::Result::ok).collect()
        };
        for h in hashes {
            archive_if_manual(&tx, document_id, &h)?;
        }
    }

    tx.commit()?;
    Ok(())
}

pub(super) fn replace_authors_in_tx(
    tx: &Connection,
    document_id: i64,
    authors: &[BibliographicAuthor],
) -> Result<()> {
    tx.execute(
        "DELETE FROM document_authors WHERE document_id = ?1",
        params![document_id],
    )?;
    let mut role_positions: HashMap<&str, i64> = HashMap::new();
    let mut summary_parts = Vec::new();
    let mut editor_parts = Vec::new();
    for a in authors {
        let pos = role_positions.entry(a.role.as_str()).or_insert(0);
        let full = if a.given_name.trim().is_empty() {
            a.family_name.clone()
        } else {
            format!("{} {}", a.given_name.trim(), a.family_name.trim())
        };
        let norm = normalize_math_text(&full);
        if !norm.is_empty() {
            if a.role == "author" {
                summary_parts.push(norm.clone());
            } else {
                editor_parts.push(norm.clone());
            }
        }
        tx.execute(
            "INSERT INTO document_authors (document_id, position, family_name, given_name, name_norm, role)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![document_id, *pos, a.family_name, a.given_name, norm, a.role],
        )?;
        *pos += 1;
    }
    summary_parts.extend(editor_parts);
    let summary = summary_parts.join("; ");
    tx.execute(
        "UPDATE documents SET authors_norm_summary = ?1 WHERE id = ?2",
        params![summary, document_id],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ManualMetadataEdit {
    pub document_id: i64,
    pub work_type: String,
    pub title: String,
    pub authors: Vec<BibliographicAuthor>,
    pub journal_abbrev: Option<String>,
    pub journal_full: Option<String>,
    pub booktitle: Option<String>,
    pub series: Option<String>,
    pub volume: Option<String>,
    pub issue_number: Option<String>,
    pub year: Option<i64>,
    pub pages: Option<String>,
    pub edition: Option<String>,
    pub publisher: Option<String>,
    pub address: Option<String>,
    pub isbn: Option<String>,
    pub issn: Option<String>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub mr_number: Option<String>,
    pub mr_reviewer: Option<String>,
    pub zbl_number: Option<String>,
    pub url: Option<String>,
    pub msc_primary: Option<String>,
    pub msc_secondary: Vec<String>,
    pub abstract_text: Option<String>,
    #[serde(default)]
    pub citation_key_override: Option<String>,
    pub exclude_from_cloud_llm: bool,
    pub tags: Vec<String>,
    /// Explicit list of fields edited in this save so only touched fields are locked.
    pub edited_fields: Vec<String>,
}

pub(super) fn normalize_manual_journal_fields(
    journal_abbrev: &mut Option<String>,
    journal_full: &mut Option<String>,
    prev_locked: &HashSet<String>,
    edited_fields: &[String],
    explicit_locks_provided: bool,
    full_keep: bool,
) {
    if explicit_locks_provided {
        return;
    }
    let abbrev_edited = edited_fields.iter().any(|f| f.trim() == "journal_abbrev");
    let full_edited = edited_fields.iter().any(|f| f.trim() == "journal_full");
    let abbrev_was_locked = prev_locked.contains("journal_abbrev");
    let full_was_locked = prev_locked.contains("journal_full");

    if let Some(abbr) = journal_abbrev.clone() {
        let should_normalize = !abbrev_was_locked || abbrev_edited;
        let same_as_curated_full = journal_full.as_deref().is_some_and(|full| {
            normalize_math_text(&abbr) == normalize_math_text(full)
                && lookup_curated_journal_abbrev(full)
                    .is_some_and(|c| normalize_math_text(c) != normalize_math_text(&abbr))
        });
        if should_normalize
            && !is_preprint_or_generic_venue(&abbr)
            && (!looks_abbreviated_journal(&abbr) || same_as_curated_full)
        {
            if full_keep && journal_full.is_none() && (!full_was_locked || full_edited) {
                *journal_full = Some(abbr.clone());
            }
            let lookup_source = journal_full.as_deref().unwrap_or(&abbr);
            if let Some(resolved) = resolve_local_journal_abbrev(lookup_source)
                .or_else(|| resolve_local_journal_abbrev(&abbr))
            {
                *journal_abbrev = Some(resolved);
            }
            return;
        }
    }

    if journal_abbrev.is_none() && !abbrev_edited && !abbrev_was_locked {
        if let Some(full) = journal_full.as_deref() {
            if !is_preprint_or_generic_venue(full) {
                if let Some(resolved) = resolve_local_journal_abbrev(full) {
                    *journal_abbrev = Some(resolved);
                }
            }
        }
    }
}

/// Applies manual user edits, locks modified fields in `manual_locked_fields`,
/// updates tags, and snapshots into `manual_metadata_archive`.
pub fn apply_manual_metadata_edit(db: &Database, edit: &ManualMetadataEdit) -> Result<DocumentMetadataView> {
    apply_manual_metadata_edit_with_locks(db, edit, None, false)
}

/// Applies manual user edits with optional explicit lock list (`explicit_locks`) and optional
/// clearing of unlocked bibliographic fields (`reset_unlocked`, used before guided re-lookup).
pub fn apply_manual_metadata_edit_with_locks(
    db: &Database,
    edit: &ManualMetadataEdit,
    explicit_locks: Option<&[String]>,
    reset_unlocked: bool,
) -> Result<DocumentMetadataView> {
    {
        let conn = db.writer();
        let now = chrono::Utc::now().timestamp();
        let prev_locked = load_locked_fields(&conn, edit.document_id)?;
        let mut locked: HashSet<String> = match explicit_locks {
            Some(list) => list
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            None => {
                let mut prev = prev_locked.clone();
                for f in &edit.edited_fields {
                    let trimmed = f.trim();
                    if !trimmed.is_empty() {
                        prev.insert(trimmed.to_string());
                    }
                }
                prev
            }
        };
        // Tags and cloud-exclusion are user preferences rather than bibliographic fields
        locked.remove("tags");
        locked.remove("exclude_from_cloud_llm");

        let mut locked_vec: Vec<String> = locked.iter().cloned().collect();
        locked_vec.sort();
        let locked_json = serde_json::to_string(&locked_vec)?;

        let keep = |field: &str| !reset_unlocked || locked.contains(field);

        let effective_work_type = if keep("work_type") {
            WorkType::from_str_lossy(&edit.work_type).as_str().to_string()
        } else {
            "article".to_string()
        };

        let effective_title = if keep("title") {
            let trimmed = edit.title.trim();
            if trimmed.is_empty() {
                edit.title.clone()
            } else {
                trimmed.to_string()
            }
        } else {
            let rel_opt: Option<String> = conn
                .query_row(
                    "SELECT rel_path FROM files WHERE document_id = ?1 ORDER BY is_available DESC, id ASC LIMIT 1",
                    params![edit.document_id],
                    |r| r.get(0),
                )
                .optional()?;
            let stem_fallback = rel_opt
                .as_deref()
                .and_then(|rel| std::path::Path::new(rel).file_stem())
                .and_then(|s| s.to_str())
                .map(|s| s.replace(['_', '-'], " ").trim().to_string())
                .filter(|s| !s.is_empty());
            stem_fallback.unwrap_or_else(|| {
                let t = edit.title.trim();
                if t.is_empty() {
                    "Untitled".to_string()
                } else {
                    t.to_string()
                }
            })
        };

        let title_norm = normalize_math_text(&effective_title);
        let mut journal_abbrev_val = if keep("journal_abbrev") { clean_opt(&edit.journal_abbrev) } else { None };
        let mut journal_full_val = if keep("journal_full") { clean_opt(&edit.journal_full) } else { None };
        if !reset_unlocked && keep("journal_abbrev") {
            normalize_manual_journal_fields(
                &mut journal_abbrev_val,
                &mut journal_full_val,
                &prev_locked,
                &edit.edited_fields,
                explicit_locks.is_some(),
                keep("journal_full"),
            );
        }
        let booktitle_val = if keep("booktitle") { clean_opt(&edit.booktitle) } else { None };
        let series_val = if keep("series") { clean_opt(&edit.series) } else { None };
        let volume_val = if keep("volume") { clean_opt(&edit.volume) } else { None };
        let issue_val = if keep("issue_number") { clean_opt(&edit.issue_number) } else { None };
        let year_val = if keep("year") { edit.year } else { None };
        let pages_norm = if keep("pages") { edit.pages.as_deref().map(normalize_pages) } else { None };
        let edition_val = if keep("edition") { clean_opt(&edit.edition) } else { None };
        let publisher_val = if keep("publisher") { clean_opt(&edit.publisher) } else { None };
        let address_val = if keep("address") { clean_opt(&edit.address) } else { None };
        let isbn_val = if keep("isbn") { clean_opt(&edit.isbn) } else { None };
        let issn_val = if keep("issn") { clean_opt(&edit.issn) } else { None };
        let doi_norm = if keep("doi") { edit.doi.as_deref().and_then(normalize_doi) } else { None };
        let arxiv_val = if keep("arxiv_id") { clean_opt(&edit.arxiv_id) } else { None };
        let mr_norm = if keep("mr_number") { edit.mr_number.as_deref().and_then(normalize_mr_digits) } else { None };
        let mr_reviewer_val = if keep("mr_reviewer") { clean_opt(&edit.mr_reviewer) } else { None };
        let zbl_val = if keep("zbl_number") { clean_opt(&edit.zbl_number) } else { None };
        let url_val = if keep("url") { clean_opt(&edit.url) } else { None };
        let msc_primary_val = if keep("msc_primary") { clean_opt(&edit.msc_primary) } else { None };
        let abstract_val = if keep("abstract_text") { clean_opt(&edit.abstract_text) } else { None };
        let cite_key_override_val = if keep("citation_key_override") {
            edit.citation_key_override
                .as_deref()
                .and_then(crate::metadata::io::sanitize_citation_key_override)
        } else {
            None
        };
        let (prev_arxiv_id, prev_mr_number): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT arxiv_id, mr_number FROM documents WHERE id = ?1",
                params![edit.document_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((None, None));
        let clear_arxiv_version = (reset_unlocked && !locked.contains("arxiv_id"))
            || arxiv_val.is_none()
            || arxiv_val != prev_arxiv_id;
        let clear_mr_display = (reset_unlocked && !locked.contains("mr_number"))
            || mr_norm.is_none()
            || mr_norm != prev_mr_number;
        let clear_raw_bib = reset_unlocked
            || !edit.edited_fields.is_empty()
            || !locked_vec.is_empty()
            || clear_arxiv_version
            || clear_mr_display;
        let next_source = if reset_unlocked && locked_vec.is_empty() {
            "heuristic"
        } else {
            "manual"
        };

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE documents SET
                work_type = ?2,
                title = ?3,
                title_norm = ?4,
                journal_abbrev = ?5,
                journal_full = ?6,
                booktitle = ?7,
                series = ?8,
                volume = ?9,
                issue_number = ?10,
                year = ?11,
                pages = ?12,
                edition = ?13,
                publisher = ?14,
                address = ?15,
                isbn = ?16,
                issn = ?17,
                doi = ?18,
                arxiv_id = ?19,
                arxiv_version = CASE WHEN ?29 != 0 THEN NULL ELSE arxiv_version END,
                mr_number = ?20,
                mr_number_display = CASE WHEN ?30 != 0 THEN NULL ELSE mr_number_display END,
                mr_reviewer = ?21,
                zbl_number = ?22,
                url = ?23,
                msc_primary = ?24,
                msc_primary_status = CASE WHEN ?24 IS NOT NULL AND ?24 != '' THEN 'confirmed' ELSE 'none' END,
                abstract_text = ?25,
                citation_key_override = ?34,
                raw_mrlookup_bibtex = CASE WHEN ?31 != 0 THEN NULL ELSE raw_mrlookup_bibtex END,
                metadata_license_note = CASE WHEN ?32 != 0 THEN NULL ELSE metadata_license_note END,
                manual_locked_fields = ?26,
                exclude_from_cloud_llm = ?27,
                metadata_source = ?33,
                metadata_verified = CASE WHEN ?32 != 0 THEN 0 ELSE metadata_verified END,
                updated_at = ?28
             WHERE id = ?1",
            params![
                edit.document_id,
                effective_work_type,
                effective_title,
                title_norm,
                journal_abbrev_val,
                journal_full_val,
                booktitle_val,
                series_val,
                volume_val,
                issue_val,
                year_val,
                pages_norm,
                edition_val,
                publisher_val,
                address_val,
                isbn_val,
                issn_val,
                doi_norm,
                arxiv_val,
                mr_norm,
                mr_reviewer_val,
                zbl_val,
                url_val,
                msc_primary_val,
                abstract_val,
                locked_json,
                edit.exclude_from_cloud_llm as i64,
                now,
                clear_arxiv_version as i64,
                clear_mr_display as i64,
                clear_raw_bib as i64,
                reset_unlocked as i64,
                next_source,
                cite_key_override_val,
            ],
        )?;

        let effective_authors: &[BibliographicAuthor] = if keep("authors") {
            &edit.authors
        } else {
            &[]
        };
        replace_authors_in_tx(&tx, edit.document_id, effective_authors)?;

        tx.execute(
            "DELETE FROM document_msc_secondary WHERE document_id = ?1",
            params![edit.document_id],
        )?;
        if keep("msc_secondary") {
            for code in &edit.msc_secondary {
                let trimmed = code.trim();
                if !trimmed.is_empty() {
                    tx.execute(
                        "INSERT OR IGNORE INTO document_msc_secondary (document_id, msc_code, status)
                         VALUES (?1, ?2, 'confirmed')",
                        params![edit.document_id, trimmed],
                    )?;
                }
            }
        }

        if reset_unlocked {
            tx.execute(
                "DELETE FROM metadata_candidates WHERE document_id = ?1",
                params![edit.document_id],
            )?;
        }

        // Update tags
        tx.execute(
            "DELETE FROM document_tags WHERE document_id = ?1",
            params![edit.document_id],
        )?;
        for tag in &edit.tags {
            let t = tag.trim();
            if t.is_empty() {
                continue;
            }
            tx.execute("INSERT OR IGNORE INTO tags (name) VALUES (?1)", params![t])?;
            let tag_id: i64 = tx.query_row(
                "SELECT id FROM tags WHERE name = ?1",
                params![t],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO document_tags (document_id, tag_id) VALUES (?1, ?2)",
                params![edit.document_id, tag_id],
            )?;
        }

        // Snapshot into manual_metadata_archive for all files of this document
        let hashes: Vec<String> = {
            let mut st = tx.prepare("SELECT DISTINCT blake3_hash FROM files WHERE document_id = ?1")?;
            let iter = st.query_map(params![edit.document_id], |r| r.get(0))?;
            iter.filter_map(std::result::Result::ok).collect()
        };
        for h in hashes {
            archive_if_manual(&tx, edit.document_id, &h)?;
        }

        tx.commit()?;
    }

    get_document_metadata(db, edit.document_id)
}

/// Prepares a document for an overwriteable user-guided metadata search:
/// clears stale unlocked fields while keeping `explicit_locks`, stores provisional `title` and
/// `authors` unlocked (unless explicitly locked) so they remain saved if offline/unchanged yet
/// get cleanly overwritten with the official database record when matched, and returns `GuidedSearchHints`.
pub fn prepare_guided_search_edit(
    db: &Database,
    edit: &ManualMetadataEdit,
    explicit_locks: &[String],
) -> Result<GuidedSearchHints> {
    apply_manual_metadata_edit_with_locks(db, edit, Some(explicit_locks), true)?;

    let locked_set: HashSet<&str> = explicit_locks
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let edited_set: HashSet<&str> = edit
        .edited_fields
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    let raw_title = strip_inline_markup_tags(edit.title.trim());
    let trimmed_title = raw_title.trim();

    {
        let conn = db.writer();
        let tx = conn.unchecked_transaction()?;
        if !locked_set.contains("title") && !trimmed_title.is_empty() {
            let t_norm = normalize_math_text(trimmed_title);
            tx.execute(
                "UPDATE documents SET title = ?2, title_norm = ?3 WHERE id = ?1",
                params![edit.document_id, trimmed_title, t_norm],
            )?;
        }
        if !locked_set.contains("authors") && !edit.authors.is_empty() {
            replace_authors_in_tx(&tx, edit.document_id, &edit.authors)?;
        }
        tx.commit()?;
    }

    let hint_title = if trimmed_title.is_empty() {
        None
    } else if locked_set.contains("title")
        || edited_set.contains("title")
        || !looks_like_garbage_title(trimmed_title)
    {
        Some(trimmed_title.to_string())
    } else {
        None
    };

    let strict_author_filter = !edit.authors.is_empty()
        && (locked_set.contains("authors")
            || edited_set.contains("authors")
            || hint_title.is_none());

    let keep_hint = |field: &str| locked_set.contains(field) || edited_set.contains(field);

    let work_type = if keep_hint("work_type") || edit.work_type == "book" {
        Some(WorkType::from_str_lossy(&edit.work_type).as_str().to_string())
    } else {
        None
    };

    Ok(GuidedSearchHints {
        title: hint_title,
        authors: edit.authors.clone(),
        strict_author_filter,
        year: if keep_hint("year") { edit.year } else { None },
        work_type,
        doi: if keep_hint("doi") {
            edit.doi.as_deref().and_then(normalize_doi)
        } else {
            None
        },
        arxiv_id: if keep_hint("arxiv_id") {
            clean_opt(&edit.arxiv_id)
        } else {
            None
        },
        mr_number: if keep_hint("mr_number") {
            edit.mr_number.as_deref().and_then(normalize_mr_digits)
        } else {
            None
        },
        zbl_number: if keep_hint("zbl_number") {
            clean_opt(&edit.zbl_number)
        } else {
            None
        },
        isbn: if keep_hint("isbn") {
            clean_opt(&edit.isbn)
        } else {
            None
        },
    })
}

pub fn confirm_metadata_candidate(
    db: &Database,
    document_id: i64,
    candidate_id: i64,
) -> Result<DocumentMetadataView> {
    confirm_metadata_candidate_with_options(db, document_id, candidate_id, false)
}

pub fn confirm_metadata_candidate_with_options(
    db: &Database,
    document_id: i64,
    candidate_id: i64,
    overwrite_query_fields: bool,
) -> Result<DocumentMetadataView> {
    {
        let conn = db.writer();
        let json: String = conn.query_row(
            "SELECT candidate_json FROM metadata_candidates WHERE id = ?1 AND document_id = ?2",
            params![candidate_id, document_id],
            |r| r.get(0),
        )?;
        let mut rec: BibliographicRecord = serde_json::from_str(&json)?;
        let mut locked = load_locked_fields(&conn, document_id)?;
        if overwrite_query_fields {
            let had_query_locks = locked.remove("title") | locked.remove("authors");
            if had_query_locks {
                let mut next_locked: Vec<String> = locked.iter().cloned().collect();
                next_locked.sort();
                let locked_json = serde_json::to_string(&next_locked)?;
                conn.execute(
                    "UPDATE documents SET manual_locked_fields = ?2 WHERE id = ?1",
                    params![document_id, locked_json],
                )?;
            }
        }
        let lock_abbrev = locked.contains("journal_abbrev");
        normalize_record_journals_locally(&mut rec, lock_abbrev);
        apply_record_respecting_locks(&conn, document_id, &rec, false)?;
        conn.execute(
            "DELETE FROM metadata_candidates WHERE document_id = ?1",
            params![document_id],
        )?;
    }
    get_document_metadata(db, document_id)
}

pub fn dismiss_metadata_candidate(db: &Database, candidate_id: i64) -> Result<()> {
    let conn = db.writer();
    conn.execute(
        "DELETE FROM metadata_candidates WHERE id = ?1",
        params![candidate_id],
    )?;
    Ok(())
}

pub fn set_document_metadata_verified(
    db: &Database,
    document_id: i64,
    verified: bool,
) -> Result<DocumentMetadataView> {
    {
        let conn = db.writer();
        let tx = conn.unchecked_transaction()?;
        let now = chrono::Utc::now().timestamp();
        let changed = tx.execute(
            "UPDATE documents SET metadata_verified = ?2, updated_at = ?3 WHERE id = ?1",
            params![document_id, verified as i64, now],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("document {document_id}")));
        }
        if verified {
            clear_metadata_jobs_for_doc(&tx, document_id)?;
            tx.execute(
                "DELETE FROM metadata_candidates WHERE document_id = ?1",
                params![document_id],
            )?;
        }

        let hashes: Vec<String> = {
            let mut st =
                tx.prepare("SELECT DISTINCT blake3_hash FROM files WHERE document_id = ?1")?;
            let iter = st.query_map(params![document_id], |r| r.get(0))?;
            iter.filter_map(std::result::Result::ok).collect()
        };
        for h in hashes {
            if !archive_if_manual(&tx, document_id, &h)? {
                tx.execute(
                    "DELETE FROM manual_metadata_archive WHERE blake3_hash = ?1",
                    params![h],
                )?;
            }
        }
        tx.commit()?;
    }
    get_document_metadata(db, document_id)
}

pub fn get_document_metadata(db: &Database, document_id: i64) -> Result<DocumentMetadataView> {
    let conn = db.reader();
    let row = conn.query_row(
        "SELECT work_type, title, journal_abbrev, journal_full, booktitle, series, volume,
                issue_number, year, pages, edition, publisher, address, isbn, issn, doi,
                arxiv_id, arxiv_version, mr_number, mr_number_display, mr_reviewer, zbl_number,
                url, msc_primary, msc_primary_status, abstract_text, raw_mrlookup_bibtex,
                metadata_source, metadata_license_note, manual_locked_fields, exclude_from_cloud_llm,
                metadata_verified, reading_status, is_starred, citation_key_override
         FROM documents WHERE id = ?1",
        params![document_id],
        |r| {
            let locked_raw: String = r.get(29)?;
            let locked: Vec<String> = serde_json::from_str(&locked_raw).unwrap_or_default();
            Ok(DocumentMetadataView {
                document_id,
                work_type: r.get(0)?,
                title: r.get(1)?,
                authors: Vec::new(),
                journal_abbrev: r.get(2)?,
                journal_full: r.get(3)?,
                booktitle: r.get(4)?,
                series: r.get(5)?,
                volume: r.get(6)?,
                issue_number: r.get(7)?,
                year: r.get(8)?,
                pages: r.get(9)?,
                edition: r.get(10)?,
                publisher: r.get(11)?,
                address: r.get(12)?,
                isbn: r.get(13)?,
                issn: r.get(14)?,
                doi: r.get(15)?,
                arxiv_id: r.get(16)?,
                arxiv_version: r.get(17)?,
                mr_number: r.get(18)?,
                mr_number_display: r.get(19)?,
                mr_reviewer: r.get(20)?,
                zbl_number: r.get(21)?,
                url: r.get(22)?,
                msc_primary: r.get(23)?,
                msc_primary_status: r.get(24)?,
                msc_secondary: Vec::new(),
                abstract_text: r.get(25)?,
                citation_key_override: r.get(34)?,
                raw_mrlookup_bibtex: r.get(26)?,
                metadata_source: r.get(27)?,
                metadata_license_note: r.get(28)?,
                manual_locked_fields: locked,
                exclude_from_cloud_llm: r.get::<_, i64>(30)? != 0,
                metadata_verified: r.get::<_, i64>(31)? != 0,
                reading_status: r
                    .get::<_, Option<String>>(32)?
                    .unwrap_or_else(|| "unread".to_string()),
                is_starred: r.get::<_, Option<i64>>(33)?.unwrap_or(0) != 0,
                collection_ids: Vec::new(),
                tags: Vec::new(),
                pending_candidates: Vec::new(),
            })
        },
    ).optional()?
    .ok_or_else(|| CoreError::NotFound(format!("document {document_id}")))?;

    let mut doc = row;

    {
        let mut st = conn.prepare(
            "SELECT family_name, given_name, role FROM document_authors
             WHERE document_id = ?1 ORDER BY role ASC, position ASC",
        )?;
        doc.authors = st
            .query_map(params![document_id], |r| {
                Ok(BibliographicAuthor {
                    family_name: r.get(0)?,
                    given_name: r.get(1)?,
                    role: r.get(2)?,
                })
            })?
            .filter_map(std::result::Result::ok)
            .collect();
    }

    {
        let mut st = conn.prepare(
            "SELECT msc_code FROM document_msc_secondary WHERE document_id = ?1 ORDER BY msc_code ASC",
        )?;
        doc.msc_secondary = st
            .query_map(params![document_id], |r| r.get(0))?
            .filter_map(std::result::Result::ok)
            .collect();
    }

    {
        let mut st = conn.prepare(
            "SELECT t.name FROM tags t
             JOIN document_tags dt ON dt.tag_id = t.id
             WHERE dt.document_id = ?1 ORDER BY t.name ASC",
        )?;
        doc.tags = st
            .query_map(params![document_id], |r| r.get(0))?
            .filter_map(std::result::Result::ok)
            .collect();
    }

    {
        let mut st = conn.prepare(
            "SELECT collection_id FROM collection_documents
             WHERE document_id = ?1 ORDER BY collection_id ASC",
        )?;
        doc.collection_ids = st
            .query_map(params![document_id], |r| r.get(0))?
            .filter_map(std::result::Result::ok)
            .collect();
    }

    {
        let mut st = conn.prepare(
            "SELECT id, source, match_score, candidate_json FROM metadata_candidates
             WHERE document_id = ?1 ORDER BY match_score DESC",
        )?;
        doc.pending_candidates = st
            .query_map(params![document_id], |r| {
                let json: String = r.get(3)?;
                let record: BibliographicRecord = serde_json::from_str(&json).unwrap_or_default();
                Ok(CandidateRow {
                    id: r.get(0)?,
                    document_id,
                    source: r.get(1)?,
                    match_score: r.get::<_, f64>(2)? as f32,
                    record,
                })
            })?
            .filter_map(std::result::Result::ok)
            .collect();
    }

    Ok(doc)
}

/// Batched export loader for BibTeX / CSV: fetches requested documents (or the entire library when
/// `document_ids` is empty) in 3 batched SQL queries instead of 5×N queries + JSON candidate parses!
pub fn get_documents_metadata_for_export(
    conn: &Connection,
    document_ids: &[i64],
) -> Result<Vec<DocumentMetadataView>> {
    let mut views_by_id: HashMap<i64, DocumentMetadataView> = HashMap::new();
    let mut ordered_ids: Vec<i64> = Vec::new();

    let parse_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<(i64, DocumentMetadataView)> {
        let doc_id: i64 = r.get(0)?;
        let locked_raw: String = r.get(30)?;
        let locked: Vec<String> = serde_json::from_str(&locked_raw).unwrap_or_default();
        Ok((
            doc_id,
            DocumentMetadataView {
                document_id: doc_id,
                work_type: r.get(1)?,
                title: r.get(2)?,
                authors: Vec::new(),
                journal_abbrev: r.get(3)?,
                journal_full: r.get(4)?,
                booktitle: r.get(5)?,
                series: r.get(6)?,
                volume: r.get(7)?,
                issue_number: r.get(8)?,
                year: r.get(9)?,
                pages: r.get(10)?,
                edition: r.get(11)?,
                publisher: r.get(12)?,
                address: r.get(13)?,
                isbn: r.get(14)?,
                issn: r.get(15)?,
                doi: r.get(16)?,
                arxiv_id: r.get(17)?,
                arxiv_version: r.get(18)?,
                mr_number: r.get(19)?,
                mr_number_display: r.get(20)?,
                mr_reviewer: r.get(21)?,
                zbl_number: r.get(22)?,
                url: r.get(23)?,
                msc_primary: r.get(24)?,
                msc_primary_status: r.get(25)?,
                msc_secondary: Vec::new(),
                abstract_text: r.get(26)?,
                citation_key_override: r.get(35)?,
                raw_mrlookup_bibtex: r.get(27)?,
                metadata_source: r.get(28)?,
                metadata_license_note: r.get(29)?,
                manual_locked_fields: locked,
                exclude_from_cloud_llm: r.get::<_, i64>(31)? != 0,
                metadata_verified: r.get::<_, i64>(32)? != 0,
                reading_status: r
                    .get::<_, Option<String>>(33)?
                    .unwrap_or_else(|| "unread".to_string()),
                is_starred: r.get::<_, Option<i64>>(34)?.unwrap_or(0) != 0,
                collection_ids: Vec::new(),
                tags: Vec::new(),
                pending_candidates: Vec::new(),
            },
        ))
    };

    const SELECT_COLS: &str = "SELECT id, work_type, title, journal_abbrev, journal_full, booktitle, series, volume,
        issue_number, year, pages, edition, publisher, address, isbn, issn, doi,
        arxiv_id, arxiv_version, mr_number, mr_number_display, mr_reviewer, zbl_number,
        url, msc_primary, msc_primary_status, abstract_text, raw_mrlookup_bibtex,
        metadata_source, metadata_license_note, manual_locked_fields, exclude_from_cloud_llm,
        metadata_verified, reading_status, is_starred, citation_key_override FROM documents";

    if document_ids.is_empty() {
        let sql = format!("{SELECT_COLS} ORDER BY updated_at DESC, id DESC");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map([], parse_row)?;
        for r in rows {
            let (id, v) = r?;
            ordered_ids.push(id);
            views_by_id.insert(id, v);
        }

        let mut a_st = conn.prepare(
            "SELECT document_id, family_name, given_name, role FROM document_authors ORDER BY document_id ASC, role ASC, position ASC",
        )?;
        let a_rows = a_st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                BibliographicAuthor {
                    family_name: r.get(1)?,
                    given_name: r.get(2)?,
                    role: r.get(3)?,
                },
            ))
        })?;
        for ar in a_rows {
            let (did, au) = ar?;
            if let Some(v) = views_by_id.get_mut(&did) {
                v.authors.push(au);
            }
        }

        let mut m_st = conn.prepare(
            "SELECT document_id, msc_code FROM document_msc_secondary ORDER BY document_id ASC, msc_code ASC",
        )?;
        let m_rows = m_st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for mr in m_rows {
            let (did, code) = mr?;
            if let Some(v) = views_by_id.get_mut(&did) {
                v.msc_secondary.push(code);
            }
        }
    } else {
        ordered_ids.extend_from_slice(document_ids);
        for chunk in document_ids.chunks(500) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(",");
            let params_refs: Vec<&dyn rusqlite::ToSql> =
                chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();

            let sql = format!("{SELECT_COLS} WHERE id IN ({placeholders})");
            let mut st = conn.prepare(&sql)?;
            let rows = st.query_map(params_refs.as_slice(), parse_row)?;
            for r in rows {
                let (id, v) = r?;
                views_by_id.insert(id, v);
            }

            let a_sql = format!(
                "SELECT document_id, family_name, given_name, role FROM document_authors
                 WHERE document_id IN ({placeholders}) ORDER BY document_id ASC, role ASC, position ASC"
            );
            let mut a_st = conn.prepare(&a_sql)?;
            let a_rows = a_st.query_map(params_refs.as_slice(), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    BibliographicAuthor {
                        family_name: r.get(1)?,
                        given_name: r.get(2)?,
                        role: r.get(3)?,
                    },
                ))
            })?;
            for ar in a_rows {
                let (did, au) = ar?;
                if let Some(v) = views_by_id.get_mut(&did) {
                    v.authors.push(au);
                }
            }

            let m_sql = format!(
                "SELECT document_id, msc_code FROM document_msc_secondary
                 WHERE document_id IN ({placeholders}) ORDER BY document_id ASC, msc_code ASC"
            );
            let mut m_st = conn.prepare(&m_sql)?;
            let m_rows =
                m_st.query_map(params_refs.as_slice(), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for mr in m_rows {
                let (did, code) = mr?;
                if let Some(v) = views_by_id.get_mut(&did) {
                    v.msc_secondary.push(code);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        if let Some(v) = views_by_id.remove(&id) {
            out.push(v);
        }
    }
    Ok(out)
}
