use super::citations::{
    hydrate_brief_docs, load_library_id_lookup, ref_arxiv_re, ref_doi_re, ref_mr_re,
};
use super::CitationLinkItem;
use crate::error::Result;
use crate::metadata::models::{normalize_arxiv_base_id, normalize_doi, normalize_mr_digits};
use crate::text_norm::normalize_math_text;
use regex::Regex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingClassicCiter {
    pub document_id: i64,
    pub title: String,
    pub year: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingClassicItem {
    pub title: String,
    pub authors: String,
    pub year: Option<i64>,
    pub venue: Option<String>,
    /// `"paper"` | `"book"`
    pub work_category: String,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub isbn: Option<String>,
    pub cited_by_count: usize,
    pub citing_docs: Vec<MissingClassicCiter>,
}

#[derive(Default)]
struct MissingRefAgg {
    title: String,
    authors: String,
    year: Option<i64>,
    venue: Option<String>,
    is_book_votes: usize,
    is_paper_votes: usize,
    doi: Option<String>,
    arxiv_id: Option<String>,
    isbn: Option<String>,
    citers: HashSet<i64>,
}

pub(super) fn looks_like_book_reference(
    has_isbn: bool,
    has_article_title: bool,
    volume_title: Option<&str>,
    journal_title: Option<&str>,
    venue: Option<&str>,
    title: &str,
) -> bool {
    if has_isbn {
        return true;
    }
    if !has_article_title && volume_title.is_some_and(|s| !s.trim().is_empty()) && journal_title.is_none() {
        return true;
    }
    let combined = format!(
        "{} {}",
        title.to_ascii_lowercase(),
        venue.unwrap_or("").to_ascii_lowercase()
    );
    const BOOK_MARKERS: &[&str] = &[
        "graduate texts in mathematics",
        "lecture notes in mathematics",
        "grundlehren der mathematischen",
        "cambridge university press",
        "oxford university press",
        "princeton university press",
        "american mathematical society",
        "springer-verlag",
        "springer verlag",
        "academic press",
        "birkhäuser",
        "birkhauser",
        "wiley",
        "addison-wesley",
        "mcgraw-hill",
        "chelsea publishing",
        "dover publications",
        "monograph",
        "textbook",
        "2nd ed",
        "3rd ed",
        "second edition",
        "third edition",
    ];
    BOOK_MARKERS.iter().any(|m| combined.contains(m))
}

fn ref_isbn_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\bISBN(?:-1[03])?:?\s*([0-9Xx][0-9Xx -]{8,16}[0-9Xx])\b").unwrap())
}

