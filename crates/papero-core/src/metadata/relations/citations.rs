use crate::error::Result;
use crate::metadata::models::{normalize_arxiv_base_id, normalize_doi, normalize_mr_digits};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub(super) fn ref_doi_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)\b10\.\d{4,9}/[^\s"',;\]\)>]+"#).unwrap())
}

pub(super) fn ref_arxiv_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\barXiv:\s*|arxiv\.org/(?:abs|pdf)/)(\d{4}\.\d{4,5}|[a-z-]+(?:\.[A-Z]{2})?/\d{7})(?:v\d+)?\b",
        )
        .unwrap()
    })
}

pub(super) fn ref_mr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\bMR0*(\d{5,7})\b").unwrap())
}

#[derive(Default)]
pub(super) struct LibraryIdLookup {
    pub(super) by_doi: HashMap<String, i64>,
    pub(super) by_arxiv: HashMap<String, i64>,
    pub(super) by_mr: HashMap<String, i64>,
    /// Maps OpenAlex work URL (`https://openalex.org/W...`) -> local `document_id`.
    /// Pre-indexed once per lookup so multi-document citation refreshes stay O(N).
    by_openalex_id: HashMap<String, i64>,
}

pub(super) fn load_library_id_lookup(conn: &Connection) -> Result<LibraryIdLookup> {
    let mut lut = LibraryIdLookup::default();
    let mut stmt = conn.prepare(
        "SELECT id, doi, arxiv_id, mr_number
         FROM documents
         WHERE doi IS NOT NULL OR arxiv_id IS NOT NULL OR mr_number IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (id, doi, arxiv, mr) = row?;
        if let Some(d) = doi.as_deref().and_then(normalize_doi) {
            lut.by_doi.entry(d).or_insert(id);
        }
        if let Some(ax) = arxiv.as_deref().and_then(normalize_arxiv_base_id) {
            lut.by_arxiv.entry(ax).or_insert(id);
        }
        if let Some(m) = mr.as_deref().and_then(normalize_mr_digits) {
            lut.by_mr.entry(m).or_insert(id);
        }
    }

    if !lut.by_doi.is_empty() {
        let mut oa_stmt = conn.prepare(
            "SELECT lookup_key, response_body FROM metadata_http_cache
             WHERE source = 'openalex' AND lookup_key LIKE 'doi:%' AND status_code < 400",
        )?;
        let oa_rows = oa_stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in oa_rows.flatten() {
            let (lk, rb) = row;
            let Some(d) = lk.strip_prefix("doi:").and_then(normalize_doi) else {
                continue;
            };
            let Some(&doc_id) = lut.by_doi.get(&d) else {
                continue;
            };
            if let Ok(other_v) = serde_json::from_str::<Value>(&rb) {
                if let Some(wid) = other_v.get("id").and_then(Value::as_str) {
                    lut.by_openalex_id.entry(wid.to_string()).or_insert(doc_id);
                }
            }
        }
    }
    Ok(lut)
}

