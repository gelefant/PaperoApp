use crate::error::Result;
use crate::metadata::models::BibliographicAuthor;
use crate::text_norm::normalize_math_text;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataSearchFilter {
    pub text: Option<String>,
    pub author: Option<String>,
    pub title: Option<String>,
    pub journal: Option<String>,
    pub year_from: Option<i64>,
    pub year_to: Option<i64>,
    pub msc_prefix: Option<String>,
    pub tag: Option<String>,
    #[serde(default)]
    pub cluster_id: Option<i64>,
    #[serde(default)]
    pub collection_id: Option<i64>,
    pub root_id: Option<String>,
    pub format: Option<String>,
    #[serde(default)]
    pub work_category: Option<String>, // "all" | "paper" | "book"
    #[serde(default)]
    pub verified_filter: Option<String>, // "all" | "verified" | "unverified"
    #[serde(default)]
    pub reading_status: Option<String>, // "unread" | "reading" | "read"
    #[serde(default)]
    pub starred_only: Option<bool>,
    #[serde(default)]
    pub recent_only: Option<bool>,
    pub sort_by: Option<String>, // "updated" | "title" | "year" | "author" | "last_opened"
    #[serde(default)]
    pub sort_dir: Option<String>, // "asc" | "desc"
}

/// Fast accent/transliteration-tolerant metadata search targeting `<= 100 ms` on 5,000 docs.
pub fn search_documents_metadata(
    conn: &Connection,
    filter: &MetadataSearchFilter,
) -> Result<Vec<crate::db::repos::docs::DocumentListItem>> {
    use crate::db::repos::docs::DocumentListItem;

    let sort_key = filter
        .sort_by
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "updated".to_string());
    let default_asc = matches!(sort_key.as_str(), "title" | "author");
    let asc = match filter
        .sort_dir
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("asc") => true,
        Some("desc") => false,
        _ => default_asc,
    };
    let dir_sql = if asc { "ASC" } else { "DESC" };

    let order_clause = match sort_key.as_str() {
        "title" => format!(
            "CASE WHEN TRIM(d.title_norm) = '' THEN 1 ELSE 0 END ASC, d.title_norm {dir_sql}, d.id DESC"
        ),
        "year" => format!(
            "CASE WHEN d.year IS NULL THEN 1 ELSE 0 END ASC, d.year {dir_sql}, d.title_norm ASC"
        ),
        "author" => format!(
            "CASE WHEN TRIM(d.authors_norm_summary) = '' THEN 1 ELSE 0 END ASC, d.authors_norm_summary {dir_sql}, d.title_norm ASC"
        ),
        "last_opened" => format!(
            "CASE WHEN rs.last_opened_at IS NULL THEN 1 ELSE 0 END ASC, rs.last_opened_at {dir_sql}, d.updated_at DESC"
        ),
        _ => format!("d.updated_at {dir_sql}, d.id {dir_sql}"),
    };

    let cat_clause = match filter
        .work_category
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("book") => "AND d.work_type = 'book'",
        Some("paper") => "AND d.work_type != 'book'",
        _ => "",
    };

    let verified_clause = match filter
        .verified_filter
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("verified") => "AND d.metadata_verified != 0",
        Some("unverified") => "AND d.metadata_verified = 0",
        _ => "",
    };

    let reading_clause = match filter
        .reading_status
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("unread") => "AND d.reading_status = 'unread'",
        Some("reading") => "AND d.reading_status = 'reading'",
        Some("read") => "AND d.reading_status = 'read'",
        _ => "",
    };

    let starred_clause = if filter.starred_only == Some(true) {
        "AND d.is_starred != 0"
    } else {
        ""
    };

    let recent_clause = if filter.recent_only == Some(true) {
        "AND rs.last_opened_at IS NOT NULL"
    } else {
        ""
    };

    let text_q = norm_opt(&filter.text);
    let author_q = norm_opt(&filter.author);
    let title_q = norm_opt(&filter.title);
    let journal_q = norm_opt(&filter.journal);
    let text_has_digit = text_q
        .as_deref()
        .is_some_and(|q| q.bytes().any(|b| b.is_ascii_digit()));
    let has_text_filter =
        title_q.is_some() || author_q.is_some() || journal_q.is_some() || text_q.is_some();

    // Omit per-row correlated `GROUP_CONCAT` temp sort B-trees; evaluate filters zero-copy on SQLite
    // row slices first and hydrate `authors_summary` only for surviving documents!
    let sql = format!(
        "SELECT d.id, f.id, f.root_id, sr.label, d.work_type, d.title,
                d.authors_norm_summary,
                d.year, f.format, f.rel_path, f.page_count, f.is_available,
                f.index_state, f.error_message,
                COALESCE(d.journal_full, '') || ' ' || COALESCE(d.journal_abbrev, '') || ' ' || COALESCE(d.booktitle, ''),
                COALESCE(d.msc_primary, ''),
                d.msc_primary_status,
                f.has_text_layer,
                f.ocr_status,
                d.metadata_source,
                d.metadata_verified,
                d.title_norm,
                d.reading_status,
                d.is_starred,
                rs.last_opened_at,
                rs.last_page_ord
         FROM documents d
         JOIN files f ON f.id = (
             SELECT f2.id
             FROM files f2
             JOIN source_roots sr2 ON sr2.id = f2.root_id
             WHERE f2.document_id = d.id
               AND sr2.is_enabled = 1
               AND (?1 IS NULL OR f2.root_id = ?1)
               AND (?2 IS NULL OR f2.format = ?2)
             ORDER BY f2.is_available DESC, sr2.is_reachable DESC, f2.has_text_layer DESC, f2.id ASC
             LIMIT 1
         )
         JOIN source_roots sr ON sr.id = f.root_id
         LEFT JOIN file_reading_state rs ON rs.blake3_hash = f.blake3_hash
         WHERE (?3 IS NULL OR d.year >= ?3)
           AND (?4 IS NULL OR d.year <= ?4)
           AND (?5 IS NULL OR (
                UPPER(COALESCE(d.msc_primary, '')) LIKE UPPER(?5) || '%'
                OR EXISTS (
                    SELECT 1 FROM document_msc_secondary dms
                    WHERE dms.document_id = d.id AND UPPER(dms.msc_code) LIKE UPPER(?5) || '%'
                )
           ))
           AND (?6 IS NULL OR EXISTS (
                SELECT 1 FROM document_tags dt
                JOIN tags t ON t.id = dt.tag_id
                WHERE dt.document_id = d.id AND LOWER(t.name) = LOWER(?6)
           ))
           AND (?7 IS NULL OR EXISTS (
                SELECT 1 FROM document_clusters dc
                WHERE dc.document_id = d.id AND dc.cluster_id = ?7
           ))
           AND (?8 IS NULL OR EXISTS (
                SELECT 1 FROM collection_documents cd
                WHERE cd.document_id = d.id AND cd.collection_id = ?8
           ))
           {cat_clause}
           {verified_clause}
           {reading_clause}
           {starred_clause}
           {recent_clause}
         ORDER BY {order_clause}"
    );

    // Preload formatted `authors_display` in one single sequential PK scan only if needed for fallback matching
    let preload_all_authors = !has_text_filter;
    let mut authors_map: HashMap<i64, String> = HashMap::new();
    let load_authors_into = |map: &mut HashMap<i64, String>, only_ids: Option<&[i64]>| -> Result<()> {
        let push_au = |acc: &mut String, fam: &str, giv: &str| {
            let ft = fam.trim();
            let gt = giv.trim();
            if ft.is_empty() && gt.is_empty() {
                return;
            }
            if !acc.is_empty() {
                acc.push_str("; ");
            }
            if gt.is_empty() {
                acc.push_str(ft);
            } else if ft.is_empty() {
                acc.push_str(gt);
            } else {
                acc.push_str(ft);
                acc.push_str(", ");
                acc.push_str(gt);
            }
        };
        if let Some(ids) = only_ids {
            for chunk in ids.chunks(500) {
                let ph = chunk
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("?{}", i + 1))
                    .collect::<Vec<_>>()
                    .join(",");
                let q = format!(
                    "SELECT document_id, family_name, given_name FROM document_authors
                     WHERE document_id IN ({ph}) ORDER BY document_id ASC, role ASC, position ASC"
                );
                let mut st = conn.prepare(&q)?;
                let pr: Vec<&dyn rusqlite::ToSql> =
                    chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
                let mut a_rows = st.query(pr.as_slice())?;
                while let Some(ar) = a_rows.next()? {
                    let did: i64 = ar.get(0)?;
                    let fam = ar.get_ref(1)?.as_str().unwrap_or("");
                    let giv = ar.get_ref(2)?.as_str().unwrap_or("");
                    push_au(map.entry(did).or_default(), fam, giv);
                }
            }
        } else {
            let mut st = conn.prepare(
                "SELECT document_id, family_name, given_name FROM document_authors
                 ORDER BY document_id ASC, role ASC, position ASC",
            )?;
            let mut a_rows = st.query([])?;
            while let Some(ar) = a_rows.next()? {
                let did: i64 = ar.get(0)?;
                let fam = ar.get_ref(1)?.as_str().unwrap_or("");
                let giv = ar.get_ref(2)?.as_str().unwrap_or("");
                push_au(map.entry(did).or_default(), fam, giv);
            }
        }
        Ok(())
    };

    if preload_all_authors {
        load_authors_into(&mut authors_map, None)?;
    }

    let p_root = clean_opt(&filter.root_id);
    let p_fmt = clean_opt(&filter.format);
    let p_msc = clean_opt(&filter.msc_prefix);
    let p_tag = clean_opt(&filter.tag);

    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params![
        p_root,
        p_fmt,
        filter.year_from,
        filter.year_to,
        p_msc,
        p_tag,
        filter.cluster_id,
        filter.collection_id,
    ])?;

    let mut out = Vec::new();
    let mut fallback_norm_summaries: Vec<String> = Vec::new();

    let title_q_tokens: Vec<&str> = title_q
        .as_deref()
        .map(|q| {
            let v: Vec<&str> = q
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| !t.is_empty())
                .collect();
            if v.len() >= 2 { v } else { Vec::new() }
        })
        .unwrap_or_default();
    let text_q_tokens: Vec<(&str, Option<i64>)> = text_q
        .as_deref()
        .map(|q| {
            let v: Vec<(&str, Option<i64>)> = q
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| !t.is_empty())
                .map(|t| (t, t.parse::<i64>().ok()))
                .collect();
            if v.len() >= 2 { v } else { Vec::new() }
        })
        .unwrap_or_default();
    let text_q_only_tokens: Vec<&str> = text_q_tokens.iter().map(|(t, _)| *t).collect();

    while let Some(r) = rows.next()? {
        if has_text_filter {
            let raw_title = r.get_ref(5)?.as_str().unwrap_or("");
            let raw_authors_norm = r.get_ref(6)?.as_str().unwrap_or("");
            let yr_opt: Option<i64> = r.get(7)?;
            let journal_raw = r.get_ref(14)?.as_str().unwrap_or("");
            let msc_raw = r.get_ref(15)?.as_str().unwrap_or("");
            let db_title_norm = r.get_ref(21)?.as_str().unwrap_or("");

            if let Some(ref q) = author_q {
                if !author_matches_query(raw_authors_norm, q) {
                    continue;
                }
            }
            if let Some(ref q) = title_q {
                if !normalized_title_contains(db_title_norm, raw_title, q, &title_q_tokens) {
                    continue;
                }
            }
            let mut cached_j_norm: Option<String> = None;
            if let Some(ref q) = journal_q {
                if journal_raw.trim().is_empty() {
                    continue;
                }
                let j_norm = cached_j_norm.get_or_insert_with(|| normalize_math_text(journal_raw));
                if !j_norm.contains(q.as_str()) {
                    continue;
                }
            }
            if let Some(ref q) = text_q {
                let matched = author_matches_query(raw_authors_norm, q)
                    || normalized_title_contains(db_title_norm, raw_title, q, &text_q_only_tokens)
                    || (!msc_raw.is_empty() && msc_raw.to_ascii_lowercase().contains(q.as_str()))
                    || (text_has_digit && yr_opt.is_some_and(|y| y.to_string().contains(q.as_str())))
                    || (!journal_raw.trim().is_empty()
                        && cached_j_norm
                            .get_or_insert_with(|| normalize_math_text(journal_raw))
                            .contains(q.as_str()))
                    || (!text_q_tokens.is_empty()
                        && combined_metadata_tokens_match(
                            raw_authors_norm,
                            db_title_norm,
                            raw_title,
                            yr_opt,
                            &text_q_tokens,
                        ));
                if !matched {
                    continue;
                }
            }
        }

        let doc_id: i64 = r.get(0)?;
        let raw_authors_norm: String = r.get(6)?;
        let msc_raw: String = r.get(15)?;
        out.push(DocumentListItem {
            document_id: doc_id,
            file_id: r.get(1)?,
            root_id: r.get(2)?,
            root_label: r.get(3)?,
            work_type: r.get(4)?,
            title: r.get(5)?,
            authors_summary: String::new(),
            year: r.get(7)?,
            format: r.get(8)?,
            rel_path: r.get(9)?,
            page_count: r.get::<_, Option<i64>>(10)?.map(|v| v as u32),
            is_available: r.get::<_, i64>(11)? != 0,
            index_state: r.get(12)?,
            error_message: r.get(13)?,
            msc_primary: if msc_raw.trim().is_empty() {
                None
            } else {
                Some(msc_raw)
            },
            msc_primary_status: r.get(16)?,
            has_text_layer: r.get::<_, i64>(17)? != 0,
            ocr_status: r.get(18)?,
            metadata_source: r.get(19)?,
            metadata_verified: r.get::<_, i64>(20)? != 0,
            reading_status: r
                .get::<_, Option<String>>(22)?
                .unwrap_or_else(|| "unread".to_string()),
            is_starred: r.get::<_, Option<i64>>(23)?.unwrap_or(0) != 0,
            last_opened_at: r.get(24)?,
            last_page_ord: r.get::<_, Option<i64>>(25)?.map(|v| v.max(1) as u32),
        });
        fallback_norm_summaries.push(raw_authors_norm);
    }
    drop(rows);
    drop(stmt);

    if !preload_all_authors && !out.is_empty() {
        let matched_ids: Vec<i64> = out.iter().map(|d| d.document_id).collect();
        load_authors_into(&mut authors_map, Some(&matched_ids))?;
    }

    for (item, norm_fallback) in out.iter_mut().zip(fallback_norm_summaries) {
        if let Some(disp) = authors_map.remove(&item.document_id).filter(|s| !s.is_empty()) {
            item.authors_summary = disp;
        } else {
            item.authors_summary = norm_fallback;
        }
    }

    // Accent/diacritic-normalized alphabetical sort by first author's surname + given name,
    // keeping documents without authors at the bottom regardless of asc/desc direction.
    if sort_key == "author" {
        let mut keyed: Vec<(String, String, DocumentListItem)> = out
            .into_iter()
            .map(|it| {
                let ak = normalize_math_text(&it.authors_summary);
                let tk = normalize_math_text(&it.title);
                (ak, tk, it)
            })
            .collect();
        keyed.sort_by(|a, b| match (a.0.is_empty(), b.0.is_empty()) {
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ => {
                let cmp = if asc {
                    a.0.cmp(&b.0)
                } else {
                    b.0.cmp(&a.0)
                };
                cmp.then_with(|| a.1.cmp(&b.1))
            }
        });
        out = keyed.into_iter().map(|(_, _, it)| it).collect();
    }

    Ok(out)
}