fn contains_word_subslice(haystack: &[String], needle: &[String]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn extract_all_years_from_str(raw: &str) -> HashSet<i64> {
    let mut out = HashSet::new();
    let bytes = raw.as_bytes();
    for win in bytes.windows(4) {
        if win.iter().all(|b| b.is_ascii_digit()) {
            if let Ok(s) = std::str::from_utf8(win) {
                if let Ok(y) = s.parse::<i64>() {
                    if (1700..=2100).contains(&y) {
                        out.insert(y);
                    }
                }
            }
        }
    }
    out
}

/// Resolves a raw bibliography entry snippet (extracted near a PDF internal `\cite{...}` target)
/// against the local library offline (`< 5 ms`), returning the matching owned [`CitationLinkItem`]
/// when a high-confidence match exists (DOI, arXiv, MR, ISBN-10/13, or title + author + year).
pub fn resolve_citation_snippet_in_library(
    conn: &Connection,
    citing_document_id: Option<i64>,
    snippet: &str,
) -> Result<Option<CitationLinkItem>> {
    let trimmed = snippet.trim();
    if trimmed.len() < 8 {
        return Ok(None);
    }
    let bounded: String = trimmed.chars().take(1600).collect();

    let finish = |doc_id: i64, source: &str| -> Result<Option<CitationLinkItem>> {
        if citing_document_id == Some(doc_id) {
            return Ok(None);
        }
        let mut map = hydrate_brief_docs(conn, &[doc_id])?;
        let Some((file_id, title, authors_summary, year, _)) = map.remove(&doc_id) else {
            return Ok(None);
        };
        if file_id <= 0 {
            return Ok(None);
        }
        Ok(Some(CitationLinkItem {
            document_id: doc_id,
            file_id,
            title,
            authors_summary,
            year,
            source: source.to_string(),
        }))
    };

    // 1. Exact identifier matching (DOI / book-chapter DOI stem, arXiv, MR, ISBN-10/13/ISBN-9)
    let lut = load_library_id_lookup(conn)?;
    for m in ref_doi_re().find_iter(&bounded) {
        if let Some(d) = normalize_doi(m.as_str()) {
            let hit = lut
                .by_doi
                .get(&d)
                .copied()
                .or_else(|| doi_book_stem(&d).and_then(|stem| lut.by_doi.get(&stem).copied()));
            if let Some(doc_id) = hit {
                if let Some(item) = finish(doc_id, "doi")? {
                    return Ok(Some(item));
                }
            }
        }
    }
    for cap in ref_arxiv_re().captures_iter(&bounded) {
        if let Some(ax) = normalize_arxiv_base_id(&cap[1]) {
            if let Some(&doc_id) = lut.by_arxiv.get(&ax) {
                if let Some(item) = finish(doc_id, "arxiv")? {
                    return Ok(Some(item));
                }
            }
        }
    }
    for cap in ref_mr_re().captures_iter(&bounded) {
        if let Some(mr) = normalize_mr_digits(&cap[1]) {
            if let Some(&doc_id) = lut.by_mr.get(&mr) {
                if let Some(item) = finish(doc_id, "mr")? {
                    return Ok(Some(item));
                }
            }
        }
    }
    for cap in ref_isbn_re().captures_iter(&bounded) {
        if let Some(norm_isbn) = normalize_isbn_digits(&cap[1]) {
            let core9 = isbn9_core(&norm_isbn);
            let mut stmt = conn.prepare(
                "SELECT id, isbn FROM documents WHERE isbn IS NOT NULL AND TRIM(isbn) != ''",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for r in rows {
                let (doc_id, raw_doc_isbn) = r?;
                if let Some(doc_isbn) = normalize_isbn_digits(&raw_doc_isbn) {
                    let same = doc_isbn == norm_isbn
                        || (core9.is_some() && isbn9_core(&doc_isbn) == core9);
                    if same {
                        if let Some(item) = finish(doc_id, "isbn")? {
                            return Ok(Some(item));
                        }
                    }
                }
            }
        }
    }

    // 2. Fuzzy structured match against local library titles + author surnames + years
    //    (boosted by pre-linked `document_citations` edges when present).
    let snippet_words = tokenize_alnum_words(&bounded);
    if snippet_words.len() < 3 {
        return Ok(None);
    }
    let snippet_word_set: HashSet<&str> = snippet_words.iter().map(String::as_str).collect();
    let snippet_years = extract_all_years_from_str(&bounded);

    let known_cited: HashSet<i64> = if let Some(cid) = citing_document_id {
        let mut stmt =
            conn.prepare("SELECT cited_doc_id FROM document_citations WHERE citing_doc_id = ?1")?;
        let rows = stmt.query_map(params![cid], |r| r.get::<_, i64>(0))?;
        rows.filter_map(std::result::Result::ok).collect()
    } else {
        HashSet::new()
    };

    let mut stmt = conn.prepare(
        "SELECT d.id, d.title, d.year, d.work_type, d.authors_norm_summary
         FROM documents d
         WHERE EXISTS (SELECT 1 FROM files f WHERE f.document_id = d.id)",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;

    let mut best: Option<(i32, i64, &'static str)> = None;

    for row in rows {
        let (doc_id, doc_title, doc_year, work_type, authors_summary) = row?;
        if citing_document_id == Some(doc_id) {
            continue;
        }
        let mut title_words = tokenize_alnum_words(&doc_title);
        if title_words.len() >= 2 && is_leading_article(&title_words[0]) {
            title_words.remove(0);
        }
        if title_words.is_empty() {
            continue;
        }

        // Prevent Part I / Part II / Part III / Part IV cross-matching in BOTH directions
        let part_conflict = ["ii", "iii", "iv", "v", "vi"].iter().any(|pt| {
            title_words.iter().any(|w| w == pt) != snippet_word_set.contains(pt)
        }) || (title_words.last().is_some_and(|w| w == "i") && !snippet_word_set.contains("i"));
        if part_conflict {
            continue;
        }

        let sig_words: Vec<&str> = title_words
            .iter()
            .map(String::as_str)
            .filter(|w| w.len() >= 3 && !is_title_stopword(w))
            .collect();
        if sig_words.is_empty() {
            continue;
        }

        let matched_sig = sig_words
            .iter()
            .filter(|&&w| snippet_word_set.contains(w))
            .count();

        let contiguous = contains_word_subslice(&snippet_words, &title_words);
        let title_char_len: usize = title_words.iter().map(String::len).sum();
        let high_sig_overlap = sig_words.len() >= 4
            && matched_sig + usize::from(sig_words.len() >= 6) >= sig_words.len();

        if !contiguous && !high_sig_overlap {
            continue;
        }

        // Check author surname match using precomputed `authors_norm_summary`, falling back to
        // `document_authors` only for the rare title-matched candidate whose summary is empty.
        let effective_authors = if !authors_summary.trim().is_empty() {
            authors_summary
        } else {
            let mut ast = conn.prepare_cached(
                "SELECT family_name FROM document_authors WHERE document_id = ?1 AND role = 'author'",
            )?;
            let names: Vec<String> = ast
                .query_map(params![doc_id], |r| r.get::<_, String>(0))?
                .filter_map(std::result::Result::ok)
                .collect();
            names.join(" ")
        };
        let author_tokens: Vec<String> = tokenize_alnum_words(&effective_authors)
            .into_iter()
            .filter(|w| w.len() >= 3)
            .collect();
        let has_authors = !author_tokens.is_empty();
        let author_matched = author_tokens
            .iter()
            .any(|a| snippet_word_set.contains(a.as_str()));

        // Check year compatibility
        let year_delta: Option<i64> = match (doc_year, snippet_years.is_empty()) {
            (Some(dy), false) => snippet_years.iter().map(|sy| (sy - dy).abs()).min(),
            _ => None,
        };
        let is_book = work_type == "book";
        let year_ok = match year_delta {
            Some(d) => d <= if is_book { 15 } else { 2 },
            None => true,
        };
        if !year_ok {
            continue;
        }

        let in_doc_citations = known_cited.contains(&doc_id);

        // Require sufficient corroborating evidence for short titles
        let accepted = if title_words.len() >= 4 && contiguous {
            author_matched || year_delta.is_some_and(|d| d <= 1) || in_doc_citations || !has_authors
        } else if contiguous && title_words.len() >= 2 && title_char_len >= 11 {
            author_matched && (year_delta.is_some() || in_doc_citations || is_book)
        } else {
            high_sig_overlap && author_matched && (year_delta.is_some() || in_doc_citations)
        };
        if !accepted {
            continue;
        }

        let mut score: i32 = (matched_sig.min(12) as i32) * 4;
        if contiguous {
            score += 80 + (title_words.len().min(10) as i32) * 3;
        }
        if in_doc_citations {
            score += 45;
        }
        if author_matched {
            score += 35;
        }
        if let Some(d) = year_delta {
            if d == 0 {
                score += 25;
            } else if d <= 2 {
                score += 12;
            }
        }

        let src = if in_doc_citations {
            "citation_graph"
        } else {
            "bibliography_match"
        };
        if best.as_ref().is_none_or(|(best_score, _, _)| score > *best_score) {
            best = Some((score, doc_id, src));
        }
    }

    if let Some((_, doc_id, src)) = best {
        return finish(doc_id, src);
    }
    Ok(None)
}

fn clean_ref_title(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(['.', ',', ';', '"', '\'']).to_string()
}

fn extract_year_from_str(raw: &str) -> Option<i64> {
    let bytes = raw.as_bytes();
    for win in bytes.windows(4) {
        if win.iter().all(|b| b.is_ascii_digit()) {
            if let Ok(s) = std::str::from_utf8(win) {
                if let Ok(y) = s.parse::<i64>() {
                    if (1700..=2100).contains(&y) {
                        return Some(y);
                    }
                }
            }
        }
    }
    None
}

fn normalize_isbn_digits(raw: &str) -> Option<String> {
    let digits: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if digits.len() == 10 || digits.len() == 13 {
        Some(digits)
    } else {
        None
    }
}

/// Extracts the shared 9-digit ISBN core connecting ISBN-10 (`0387900519` -> `038790051`)
/// and 978-prefixed ISBN-13 (`9780387900513` -> `038790051`).
fn isbn9_core(normalized_isbn: &str) -> Option<String> {
    if normalized_isbn.len() == 10 {
        Some(normalized_isbn[..9].to_string())
    } else if normalized_isbn.len() == 13 && normalized_isbn.starts_with("978") {
        Some(normalized_isbn[3..12].to_string())
    } else {
        None
    }
}

/// Strips common book-chapter DOI suffixes (e.g. `10.1007/978-3-642-66282-9_4` -> `10.1007/978-3-642-66282-9`).
fn doi_book_stem(doi: &str) -> Option<String> {
    let (prefix, suffix) = doi.rsplit_once('_')?;
    if !suffix.is_empty() && suffix.len() <= 4 && suffix.bytes().all(|b| b.is_ascii_digit()) && prefix.contains('/') {
        Some(prefix.to_string())
    } else {
        None
    }
}

fn html_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]{1,32}>").unwrap())
}

fn tex_cmd_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\\[a-zA-Z]+\*?").unwrap())
}

fn strip_markup(raw: &str) -> String {
    let no_html = html_tag_re().replace_all(raw, " ");
    let no_tex = tex_cmd_re().replace_all(&no_html, " ");
    no_tex.into_owned()
}

fn tokenize_alnum_words(raw: &str) -> Vec<String> {
    let stripped = strip_markup(raw);
    let norm = normalize_math_text(&stripped);
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in norm.chars() {
        if ch.is_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn is_leading_article(w: &str) -> bool {
    matches!(w, "a" | "an" | "the" | "le" | "la" | "les" | "der" | "die" | "das" | "il" | "lo")
}

fn is_title_stopword(w: &str) -> bool {
    matches!(
        w,
        "the"
            | "and"
            | "for"
            | "with"
            | "from"
            | "that"
            | "this"
            | "into"
            | "over"
            | "under"
            | "des"
            | "les"
            | "une"
            | "sur"
            | "dans"
            | "pour"
            | "avec"
            | "der"
            | "die"
            | "das"
            | "und"
            | "von"
            | "zur"
            | "mit"
            | "del"
            | "dei"
            | "degli"
            | "della"
            | "delle"
            | "con"
            | "per"
            | "edition"
            | "second"
            | "third"
            | "fourth"
            | "revised"
            | "2nd"
            | "3rd"
            | "4th"
    )
}

fn clean_canonical_words(raw_words: &[String]) -> Vec<String> {
    let mut slice = raw_words;
    if slice.len() >= 3 && is_leading_article(&slice[0]) {
        slice = &slice[1..];
    }
    let mut out: Vec<String> = slice.to_vec();
    // Strip trailing edition markers like "2nd ed", "second edition", "3rd edition"
    while out.len() >= 3 {
        let last = out[out.len() - 1].as_str();
        let prev = out[out.len() - 2].as_str();
        if matches!(last, "ed" | "edn" | "edition")
            && matches!(
                prev,
                "1st" | "2nd" | "3rd" | "4th" | "5th" | "first" | "second" | "third" | "fourth" | "fifth" | "revised" | "rev" | "corrected"
            )
        {
            out.truncate(out.len() - 2);
        } else {
            break;
        }
    }
    out
}

fn parse_part_num_token(tok: &str) -> Option<&'static str> {
    match tok {
        "1" | "i" => Some("1"),
        "2" | "ii" => Some("2"),
        "3" | "iii" => Some("3"),
        "4" | "iv" => Some("4"),
        "5" | "v" => Some("5"),
        "6" | "vi" => Some("6"),
        "7" | "vii" => Some("7"),
        "8" | "viii" => Some("8"),
        _ => None,
    }
}

/// Detects explicit multi-part / multi-volume suffixes (e.g. "Part II", "Vol. 2", trailing "II"/"III")
/// so Part I and Part II of a paper/book by the same author are never conflated.
fn extract_part_marker(words: &[String]) -> Option<&'static str> {
    for win in words.windows(2) {
        if matches!(win[0].as_str(), "part" | "pt" | "vol" | "volume" | "tome" | "band" | "book") {
            if let Some(n) = parse_part_num_token(&win[1]) {
                return Some(n);
            }
        }
    }
    if words.len() >= 3 {
        if let Some(last) = words.last() {
            if matches!(last.as_str(), "ii" | "iii" | "iv" | "v" | "vi") {
                return parse_part_num_token(last);
            }
        }
    }
    None
}

fn part_markers_compatible(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => x == y,
        (Some(x), None) | (None, Some(x)) => x == "1",
        (None, None) => true,
    }
}