/// Read-only discovery of local outgoing citations for `document_id` (suitable for `db.reader()`).
fn discover_local_citations_for_doc(
    conn: &Connection,
    document_id: i64,
) -> Result<(Vec<(i64, &'static str)>, usize)> {
    let lut = load_library_id_lookup(conn)?;
    discover_local_citations_for_doc_with_lut(conn, document_id, &lut)
}

pub(super) fn discover_local_citations_for_doc_with_lut(
    conn: &Connection,
    document_id: i64,
    lut: &LibraryIdLookup,
) -> Result<(Vec<(i64, &'static str)>, usize)> {
    let doc_ids_row: Option<(Option<String>, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT d.doi, d.arxiv_id, MAX(f.page_count)
             FROM documents d
             LEFT JOIN files f ON f.document_id = d.id
             WHERE d.id = ?1
             GROUP BY d.id",
            params![document_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((doc_doi, doc_arxiv, page_count_opt)) = doc_ids_row else {
        return Ok((Vec::new(), 0));
    };

    if lut.by_doi.is_empty() && lut.by_arxiv.is_empty() && lut.by_mr.is_empty() {
        return Ok((Vec::new(), 0));
    }

    let existing_cited: HashSet<i64> = {
        let mut stmt =
            conn.prepare_cached("SELECT cited_doc_id FROM document_citations WHERE citing_doc_id = ?1")?;
        let rows = stmt.query_map(params![document_id], |r| r.get::<_, i64>(0))?;
        rows.collect::<std::result::Result<HashSet<_>, _>>()?
    };

    let mut new_edges: Vec<(i64, &'static str)> = Vec::new();
    let mut seen_cited: HashSet<i64> = HashSet::new();
    let mut total_found = 0usize;

    // 1. Inspect cached Crossref / Semantic Scholar / OpenAlex JSON for this doc's DOI or arXiv
    let mut cache_keys: Vec<(&str, String)> = Vec::new();
    if let Some(d) = doc_doi.as_deref().and_then(normalize_doi) {
        cache_keys.push(("crossref", format!("doi:{d}")));
        cache_keys.push(("openalex", format!("doi:{d}")));
        cache_keys.push(("semanticscholar", format!("doi:{d}")));
    }
    if let Some(ax) = doc_arxiv.as_deref().and_then(normalize_arxiv_base_id) {
        cache_keys.push(("semanticscholar", format!("arxiv:{ax}")));
    }
    for (src, key) in cache_keys {
        let body_opt: Option<String> = conn
            .query_row(
                "SELECT response_body FROM metadata_http_cache
                 WHERE source = ?1 AND lookup_key = ?2 AND status_code < 400",
                params![src, key],
                |r| r.get(0),
            )
            .optional()?;
        let Some(body) = body_opt else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&body) else {
            continue;
        };
        if src == "crossref" {
            if let Some(refs) = v
                .get("message")
                .and_then(|m| m.get("reference"))
                .and_then(Value::as_array)
            {
                for r in refs {
                    if let Some(d) = r.get("DOI").and_then(Value::as_str).and_then(normalize_doi) {
                        if let Some(&cited_id) = lut.by_doi.get(&d) {
                            if cited_id != document_id && seen_cited.insert(cited_id) {
                                total_found += 1;
                                if !existing_cited.contains(&cited_id) {
                                    new_edges.push((cited_id, "crossref"));
                                }
                            }
                        }
                    }
                }
            }
        } else if src == "semanticscholar" {
            if let Some(refs) = v.get("references").and_then(Value::as_array) {
                for r in refs {
                    let ext = r.get("externalIds");
                    if let Some(d) = ext
                        .and_then(|e| e.get("DOI"))
                        .and_then(Value::as_str)
                        .and_then(normalize_doi)
                    {
                        if let Some(&cited_id) = lut.by_doi.get(&d) {
                            if cited_id != document_id && seen_cited.insert(cited_id) {
                                total_found += 1;
                                if !existing_cited.contains(&cited_id) {
                                    new_edges.push((cited_id, "semanticscholar"));
                                }
                            }
                        }
                    }
                    if let Some(ax) = ext
                        .and_then(|e| e.get("ArXiv"))
                        .and_then(Value::as_str)
                        .and_then(normalize_arxiv_base_id)
                    {
                        if let Some(&cited_id) = lut.by_arxiv.get(&ax) {
                            if cited_id != document_id && seen_cited.insert(cited_id) {
                                total_found += 1;
                                if !existing_cited.contains(&cited_id) {
                                    new_edges.push((cited_id, "semanticscholar"));
                                }
                            }
                        }
                    }
                }
            }
        } else if src == "openalex" && !lut.by_openalex_id.is_empty() {
            // OpenAlex stores `referenced_works: ["https://openalex.org/W..."]`.
            // O(1) lookup against the pre-indexed map of cached OpenAlex work IDs in the local library.
            if let Some(ref_works) = v.get("referenced_works").and_then(Value::as_array) {
                for wid in ref_works.iter().filter_map(Value::as_str) {
                    if let Some(&cited_id) = lut.by_openalex_id.get(wid) {
                        if cited_id != document_id && seen_cited.insert(cited_id) {
                            total_found += 1;
                            if !existing_cited.contains(&cited_id) {
                                new_edges.push((cited_id, "openalex"));
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Scan trailing bibliography passages for DOI / arXiv / MR identifiers
    let page_count = page_count_opt.unwrap_or(0).max(0);
    let min_ref_page = if page_count >= 12 {
        (page_count * 70) / 100
    } else {
        1
    };
    let mut p_stmt = conn.prepare_cached(
        "SELECT text_content FROM passages
         WHERE document_id = ?1 AND page_ord >= ?2
         ORDER BY page_ord DESC, chunk_index DESC
         LIMIT 36",
    )?;
    let p_rows = p_stmt.query_map(params![document_id, min_ref_page], |r| r.get::<_, String>(0))?;
    for txt in p_rows.flatten() {
        for m in ref_doi_re().find_iter(&txt) {
            if let Some(d) = normalize_doi(m.as_str()) {
                if let Some(&cited_id) = lut.by_doi.get(&d) {
                    if cited_id != document_id && seen_cited.insert(cited_id) {
                        total_found += 1;
                        if !existing_cited.contains(&cited_id) {
                            new_edges.push((cited_id, "extracted_ref"));
                        }
                    }
                }
            }
        }
        for cap in ref_arxiv_re().captures_iter(&txt) {
            if let Some(ax) = cap.get(1).and_then(|m| normalize_arxiv_base_id(m.as_str())) {
                if let Some(&cited_id) = lut.by_arxiv.get(&ax) {
                    if cited_id != document_id && seen_cited.insert(cited_id) {
                        total_found += 1;
                        if !existing_cited.contains(&cited_id) {
                            new_edges.push((cited_id, "extracted_ref"));
                        }
                    }
                }
            }
        }
        for cap in ref_mr_re().captures_iter(&txt) {
            if let Some(mr) = cap.get(1).and_then(|m| normalize_mr_digits(m.as_str())) {
                if let Some(&cited_id) = lut.by_mr.get(&mr) {
                    if cited_id != document_id && seen_cited.insert(cited_id) {
                        total_found += 1;
                        if !existing_cited.contains(&cited_id) {
                            new_edges.push((cited_id, "extracted_ref"));
                        }
                    }
                }
            }
        }
    }

    Ok((new_edges, total_found))
}

pub(super) fn persist_discovered_citations(
    conn: &Connection,
    document_id: i64,
    new_edges: &[(i64, &'static str)],
) -> Result<()> {
    if new_edges.is_empty() {
        return Ok(());
    }
    let mut ins = conn.prepare_cached(
        "INSERT OR IGNORE INTO document_citations (citing_doc_id, cited_doc_id, source, confidence)
         VALUES (?1, ?2, ?3, 1.0)",
    )?;
    for (cited_id, src) in new_edges {
        ins.execute(params![document_id, cited_id, src])?;
    }
    Ok(())
}

/// Scans bibliography passages + cached OpenAlex/Crossref/Semantic Scholar HTTP payloads for
/// `document_id` and records local outgoing citations in `document_citations`.
pub fn refresh_local_citations_for_doc(conn: &Connection, document_id: i64) -> Result<usize> {
    let (new_edges, total_found) = discover_local_citations_for_doc(conn, document_id)?;
    persist_discovered_citations(conn, document_id, &new_edges)?;
    Ok(total_found)
}

/// Reader-first variant of `refresh_local_citations_for_doc` that avoids locking `db.writer()`
/// unless newly discovered citation edges actually need to be inserted.
pub fn refresh_local_citations_on_db(
    db: &crate::db::Database,
    document_id: i64,
) -> Result<usize> {
    let (new_edges, total_found) = {
        let r = db.reader();
        discover_local_citations_for_doc(&r, document_id)?
    };
    if !new_edges.is_empty() {
        let w = db.writer();
        persist_discovered_citations(&w, document_id, &new_edges)?;
    }
    Ok(total_found)
}

pub(super) type BriefDocTuple = (i64, String, String, Option<i64>, String);

pub(super) fn hydrate_brief_docs(
    conn: &Connection,
    doc_ids: &[i64],
) -> Result<HashMap<i64, BriefDocTuple>> {
    let mut out = HashMap::new();
    if doc_ids.is_empty() {
        return Ok(out);
    }
    for chunk in doc_ids.chunks(500) {
        let ph = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT d.id, MIN(f.id), d.title,
                    COALESCE(
                        (SELECT GROUP_CONCAT(
                            CASE WHEN TRIM(given_name) = '' THEN family_name
                                 WHEN TRIM(family_name) = '' THEN given_name
                                 ELSE family_name || ', ' || given_name END,
                            '; '
                         )
                         FROM (
                            SELECT family_name, given_name
                            FROM document_authors
                            WHERE document_id = d.id
                            ORDER BY role ASC, position ASC
                         )),
                        NULLIF(d.authors_norm_summary, ''),
                        ''
                    ),
                    d.year, d.work_type
             FROM documents d
             JOIN files f ON f.document_id = d.id
             WHERE d.id IN ({ph})
             GROUP BY d.id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::ToSql> =
            chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
        let rows = stmt.query_map(refs.as_slice(), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, String>(5)?,
                ),
            ))
        })?;
        for r in rows {
            let (did, tuple) = r?;
            out.insert(did, tuple);
        }
    }
    Ok(out)
}

pub(super) type DocMscAndTags = (HashMap<i64, String>, HashMap<i64, Vec<String>>);

/// Batch-hydrates primary MSC2020 code and free tags for a set of document IDs (for citation graph filtering).
pub(super) fn hydrate_doc_msc_and_tags(conn: &Connection, doc_ids: &[i64]) -> Result<DocMscAndTags> {
    let mut msc_map: HashMap<i64, String> = HashMap::new();
    let mut tags_map: HashMap<i64, Vec<String>> = HashMap::new();
    if doc_ids.is_empty() {
        return Ok((msc_map, tags_map));
    }

    for chunk in doc_ids.chunks(500) {
        let ph = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let refs: Vec<&dyn rusqlite::ToSql> =
            chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();

        let sql_msc = format!(
            "SELECT id, msc_primary FROM documents WHERE id IN ({ph}) AND msc_primary IS NOT NULL AND TRIM(msc_primary) != ''"
        );
        let mut stmt_msc = conn.prepare(&sql_msc)?;
        let rows_msc = stmt_msc.query_map(refs.as_slice(), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for r in rows_msc {
            let (did, code) = r?;
            msc_map.insert(did, code);
        }

        let sql_tags = format!(
            "SELECT dt.document_id, t.name
             FROM document_tags dt
             JOIN tags t ON t.id = dt.tag_id
             WHERE dt.document_id IN ({ph})
             ORDER BY t.name ASC"
        );
        let mut stmt_tags = conn.prepare(&sql_tags)?;
        let rows_tags = stmt_tags.query_map(refs.as_slice(), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        for r in rows_tags {
            let (did, name) = r?;
            tags_map.entry(did).or_default().push(name);
        }
    }

    Ok((msc_map, tags_map))
}
