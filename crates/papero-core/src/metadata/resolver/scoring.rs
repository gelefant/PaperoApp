use super::context::GatheredDocContext;
use crate::metadata::extract::looks_like_garbage_title;
use crate::metadata::models::{
    clean_author_surname, clean_metadata_text, BibliographicAuthor, BibliographicRecord,
    CandidateMatch, WorkType,
};
use crate::metadata::mrlookup::{
    compute_title_similarity, is_erratum_or_review_mismatch, normalize_title_words, pair_title_sim,
    significant_title_tokens, significant_title_words_vec, titles_represent_same_work,
};
use crate::text_norm::normalize_math_text;

/// Checks whether a candidate title represents a complete ("total") positive match against
/// `query_title` (excluding short/generic titles, part-number mismatches, and errata/reviews).
/// Returns `Some(true)` on exact normalized equality and `Some(false)` on a near-exact OCR match.
pub(super) fn is_total_title_match(query_title: &str, rec: &BibliographicRecord) -> Option<bool> {
    if looks_like_garbage_title(query_title) || rec.title.trim().is_empty() {
        return None;
    }
    if is_erratum_or_review_mismatch(query_title, &rec.title) {
        return None;
    }
    let q_clean = clean_metadata_text(query_title);
    let r_clean = clean_metadata_text(&rec.title);
    let q_norm = normalize_title_words(&q_clean);
    let r_norm = normalize_title_words(&r_clean);
    let q_sig = significant_title_tokens(&q_norm).len();
    if q_sig < 3 || q_norm.len() < 18 {
        return None;
    }
    if q_norm == r_norm {
        return Some(true);
    }

    let (full_sim, _, _) = compute_title_similarity(query_title, &rec.title);
    let pair_sim = pair_title_sim(&q_norm, &r_norm);
    if q_sig < 4 || q_norm.len() < 24 || pair_sim < 0.975 || full_sim < 0.985 {
        return None;
    }
    let q_toks: Vec<&str> = q_norm.split_whitespace().collect();
    let r_toks: Vec<&str> = r_norm.split_whitespace().collect();
    if q_toks.len().abs_diff(r_toks.len()) > 1 {
        return None;
    }
    fn short_toks<'a>(toks: &[&'a str]) -> Vec<&'a str> {
        toks.iter().copied().filter(|t| t.len() < 3).collect()
    }
    if short_toks(&q_toks) != short_toks(&r_toks) {
        return None;
    }
    Some(false)
}

pub(super) enum TotalTitlePick {
    Match(Box<CandidateMatch>),
    AmbiguousCollision,
    None,
}

pub(super) fn pick_unambiguous_total_title_match(
    query_title: &str,
    hits: &[CandidateMatch],
    ctx: &GatheredDocContext,
) -> TotalTitlePick {
    let mut verified: Vec<(bool, &CandidateMatch)> = hits
        .iter()
        .filter_map(|cand| {
            let exact = is_total_title_match(query_title, &cand.record)?;
            verify_candidate_against_context(cand, ctx).then_some((exact, cand))
        })
        .collect();
    if verified.is_empty() {
        return TotalTitlePick::None;
    }
    verified.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| {
                record_completeness_score(&b.1.record)
                    .cmp(&record_completeness_score(&a.1.record))
            })
            .then_with(|| b.1.score.total_cmp(&a.1.score))
    });
    let (best_exact, best) = verified[0];
    let has_collision = verified.iter().skip(1).any(|(other_exact, other)| {
        (!best_exact || *other_exact) && !is_same_work(&best.record, &other.record)
    });
    if has_collision {
        TotalTitlePick::AmbiguousCollision
    } else {
        TotalTitlePick::Match(Box::new(best.clone()))
    }
}

/// Strictly transitive scalar tie-breaking score (`score + up to 0.0154 completeness bonus`)
/// so `slice::sort_by` always observes a total order and can never panic in `driftsort`.
pub(super) fn candidate_rank_key(c: &CandidateMatch) -> f32 {
    let comp = record_completeness_score(&c.record).clamp(0, 22) as f32;
    c.score + comp * 0.0007
}

