use super::PreprintPublishedNotice;
use crate::error::Result;
use crate::metadata::extract::extract_doi_from_text;
use crate::metadata::models::{normalize_arxiv_base_id, normalize_doi, normalize_mr_digits};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

struct PreprintDocRow {
    arxiv_raw: Option<String>,
    doi_raw: Option<String>,
    mr_raw: Option<String>,
    cached_notice_json: Option<String>,
    title_norm: String,
}

struct PreprintSiblingRow {
    doi: Option<String>,
    mr: Option<String>,
    journal: Option<String>,
    year: Option<i64>,
    title: String,
}

/// Checks if an arXiv preprint in the library has a published journal version with DOI/MR
/// based on sibling library records or cached bibliographic API payloads (zero extra network calls).
pub fn detect_preprint_published_notice(
    conn: &Connection,
    document_id: i64,
) -> Result<Option<PreprintPublishedNotice>> {
    let row = conn
        .query_row(
            "SELECT arxiv_id, doi, mr_number, published_notice_json, title_norm
             FROM documents WHERE id = ?1",
            params![document_id],
            |r| {
                Ok(PreprintDocRow {
                    arxiv_raw: r.get(0)?,
                    doi_raw: r.get(1)?,
                    mr_raw: r.get(2)?,
                    cached_notice_json: r.get(3)?,
                    title_norm: r.get(4)?,
                })
            },
        )
        .optional()?;
    let Some(PreprintDocRow {
        arxiv_raw,
        doi_raw,
        mr_raw,
        cached_notice_json,
        title_norm,
    }) = row
    else {
        return Ok(None);
    };

    let Some(arxiv_base) = arxiv_raw.as_deref().and_then(normalize_arxiv_base_id) else {
        return Ok(None);
    };

    // Already has a non-arXiv published DOI or an MR number -> not an unpublished preprint!
    let has_published_doi = doi_raw
        .as_deref()
        .and_then(normalize_doi)
        .is_some_and(|d| !d.starts_with("10.48550/arxiv."));
    let has_mr = mr_raw.as_deref().is_some_and(|s| !s.trim().is_empty());
    if has_published_doi || has_mr {
        return Ok(None);
    }

    if let Some(json) = cached_notice_json.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Ok(parsed) = serde_json::from_str::<PreprintPublishedNotice>(json) {
            return Ok(Some(parsed));
        }
    }

    // 1. Check sibling record in the local library sharing the same arXiv ID
    let sibling = conn
        .query_row(
            "SELECT doi, mr_number, COALESCE(journal_abbrev, journal_full), year, title
             FROM documents
             WHERE id != ?1
               AND LOWER(COALESCE(arxiv_id, '')) = ?2
               AND (
                    (doi IS NOT NULL AND LOWER(doi) NOT LIKE '10.48550/arxiv.%')
                    OR mr_number IS NOT NULL
               )
             LIMIT 1",
            params![document_id, arxiv_base],
            |r| {
                Ok(PreprintSiblingRow {
                    doi: r.get(0)?,
                    mr: r.get(1)?,
                    journal: r.get(2)?,
                    year: r.get(3)?,
                    title: r.get(4)?,
                })
            },
        )
        .optional()?;
    if let Some(PreprintSiblingRow {
        doi,
        mr,
        journal,
        year,
        title,
    }) = sibling
    {
        return Ok(Some(PreprintPublishedNotice {
            doi,
            mr_number: mr,
            journal,
            year,
            title: Some(title),
            source: "library".to_string(),
        }));
    }

    // 2. Check cached arXiv Atom XML (`<arxiv:doi>`)
    let cached_arxiv_xml = load_cached_body(conn, "arxiv", &format!("arxiv:{arxiv_base}"))?
        .or(load_cached_body(conn, "arxiv", &format!("id:{arxiv_base}"))?);
    if let Some(xml) = cached_arxiv_xml {
        if let Some(doi) = extract_xml_tag_value(&xml, "arxiv:doi").and_then(|d| normalize_doi(&d)) {
            if !doi.starts_with("10.48550/arxiv.") {
                let journal = extract_xml_tag_value(&xml, "arxiv:journal_ref");
                return Ok(Some(PreprintPublishedNotice {
                    doi: Some(doi),
                    mr_number: None,
                    journal,
                    year: None,
                    title: None,
                    source: "arxiv".to_string(),
                }));
            }
        }
    }

    // 3. Check cached Semantic Scholar entry for `arxiv:<id>`
    if let Some(body) = load_cached_body(conn, "semanticscholar", &format!("arxiv:{arxiv_base}"))? {
        if let Ok(v) = serde_json::from_str::<Value>(&body) {
            let doi = v
                .get("externalIds")
                .and_then(|e| e.get("DOI"))
                .and_then(Value::as_str)
                .and_then(normalize_doi)
                .filter(|d| !d.starts_with("10.48550/arxiv."));
            if doi.is_some() {
                let journal = v
                    .get("journal")
                    .and_then(|j| j.get("name"))
                    .and_then(Value::as_str)
                    .or_else(|| v.get("venue").and_then(Value::as_str))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let year = v.get("year").and_then(Value::as_i64);
                let title = v.get("title").and_then(Value::as_str).map(ToOwned::to_owned);
                return Ok(Some(PreprintPublishedNotice {
                    doi,
                    mr_number: None,
                    journal,
                    year,
                    title,
                    source: "semanticscholar".to_string(),
                }));
            }
        }
    }

    // 4. Check cached OpenAlex search/title entry for this title
    if !title_norm.trim().is_empty() {
        for key in [format!("q:{title_norm}"), format!("ts:{title_norm}")] {
            if let Some(body) = load_cached_body(conn, "openalex", &key)? {
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    if let Some(items) = v.get("results").and_then(Value::as_array) {
                        for item in items.iter().take(3) {
                            let doi = item
                                .get("doi")
                                .and_then(Value::as_str)
                                .and_then(normalize_doi)
                                .filter(|d| !d.starts_with("10.48550/arxiv."));
                            let mentions_arxiv = item
                                .get("locations")
                                .and_then(Value::as_array)
                                .is_some_and(|locs| {
                                    locs.iter().any(|l| {
                                        l.get("landing_page_url")
                                            .and_then(Value::as_str)
                                            .is_some_and(|u| u.to_ascii_lowercase().contains(&arxiv_base))
                                    })
                                });
                            if doi.is_some() && mentions_arxiv {
                                let journal = item
                                    .get("primary_location")
                                    .and_then(|pl| pl.get("source"))
                                    .and_then(|s| s.get("display_name"))
                                    .and_then(Value::as_str)
                                    .map(ToOwned::to_owned);
                                let year = item.get("publication_year").and_then(Value::as_i64);
                                let title = item.get("title").and_then(Value::as_str).map(ToOwned::to_owned);
                                return Ok(Some(PreprintPublishedNotice {
                                    doi,
                                    mr_number: None,
                                    journal,
                                    year,
                                    title,
                                    source: "openalex".to_string(),
                                }));
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. Also check pending metadata candidates for a published DOI / MR!
    let mut cand_stmt = conn.prepare(
        "SELECT source, candidate_json FROM metadata_candidates
         WHERE document_id = ?1 ORDER BY match_score DESC LIMIT 5",
    )?;
    let cand_rows = cand_stmt.query_map(params![document_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in cand_rows {
        let (src, cjson) = row?;
        if let Ok(rec) = serde_json::from_str::<crate::metadata::models::BibliographicRecord>(&cjson)
        {
            let doi = rec
                .doi
                .as_deref()
                .and_then(normalize_doi)
                .filter(|d| !d.starts_with("10.48550/arxiv."));
            let mr = rec.mr_number.as_deref().and_then(normalize_mr_digits);
            if doi.is_some() || mr.is_some() {
                return Ok(Some(PreprintPublishedNotice {
                    doi,
                    mr_number: mr,
                    journal: rec.journal_abbrev.or(rec.journal_full),
                    year: rec.year,
                    title: Some(rec.title),
                    source: src,
                }));
            }
        }
    }

    // 6. Check if a non-arXiv DOI appeared inside cached zbMATH / MRLookup by arXiv
    if let Some(body) = load_cached_body(conn, "zbmath", &format!("arxiv:{arxiv_base}"))? {
        if let Some(doi) = extract_doi_from_text(&body).filter(|d| !d.starts_with("10.48550/arxiv.")) {
            return Ok(Some(PreprintPublishedNotice {
                doi: Some(doi),
                mr_number: None,
                journal: None,
                year: None,
                title: None,
                source: "zbmath".to_string(),
            }));
        }
    }

    Ok(None)
}

fn load_cached_body(conn: &Connection, source: &str, key: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT response_body FROM metadata_http_cache
         WHERE source = ?1 AND lookup_key = ?2 AND status_code < 400",
        params![source, key],
        |r| r.get(0),
    )
    .optional()
    .map_err(Into::into)
}

fn extract_xml_tag_value(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start_tag = xml.find(&open)?;
    let content_start = xml[start_tag..].find('>')? + start_tag + 1;
    let content_end = xml[content_start..].find(&close)? + content_start;
    let val = xml[content_start..content_end].trim();
    (!val.is_empty()).then(|| val.to_string())
}