fn significant_word_set(words: &[String]) -> HashSet<String> {
    words
        .iter()
        .filter(|w| w.len() >= 3 && !is_title_stopword(w) && !w.bytes().all(|b| b.is_ascii_digit()))
        .cloned()
        .collect()
}

fn primary_title_before_colon(raw: &str) -> Option<String> {
    let head = raw.split(':').next()?.trim();
    if head.len() == raw.trim().len() {
        return None;
    }
    let words = clean_canonical_words(&tokenize_alnum_words(head));
    let joined = words.join(" ");
    if words.len() >= 2 && joined.len() >= 10 {
        Some(joined)
    } else {
        None
    }
}

fn contains_contiguous_subslice(haystack: &[String], needle: &[String]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn total_words_chars(words: &[String]) -> usize {
    words.iter().map(|w| w.len()).sum()
}

fn extract_surname_tokens(raw: &str) -> HashSet<String> {
    tokenize_alnum_words(raw)
        .into_iter()
        .filter(|w| {
            w.len() >= 3
                && !w.bytes().all(|b| b.is_ascii_digit())
                && !matches!(
                    w.as_str(),
                    "and" | "van" | "von" | "der" | "den" | "del" | "della" | "des" | "les" | "eds" | "editor" | "editors" | "etal"
                )
        })
        .collect()
}

struct OwnedDocEntry {
    words: Vec<String>,
    sig_words: HashSet<String>,
    part_marker: Option<&'static str>,
    surnames: HashSet<String>,
    heuristic_words: Vec<String>,
    heuristic_word_set: HashSet<String>,
    year: Option<i64>,
}

#[derive(Default)]
struct OwnedDocMatcher {
    dois: HashSet<String>,
    doi_stems: HashSet<String>,
    arxivs: HashSet<String>,
    mrs: HashSet<String>,
    isbns: HashSet<String>,
    isbn9_cores: HashSet<String>,
    docs: Vec<OwnedDocEntry>,
    by_canon_title: HashMap<String, Vec<usize>>,
    by_primary_title: HashMap<String, Vec<usize>>,
    by_surname: HashMap<String, Vec<usize>>,
    by_word: HashMap<String, Vec<usize>>,
}

struct RefCheckInput<'a> {
    title: &'a str,
    authors: &'a str,
    unstructured: Option<&'a str>,
    year: Option<i64>,
    doi: Option<&'a str>,
    arxiv_id: Option<&'a str>,
    isbn: Option<&'a str>,
    mr: Option<&'a str>,
}