pub(super) fn absorb_hits(
    mut hits: Vec<CandidateMatch>,
    ctx: &GatheredDocContext,
    best_certain: &mut Option<CandidateMatch>,
    all_candidates: &mut Vec<CandidateMatch>,
) {
    for h in &mut hits {
        h.score *= context_verification_factor(h, ctx);
    }
    hits.sort_by(|a, b| {
        candidate_rank_key(b)
            .total_cmp(&candidate_rank_key(a))
            .then_with(|| {
                record_completeness_score(&b.record).cmp(&record_completeness_score(&a.record))
            })
            .then_with(|| b.score.total_cmp(&a.score))
    });

    if let Some(top) = hits.first() {
        let second_distinct = hits
            .iter()
            .skip(1)
            .chain(all_candidates.iter())
            .filter(|cand| !is_same_work(&top.record, &cand.record))
            .max_by(|a, b| a.score.total_cmp(&b.score));
        if is_high_confidence(top, second_distinct) {
            *best_certain = Some(top.clone());
        } else {
            all_candidates.extend(hits);
        }
    }
}

pub(super) fn is_high_confidence(top: &CandidateMatch, second_distinct: Option<&CandidateMatch>) -> bool {
    if top.score >= 0.98 {
        return true;
    }
    let gap = second_distinct.map(|s| top.score - s.score).unwrap_or(1.0);
    if top.score >= 0.95 {
        return gap >= 0.02;
    }
    if top.score >= 0.90 {
        return gap >= 0.03;
    }
    if top.score >= 0.85 {
        return gap >= 0.08;
    }
    if top.score >= 0.80 {
        return gap >= 0.14;
    }
    false
}

pub(super) fn record_completeness_score(rec: &BibliographicRecord) -> i32 {
    let mut pts = 0;
    if rec.work_type != WorkType::Misc {
        pts += 3;
    }
    if !rec.authors.is_empty() {
        pts += 3;
        if rec.authors.len() >= 2 {
            pts += 1;
        }
    }
    if rec
        .journal_full
        .as_deref()
        .or(rec.journal_abbrev.as_deref())
        .or(rec.booktitle.as_deref())
        .is_some_and(|j| {
            let low = j.to_ascii_lowercase();
            !low.is_empty()
                && low != "corr"
                && !low.contains("arxiv")
                && !low.contains("ssrn")
                && !low.contains("preprint")
        })
    {
        pts += 4;
    }
    if rec.volume.is_some() {
        pts += 2;
    }
    if rec.pages.is_some() {
        pts += 2;
    }
    if rec.doi.as_deref().is_some_and(|d| !d.starts_with("10.48550/")) {
        pts += 2;
    }
    if rec.mr_number.is_some() {
        pts += 3;
    }
    if rec.zbl_number.is_some() {
        pts += 2;
    }
    if rec.msc_primary.is_some() {
        pts += 1;
    }
    pts
}

pub(super) fn is_same_work(a: &BibliographicRecord, b: &BibliographicRecord) -> bool {
    if let (Some(da), Some(db)) = (a.doi.as_deref(), b.doi.as_deref()) {
        if !da.is_empty() && da == db {
            return true;
        }
    }
    if !titles_represent_same_work(&a.title, &b.title) {
        return false;
    }
    if a.authors.is_empty() || b.authors.is_empty() {
        if a.authors.is_empty() != b.authors.is_empty() {
            let both_non_arxiv_distinct_doi = matches!(
                (a.doi.as_deref(), b.doi.as_deref()),
                (Some(da), Some(db))
                    if !da.is_empty()
                        && !db.is_empty()
                        && da != db
                        && !da.starts_with("10.48550/")
                        && !db.starts_with("10.48550/")
            );
            let year_far =
                matches!((a.year, b.year), (Some(ya), Some(yb)) if (ya - yb).abs() > 1);
            if both_non_arxiv_distinct_doi || year_far || a.work_type != b.work_type {
                return false;
            }
        }
        return true;
    }
    authors_share_surname(&a.authors, &b.authors)
}