fn author_matches_query(raw_authors_norm: &str, needle: &str) -> bool {
    if raw_authors_norm.is_empty() {
        return false;
    }
    if raw_authors_norm.contains(needle) {
        return true;
    }
    if needle.bytes().any(|b| b == b',' || b == b';' || b == b' ') {
        let mut had_token = false;
        for tok in needle.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
            if tok.is_empty() {
                continue;
            }
            had_token = true;
            if !raw_authors_norm.contains(tok) {
                return false;
            }
        }
        return had_token;
    }
    false
}

fn normalized_title_contains(
    db_title_norm: &str,
    raw_title: &str,
    needle: &str,
    multi_tokens: &[&str],
) -> bool {
    let owned_norm;
    let haystack = if !db_title_norm.is_empty() || raw_title.trim().is_empty() {
        db_title_norm
    } else {
        owned_norm = normalize_math_text(raw_title);
        owned_norm.as_str()
    };
    if haystack.contains(needle) {
        return true;
    }
    if multi_tokens.is_empty() {
        return false;
    }
    multi_tokens.iter().all(|tok| haystack.contains(tok))
}

fn combined_metadata_tokens_match(
    raw_authors_norm: &str,
    db_title_norm: &str,
    raw_title: &str,
    yr_opt: Option<i64>,
    multi_tokens: &[(&str, Option<i64>)],
) -> bool {
    if multi_tokens.len() < 2 {
        return false;
    }
    let owned_norm;
    let title_haystack = if !db_title_norm.is_empty() || raw_title.trim().is_empty() {
        db_title_norm
    } else {
        owned_norm = normalize_math_text(raw_title);
        owned_norm.as_str()
    };
    for &(tok, parsed_yr) in multi_tokens {
        let in_title = title_haystack.contains(tok);
        let in_author = !raw_authors_norm.is_empty() && raw_authors_norm.contains(tok);
        let in_year = parsed_yr.is_some() && parsed_yr == yr_opt;
        if !in_title && !in_author && !in_year {
            return false;
        }
    }
    true
}

pub(super) fn norm_opt(opt: &Option<String>) -> Option<String> {
    opt.as_deref()
        .map(normalize_math_text)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(super) fn clean_opt(opt: &Option<String>) -> Option<String> {
    opt.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(super) fn split_heuristic_author(raw: &str) -> BibliographicAuthor {
    let trimmed = raw.trim();
    if let Some((fam, giv)) = trimmed.split_once(',') {
        BibliographicAuthor {
            family_name: fam.trim().to_string(),
            given_name: giv.trim().to_string(),
            role: "author".to_string(),
        }
    } else {
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 2 {
            BibliographicAuthor {
                family_name: parts.last().unwrap_or(&"").to_string(),
                given_name: parts[..parts.len() - 1].join(" "),
                role: "author".to_string(),
            }
        } else {
            BibliographicAuthor {
                family_name: trimmed.to_string(),
                given_name: String::new(),
                role: "author".to_string(),
            }
        }
    }
}