struct OwnedMatcherBuild {
    matcher: OwnedDocMatcher,
    doc_by_doi: HashMap<String, i64>,
    doc_by_arxiv: HashMap<String, i64>,
    citer_meta: HashMap<i64, (String, Option<i64>)>,
}

impl OwnedDocMatcher {
    fn from_db(conn: &Connection) -> Result<OwnedMatcherBuild> {
        let mut matcher = Self::default();
        let mut doc_by_doi: HashMap<String, i64> = HashMap::new();
        let mut doc_by_arxiv: HashMap<String, i64> = HashMap::new();
        let mut citer_meta: HashMap<i64, (String, Option<i64>)> = HashMap::new();

        // Load structured surnames per document from `document_authors`.
        let mut authors_by_doc: HashMap<i64, HashSet<String>> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "SELECT document_id, family_name FROM document_authors WHERE TRIM(family_name) != ''",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows.flatten() {
                let (did, fam) = row;
                let entry = authors_by_doc.entry(did).or_default();
                for tok in extract_surname_tokens(&fam) {
                    entry.insert(tok);
                }
            }
        }

        // Load file basenames per document so unenriched heuristic files (`Evans - PDE.pdf`) still match.
        let mut file_stems_by_doc: HashMap<i64, Vec<String>> = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT document_id, rel_path FROM files")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows.flatten() {
                let (did, rel) = row;
                let fname = rel.rsplit(['/', '\\']).next().unwrap_or(&rel);
                let stem = fname
                    .rsplit_once('.')
                    .map(|(s, _)| s)
                    .unwrap_or(fname)
                    .trim();
                if !stem.is_empty() {
                    file_stems_by_doc.entry(did).or_default().push(stem.to_string());
                }
            }
        }

        let mut stmt = conn.prepare(
            "SELECT id, title, authors_norm_summary, year, doi, arxiv_id, isbn, mr_number
             FROM documents",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })?;

        for row in rows {
            let (id, title, authors_summary, year, doi, arxiv, isbn, mr) = row?;
            citer_meta.insert(id, (title.clone(), year));

            if let Some(d) = doi.as_deref().and_then(normalize_doi) {
                if let Some(stem) = doi_book_stem(&d) {
                    matcher.doi_stems.insert(stem);
                }
                matcher.dois.insert(d.clone());
                doc_by_doi.entry(d).or_insert(id);
            }
            if let Some(ax) = arxiv.as_deref().and_then(normalize_arxiv_base_id) {
                matcher.arxivs.insert(ax.clone());
                doc_by_arxiv.entry(ax).or_insert(id);
            }
            if let Some(ib) = isbn.as_deref().and_then(normalize_isbn_digits) {
                if let Some(core) = isbn9_core(&ib) {
                    matcher.isbn9_cores.insert(core);
                }
                matcher.isbns.insert(ib);
            }
            if let Some(m) = mr.as_deref().and_then(normalize_mr_digits) {
                matcher.mrs.insert(m);
            }

            let raw_words = tokenize_alnum_words(&title);
            let words = clean_canonical_words(&raw_words);
            let canon_title = words.join(" ");
            let sig_words = significant_word_set(&words);
            let part_marker = extract_part_marker(&raw_words);

            let mut surnames = authors_by_doc.remove(&id).unwrap_or_default();
            if surnames.is_empty() && !authors_summary.trim().is_empty() {
                for seg in authors_summary.split([';', ',']) {
                    let seg_t = seg.trim();
                    if !seg_t.is_empty() {
                        for tok in extract_surname_tokens(seg_t) {
                            surnames.insert(tok);
                        }
                    }
                }
            }

            let mut heuristic_words = raw_words.clone();
            if let Some(stems) = file_stems_by_doc.remove(&id) {
                for stem in stems {
                    heuristic_words.extend(tokenize_alnum_words(&stem));
                }
            }
            let heuristic_word_set: HashSet<String> = heuristic_words.iter().cloned().collect();

            let idx = matcher.docs.len();
            if !canon_title.is_empty() {
                matcher.by_canon_title.entry(canon_title).or_default().push(idx);
            }
            if let Some(prim) = primary_title_before_colon(&title) {
                matcher.by_primary_title.entry(prim).or_default().push(idx);
            }
            for s in &surnames {
                matcher.by_surname.entry(s.clone()).or_default().push(idx);
            }
            for w in &sig_words {
                if w.len() >= 4 {
                    matcher.by_word.entry(w.clone()).or_default().push(idx);
                }
            }
            if surnames.is_empty() {
                for w in &heuristic_word_set {
                    if w.len() >= 4 && !is_title_stopword(w) {
                        let list = matcher.by_word.entry(w.clone()).or_default();
                        if list.last().copied() != Some(idx) {
                            list.push(idx);
                        }
                    }
                }
            }

            matcher.docs.push(OwnedDocEntry {
                words,
                sig_words,
                part_marker,
                surnames,
                heuristic_words,
                heuristic_word_set,
                year,
            });
        }

        Ok(OwnedMatcherBuild {
            matcher,
            doc_by_doi,
            doc_by_arxiv,
            citer_meta,
        })
    }

    fn is_owned(&self, r: &RefCheckInput<'_>) -> bool {
        // 1. Canonical identifier checks (DOI + chapter stem, arXiv, ISBN-10/13, MR)
        if let Some(d) = r.doi {
            if self.dois.contains(d) || self.doi_stems.contains(d) {
                return true;
            }
            if let Some(stem) = doi_book_stem(d) {
                if self.dois.contains(&stem) || self.doi_stems.contains(&stem) {
                    return true;
                }
            }
        }
        if let Some(ax) = r.arxiv_id {
            if self.arxivs.contains(ax) {
                return true;
            }
        }
        if let Some(ib) = r.isbn {
            if self.isbns.contains(ib) {
                return true;
            }
            if let Some(core) = isbn9_core(ib) {
                if self.isbn9_cores.contains(&core) {
                    return true;
                }
            }
        }
        if let Some(m) = r.mr {
            if self.mrs.contains(m) {
                return true;
            }
        }

        let raw_title_words = tokenize_alnum_words(r.title);
        let ref_words = clean_canonical_words(&raw_title_words);
        let ref_canon = ref_words.join(" ");
        if ref_canon.len() < 4 {
            return false;
        }
        let ref_sig = significant_word_set(&ref_words);
        let ref_part = extract_part_marker(&raw_title_words);

        let mut ref_author_tokens = extract_surname_tokens(r.authors);
        let mut full_ref_words = raw_title_words.clone();
        if let Some(unstr) = r.unstructured {
            let u_words = tokenize_alnum_words(unstr);
            for w in &u_words {
                if w.len() >= 3 && self.by_surname.contains_key(w) {
                    ref_author_tokens.insert(w.clone());
                }
            }
            full_ref_words = u_words;
        } else {
            for w in &raw_title_words {
                if w.len() >= 3 && self.by_surname.contains_key(w) {
                    ref_author_tokens.insert(w.clone());
                }
            }
        }

        // 2. Exact canonical title match (protects short single-word titles by requiring author match)
        if let Some(indices) = self.by_canon_title.get(&ref_canon) {
            let strong_title = ref_words.len() >= 2 && ref_canon.len() >= 10;
            for &idx in indices {
                let doc = &self.docs[idx];
                if !part_markers_compatible(doc.part_marker, ref_part) {
                    continue;
                }
                let shares_author = !ref_author_tokens.is_empty()
                    && doc.surnames.iter().any(|s| ref_author_tokens.contains(s));
                let author_conflict = !ref_author_tokens.is_empty()
                    && !doc.surnames.is_empty()
                    && !shares_author
                    && ref_words.len() <= 3;
                if shares_author || (strong_title && !author_conflict) {
                    return true;
                }
            }
        }

        // 3. Primary title before `:` (matches book/paper with or without subtitle)
        let ref_primary = primary_title_before_colon(r.title);
        let primary_candidates: &[String] = match ref_primary {
            Some(ref p) => std::slice::from_ref(p),
            None => std::slice::from_ref(&ref_canon),
        };
        for pkey in primary_candidates {
            if let Some(indices) = self.by_primary_title.get(pkey) {
                for &idx in indices {
                    let doc = &self.docs[idx];
                    if !part_markers_compatible(doc.part_marker, ref_part) {
                        continue;
                    }
                    let shares_author = doc.surnames.iter().any(|s| ref_author_tokens.contains(s));
                    let year_close = match (doc.year, r.year) {
                        (Some(a), Some(b)) => (a - b).abs() <= 2,
                        _ => false,
                    };
                    if shares_author
                        || year_close
                        || (doc.surnames.is_empty() && ref_author_tokens.is_empty() && pkey.len() >= 16)
                    {
                        return true;
                    }
                }
            }
        }
        // Also check when ref has a subtitle and library doc only has the primary title
        if let Some(ref ref_prim) = ref_primary {
            if let Some(indices) = self.by_canon_title.get(ref_prim) {
                for &idx in indices {
                    let doc = &self.docs[idx];
                    if !part_markers_compatible(doc.part_marker, ref_part) {
                        continue;
                    }
                    let shares_author = doc.surnames.iter().any(|s| ref_author_tokens.contains(s));
                    let year_close = match (doc.year, r.year) {
                        (Some(a), Some(b)) => (a - b).abs() <= 2,
                        _ => false,
                    };
                    if shares_author || year_close {
                        return true;
                    }
                }
            }
        }

        // 4. Same-author title containment / high token overlap (catches Crossref `unstructured` citations,
        //    edition suffixes, subtitle omissions, minor punctuation/wording variants).
        if !ref_author_tokens.is_empty() {
            let mut seen_docs: HashSet<usize> = HashSet::new();
            for tok in &ref_author_tokens {
                let Some(indices) = self.by_surname.get(tok) else {
                    continue;
                };
                for &idx in indices {
                    if !seen_docs.insert(idx) {
                        continue;
                    }
                    let doc = &self.docs[idx];
                    if !part_markers_compatible(doc.part_marker, ref_part) {
                        continue;
                    }
                    // Contiguous subslice in either direction (e.g. "algebraic geometry" inside
                    // "r hartshorne algebraic geometry gtm 52 springer 1977", or "functional analysis"
                    // inside "functional analysis an introduction").
                    if doc.words.len() >= 2
                        && total_words_chars(&doc.words) >= 9
                        && (contains_contiguous_subslice(&full_ref_words, &doc.words)
                            || contains_contiguous_subslice(&ref_words, &doc.words))
                    {
                        return true;
                    }
                    if ref_words.len() >= 2
                        && total_words_chars(&ref_words) >= 9
                        && contains_contiguous_subslice(&doc.words, &ref_words)
                    {
                        return true;
                    }
                    // Token overlap for slightly reworded / abbreviated titles by the same author
                    if doc.sig_words.len() >= 2 && ref_sig.len() >= 2 {
                        let inter = doc.sig_words.intersection(&ref_sig).count();
                        let union = doc.sig_words.len() + ref_sig.len() - inter;
                        let min_len = doc.sig_words.len().min(ref_sig.len());
                        if inter >= 2
                            && ((inter * 100 >= union * 68)
                                || (inter * 100 >= min_len * 85 && min_len >= 2))
                        {
                            return true;
                        }
                    }
                }
            }
        }

        // 5. High title-token overlap (catches missing-author citations and unenriched heuristic files
        //    such as `Evans - Partial Differential Equations.pdf`).
        let full_ref_sig = significant_word_set(&full_ref_words);
        let mut cand_hits: HashMap<usize, usize> = HashMap::new();
        let mut query_words: Vec<&String> = full_ref_sig.iter().filter(|w| w.len() >= 4).collect();
        query_words.sort_by_key(|w| self.by_word.get(*w).map_or(0, Vec::len));
        for w in query_words.into_iter().take(8) {
            if let Some(indices) = self.by_word.get(w) {
                if indices.len() > 250 {
                    continue;
                }
                for &idx in indices {
                    *cand_hits.entry(idx).or_insert(0) += 1;
                }
            }
        }

        for (idx, shared_rare) in cand_hits {
            if shared_rare < 2 {
                continue;
            }
            let doc = &self.docs[idx];
            if !part_markers_compatible(doc.part_marker, ref_part) {
                continue;
            }

            // Unenriched local file whose filename/title contains both the cited author surname and title
            if doc.surnames.is_empty() {
                if !ref_author_tokens.is_empty()
                    && ref_author_tokens.iter().any(|s| doc.heuristic_word_set.contains(s))
                    && ref_words.len() >= 2
                    && total_words_chars(&ref_words) >= 9
                {
                    if contains_contiguous_subslice(&doc.heuristic_words, &ref_words) {
                        return true;
                    }
                    let inter = ref_sig
                        .iter()
                        .filter(|w| doc.heuristic_word_set.contains(*w))
                        .count();
                    if inter >= 2 && inter * 100 >= ref_sig.len() * 85 {
                        return true;
                    }
                }
                // Also match Crossref unstructured strings directly against heuristic title/filename words
                if doc.words.len() >= 3
                    && total_words_chars(&doc.words) >= 14
                    && contains_contiguous_subslice(&full_ref_words, &doc.words)
                {
                    return true;
                }
                if doc.sig_words.len() >= 3 {
                    let inter = doc.sig_words.intersection(&full_ref_sig).count();
                    if inter >= 3 && inter * 100 >= doc.sig_words.len() * 85 {
                        return true;
                    }
                }
            }

            // Very strong multi-word title similarity even without matching author fields
            if doc.sig_words.len() >= 3 && ref_sig.len() >= 3 {
                let inter = doc.sig_words.intersection(&ref_sig).count();
                let union = doc.sig_words.len() + ref_sig.len() - inter;
                let min_len = doc.sig_words.len().min(ref_sig.len());
                let author_conflict = !ref_author_tokens.is_empty()
                    && !doc.surnames.is_empty()
                    && !doc.surnames.iter().any(|s| ref_author_tokens.contains(s));
                if !author_conflict
                    && ((inter >= 3 && inter * 100 >= union * 82)
                        || (inter >= 4 && inter * 100 >= min_len * 90))
                {
                    return true;
                }
            }
        }

        false
    }
}