pub(super) fn authors_share_surname(a: &[BibliographicAuthor], b: &[BibliographicAuthor]) -> bool {
    for aa in a {
        let sa = normalize_math_text(&aa.family_name);
        if sa.len() < 2 {
            continue;
        }
        for bb in b {
            let sb = normalize_math_text(&bb.family_name);
            if sb.len() < 2 {
                continue;
            }
            if sa == sb || strsim::jaro_winkler(&sa, &sb) >= 0.88 {
                return true;
            }
        }
    }
    false
}

pub(super) fn word_stem_without_last_char(w: &str) -> Option<&str> {
    if w.chars().count() < 6 {
        return None;
    }
    let (last_char_idx, _) = w.char_indices().next_back()?;
    w.get(..last_char_idx).filter(|stem| !stem.is_empty())
}

/// Estimates the page count represented by an article's `pages` field:
/// - `"84"` or `"888"` (single page number) -> `Some(1)`
/// - `"84--86"` / `"84-86"` / `"84–86"` -> `Some(3)`
/// - `"20150202, 16"` or `"e12345, 16 pp."` (electronic ID + page count) -> `Some(16)`
pub(super) fn parsed_article_page_count(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Electronic article ID + explicit page count (e.g. "20150202, 16" or "Paper No. 12, 14 pp.")
    if let Some((_, tail)) = trimmed.rsplit_once(',') {
        let count_digits: String = tail
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = count_digits.parse::<u32>() {
            if n > 0 && n <= 2000 {
                return Some(n);
            }
        }
    }
    // Normalize unicode dashes to ASCII hyphen and parse "start-end" or single page "888"
    let normalized = trimmed.replace(['–', '—', '−'], "-");
    let parts: Vec<&str> = normalized
        .split('-')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() == 1 && parts[0].chars().all(|c| c.is_ascii_digit()) {
        return Some(1);
    }
    if parts.len() == 2 {
        let a_str: String = parts[0].chars().filter(|c| c.is_ascii_digit()).collect();
        let b_str: String = parts[1].chars().filter(|c| c.is_ascii_digit()).collect();
        if let (Ok(a), Ok(b)) = (a_str.parse::<u32>(), b_str.parse::<u32>()) {
            if b >= a {
                return Some(b - a + 1);
            }
            // Handle abbreviated end page like "577--85" -> 585
            if b_str.len() < a_str.len() {
                let prefix = &a_str[..a_str.len() - b_str.len()];
                if let Ok(expanded) = format!("{prefix}{b_str}").parse::<u32>() {
                    if expanded >= a {
                        return Some(expanded - a + 1);
                    }
                }
            }
        }
    }
    None
}

/// Penalizes or rejects `@article` candidates (especially 1–3 page book reviews on JSTOR/Crossref
/// or short survey articles) when the local document is a locked `@book` or a long monograph.
pub(super) fn book_vs_article_factor(cand: &CandidateMatch, ctx: &GatheredDocContext) -> f32 {
    let rec = &cand.record;
    if rec.work_type != WorkType::Article {
        return 1.0;
    }
    let doc_is_book = ctx.locked_book || ctx.ids.looks_like_book || ctx.page_count >= 80;
    if !doc_is_book {
        return 1.0;
    }

    let span = rec.pages.as_deref().and_then(parsed_article_page_count);
    let is_short_review = span.is_some_and(|n| n <= 3);
    let is_jstor_review = rec
        .publisher
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case("jstor"))
        && span.is_some_and(|n| n <= 6);
    if is_short_review || is_jstor_review {
        return 0.25;
    }

    if ctx.locked_book {
        return 0.40;
    }

    let is_much_shorter_than_book =
        ctx.page_count >= 120 && span.is_some_and(|n| n <= 40 && n.saturating_mul(3) < ctx.page_count);
    if is_much_shorter_than_book {
        return 0.40;
    }

    1.0
}

pub(super) fn verify_candidate_against_context(cand: &CandidateMatch, ctx: &GatheredDocContext) -> bool {
    context_verification_factor(cand, ctx) >= 0.99
}