/// Aggregates the most-cited works referenced by documents in the user's library (via already-cached
/// Crossref and Semantic Scholar payloads, zero extra network calls) that are NOT yet owned locally.
/// `category`: `None` / `"all"` | `"paper"` | `"book"`.
pub fn find_missing_cited_classics(
    conn: &Connection,
    category: Option<&str>,
    limit: usize,
) -> Result<Vec<MissingClassicItem>> {
    let cap = limit.clamp(1, 100);
    let cat_filter = match category.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("paper") => Some("paper"),
        Some("book") => Some("book"),
        _ => None,
    };

    let OwnedMatcherBuild {
        matcher: owned_matcher,
        doc_by_doi,
        doc_by_arxiv,
        citer_meta,
    } = OwnedDocMatcher::from_db(conn)?;

    if doc_by_doi.is_empty() && doc_by_arxiv.is_empty() {
        return Ok(Vec::new());
    }

    let mut agg_map: HashMap<String, MissingRefAgg> = HashMap::new();

    let mut record_ref = |citing_doc_id: i64,
                          title_raw: &str,
                          authors_raw: &str,
                          unstructured_raw: Option<&str>,
                          year: Option<i64>,
                          venue: Option<String>,
                          doi: Option<String>,
                          arxiv_id: Option<String>,
                          isbn: Option<String>,
                          mr: Option<String>,
                          is_book: bool| {
        let title = clean_ref_title(title_raw);
        if title.len() < 4 {
            return;
        }
        let check = RefCheckInput {
            title: &title,
            authors: authors_raw,
            unstructured: unstructured_raw,
            year,
            doi: doi.as_deref(),
            arxiv_id: arxiv_id.as_deref(),
            isbn: isbn.as_deref(),
            mr: mr.as_deref(),
        };
        if owned_matcher.is_owned(&check) {
            return;
        }
        let title_norm = clean_canonical_words(&tokenize_alnum_words(&title)).join(" ");
        if title_norm.len() < 4 {
            return;
        }

        let key = if let Some(ref d) = doi {
            format!("doi:{d}")
        } else if let Some(ref ib) = isbn {
            if let Some(core) = isbn9_core(ib) {
                format!("isbn9:{core}")
            } else {
                format!("isbn:{ib}")
            }
        } else if let Some(ref ax) = arxiv_id {
            format!("arxiv:{ax}")
        } else {
            let short: String = title_norm.chars().take(72).collect();
            format!("t:{short}:{}", year.unwrap_or(0))
        };

        let entry = agg_map.entry(key).or_default();
        if entry.title.len() < title.len() {
            entry.title = title;
        }
        let au = authors_raw.trim();
        if entry.authors.len() < au.len() {
            entry.authors = au.to_string();
        }
        if entry.year.is_none() {
            entry.year = year;
        }
        if entry.venue.is_none() {
            entry.venue = venue;
        }
        if entry.doi.is_none() {
            entry.doi = doi;
        }
        if entry.arxiv_id.is_none() {
            entry.arxiv_id = arxiv_id;
        }
        if entry.isbn.is_none() {
            entry.isbn = isbn;
        }
        if is_book {
            entry.is_book_votes += 1;
        } else {
            entry.is_paper_votes += 1;
        }
        entry.citers.insert(citing_doc_id);
    };

    // Scan cached Crossref & Semantic Scholar payloads matching library docs.
    let mut stmt = conn.prepare(
        "SELECT source, lookup_key, response_body
         FROM metadata_http_cache
         WHERE source IN ('crossref', 'semanticscholar')
           AND status_code < 400",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;

    for row in rows.flatten() {
        let (source, lookup_key, body) = row;
        let Ok(v) = serde_json::from_str::<Value>(&body) else {
            continue;
        };

        if source == "crossref" {
            // Collect `(citing_doc_id, reference_array)` from BOTH direct `doi:` payloads (`message.reference`)
            // and title-search list payloads (`message.items[].reference` matched by item DOI).
            let mut cr_batches: Vec<(i64, &[Value])> = Vec::new();
            if let Some(d) = lookup_key.strip_prefix("doi:").and_then(normalize_doi) {
                if let Some(&cid) = doc_by_doi.get(&d) {
                    if let Some(refs) = v
                        .get("message")
                        .and_then(|m| m.get("reference"))
                        .and_then(Value::as_array)
                    {
                        cr_batches.push((cid, refs.as_slice()));
                    }
                }
            }
            if let Some(items) = v
                .get("message")
                .and_then(|m| m.get("items"))
                .and_then(Value::as_array)
            {
                for item in items {
                    let Some(d) = item.get("DOI").and_then(Value::as_str).and_then(normalize_doi) else {
                        continue;
                    };
                    let Some(&cid) = doc_by_doi.get(&d) else {
                        continue;
                    };
                    if let Some(refs) = item.get("reference").and_then(Value::as_array) {
                        cr_batches.push((cid, refs.as_slice()));
                    }
                }
            }

            for (citing_id, refs) in cr_batches {
                for r in refs {
                    let unstructured = r
                        .get("unstructured")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let doi = r
                        .get("DOI")
                        .and_then(Value::as_str)
                        .and_then(normalize_doi)
                        .or_else(|| {
                            unstructured.and_then(|u| {
                                ref_doi_re().find(u).and_then(|m| normalize_doi(m.as_str()))
                            })
                        });
                    let arxiv_id = unstructured.and_then(|u| {
                        ref_arxiv_re()
                            .captures(u)
                            .and_then(|c| c.get(1))
                            .and_then(|m| normalize_arxiv_base_id(m.as_str()))
                    });
                    let mr = unstructured.and_then(|u| {
                        ref_mr_re()
                            .captures(u)
                            .and_then(|c| c.get(1))
                            .and_then(|m| normalize_mr_digits(m.as_str()))
                    });
                    let isbn = r
                        .get("ISBN")
                        .and_then(Value::as_str)
                        .and_then(normalize_isbn_digits);
                    let article_title = r
                        .get("article-title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let volume_title = r
                        .get("volume-title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let journal_title = r
                        .get("journal-title")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let author = r.get("author").and_then(Value::as_str).unwrap_or("").trim();
                    let year = r
                        .get("year")
                        .and_then(Value::as_str)
                        .and_then(extract_year_from_str)
                        .or_else(|| r.get("year").and_then(Value::as_i64));

                    let title_owned: String = if let Some(t) = article_title.or(volume_title) {
                        t.to_string()
                    } else if let Some(u) = unstructured {
                        u.chars().take(140).collect()
                    } else {
                        continue;
                    };
                    let venue = journal_title
                        .or(if article_title.is_some() { volume_title } else { None })
                        .or_else(|| r.get("series-title").and_then(Value::as_str))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let is_book = looks_like_book_reference(
                        isbn.is_some(),
                        article_title.is_some(),
                        volume_title,
                        journal_title,
                        venue.as_deref(),
                        &title_owned,
                    );
                    let eff_year = year.or_else(|| unstructured.and_then(extract_year_from_str));
                    record_ref(
                        citing_id,
                        &title_owned,
                        author,
                        unstructured,
                        eff_year,
                        venue,
                        doi,
                        arxiv_id,
                        isbn,
                        mr,
                        is_book,
                    );
                }
            }
        } else if source == "semanticscholar" {
            let citing_doc_id = if let Some(d) = lookup_key.strip_prefix("doi:").and_then(normalize_doi) {
                doc_by_doi.get(&d).copied()
            } else if let Some(ax) = lookup_key
                .strip_prefix("arxiv:")
                .and_then(normalize_arxiv_base_id)
            {
                doc_by_arxiv.get(&ax).copied()
            } else {
                None
            };
            let Some(citing_id) = citing_doc_id else {
                continue;
            };
            let Some(refs) = v.get("references").and_then(Value::as_array) else {
                continue;
            };
            for r in refs {
                let Some(title) = r
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let ext = r.get("externalIds");
                let doi = ext
                    .and_then(|e| e.get("DOI"))
                    .and_then(Value::as_str)
                    .and_then(normalize_doi);
                let arxiv_id = ext
                    .and_then(|e| e.get("ArXiv"))
                    .and_then(Value::as_str)
                    .and_then(normalize_arxiv_base_id);
                let year = r.get("year").and_then(Value::as_i64);
                let venue = r
                    .get("venue")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let authors = r
                    .get("authors")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|a| a.get("name").and_then(Value::as_str))
                            .take(4)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                let pub_types_book = r
                    .get("publicationTypes")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .any(|t| t.eq_ignore_ascii_case("Book"))
                    });
                let is_book = pub_types_book
                    || looks_like_book_reference(
                        false,
                        true,
                        None,
                        venue.as_deref(),
                        venue.as_deref(),
                        title,
                    );
                record_ref(
                    citing_id,
                    title,
                    &authors,
                    None,
                    year,
                    venue,
                    doi,
                    arxiv_id,
                    None,
                    None,
                    is_book,
                );
            }
        }
    }

    let mut items: Vec<MissingClassicItem> = agg_map
        .into_values()
        .filter_map(|agg| {
            // Re-check aggregated record against library (in case author/title/IDs were split across citations)
            let final_check = RefCheckInput {
                title: &agg.title,
                authors: &agg.authors,
                unstructured: None,
                year: agg.year,
                doi: agg.doi.as_deref(),
                arxiv_id: agg.arxiv_id.as_deref(),
                isbn: agg.isbn.as_deref(),
                mr: None,
            };
            if owned_matcher.is_owned(&final_check) {
                return None;
            }
            let work_category = if agg.is_book_votes > agg.is_paper_votes {
                "book"
            } else {
                "paper"
            };
            if let Some(want) = cat_filter {
                if work_category != want {
                    return None;
                }
            }
            let mut citing_docs: Vec<MissingClassicCiter> = agg
                .citers
                .iter()
                .filter_map(|did| {
                    citer_meta.get(did).map(|(title, year)| MissingClassicCiter {
                        document_id: *did,
                        title: title.clone(),
                        year: *year,
                    })
                })
                .collect();
            citing_docs.sort_by(|a, b| a.title.cmp(&b.title));
            let cited_by_count = citing_docs.len();
            if cited_by_count == 0 {
                return None;
            }
            Some(MissingClassicItem {
                title: agg.title,
                authors: agg.authors,
                year: agg.year,
                venue: agg.venue,
                work_category: work_category.to_string(),
                doi: agg.doi,
                arxiv_id: agg.arxiv_id,
                isbn: agg.isbn,
                cited_by_count,
                citing_docs,
            })
        })
        .collect();

    items.sort_by(|a, b| {
        b.cited_by_count
            .cmp(&a.cited_by_count)
            .then_with(|| a.year.unwrap_or(9999).cmp(&b.year.unwrap_or(9999)))
            .then_with(|| a.title.cmp(&b.title))
    });
    items.truncate(cap);
    Ok(items)
}