pub(super) fn context_verification_factor(cand: &CandidateMatch, ctx: &GatheredDocContext) -> f32 {
    let rec = &cand.record;
    let book_factor = book_vs_article_factor(cand, ctx);
    if book_factor < 0.99 {
        return book_factor;
    }

    // 1. In guided mode, never accept a completely unrelated author when the user locked or explicitly queried by author
    if ctx.is_guided
        && (ctx.locked_authors || ctx.strict_author_filter)
        && !ctx.ids.heuristic_authors.is_empty()
    {
        let locked_surnames: Vec<String> = ctx
            .ids
            .heuristic_authors
            .iter()
            .filter_map(|a| clean_author_surname(a))
            .map(|s| normalize_math_text(&s))
            .filter(|s| s.len() >= 2)
            .collect();
        if !locked_surnames.is_empty() && !rec.authors.is_empty() {
            let matched = locked_surnames.iter().any(|ls| {
                rec.authors.iter().any(|ra| {
                    let rs = normalize_math_text(&ra.family_name);
                    !rs.is_empty()
                        && (rs == *ls
                            || rs.contains(ls.as_str())
                            || ls.contains(rs.as_str())
                            || strsim::jaro_winkler(&rs, ls) >= 0.86)
                })
            });
            if !matched {
                return 0.35;
            }
        }
        return 1.0;
    }

    if ctx.is_guided {
        return 1.0;
    }

    // 2. Zotero-style PDF front-matter cross-check in automatic mode
    let Some(ref vtxt) = ctx.verify_text else {
        return 1.0;
    };
    let v_words: Vec<&str> = vtxt.split_whitespace().collect();
    if v_words.len() < 12 {
        return 1.0;
    };

    let author_in_pdf = if rec.authors.is_empty() {
        false
    } else {
        rec.authors.iter().any(|au| {
            let fam_norm = normalize_math_text(&au.family_name);
            let tokens: Vec<&str> = fam_norm.split_whitespace().collect();
            let has_long_tok = tokens.iter().any(|tok| tok.chars().count() >= 3);
            tokens.into_iter().any(|tok| {
                let len = tok.chars().count();
                if len >= 3 {
                    vtxt.contains(tok)
                        || v_words
                            .iter()
                            .any(|vw| vw.chars().count() >= 4 && strsim::jaro_winkler(vw, tok) >= 0.91)
                } else if !has_long_tok && len == 2 {
                    v_words.contains(&tok)
                } else {
                    false
                }
            })
        })
    };

    let sig_words = significant_title_words_vec(&rec.title);
    let matched_title_words = sig_words
        .iter()
        .filter(|w| {
            vtxt.contains(w.as_str())
                || word_stem_without_last_char(w).is_some_and(|stem| vtxt.contains(stem))
                || v_words
                    .iter()
                    .any(|vw| vw.chars().count() >= 5 && strsim::jaro_winkler(vw, w) >= 0.91)
        })
        .count();
    let title_ratio = if sig_words.is_empty() {
        1.0
    } else {
        (matched_title_words as f32) / (sig_words.len() as f32)
    };

    // Exact identifier match (DOI / arXiv / MR / Zbl): guard against footnote-citation DOIs on page 1
    if cand.score >= 0.985 {
        if vtxt.len() >= 140 {
            return if author_in_pdf || matched_title_words >= 2 || title_ratio >= 0.45 {
                1.0
            } else {
                0.35
            };
        }
        return 1.0;
    }

    if !sig_words.is_empty() && title_ratio < 0.45 && matched_title_words < 4 {
        return 0.35;
    }

    if rec.authors.is_empty() && rec.work_type != WorkType::Book {
        return 0.78;
    }

    // Heuristic Title / Author match: keep exact title-only matches as confirmable candidates when
    // no author was extracted from the PDF/filename/DB, while keeping auto-accept conservative.
    if !rec.authors.is_empty() && !author_in_pdf {
        let q_title_opt = ctx.ids.heuristic_title.as_deref().or(ctx.db_title.as_deref());
        let exact_title_unverified_author = !ctx.locked_authors
            && ctx.ids.heuristic_authors.is_empty()
            && q_title_opt.is_some_and(|qt| is_total_title_match(qt, rec).is_some())
            && !sig_words.is_empty()
            && matched_title_words >= 3
            && title_ratio >= 0.85;
        return if exact_title_unverified_author {
            0.80
        } else {
            0.35
        };
    }

    1.0
}
