use super::batch::clear_metadata_jobs_for_doc;
use super::context::{
    build_guided_context_from_hints, gather_document_context_async, GatheredDocContext,
};
use super::merge::{
    apply_extracted_identifiers_to_doc, apply_record_respecting_locks,
    is_document_metadata_verified, load_locked_fields,
};
use super::scoring::{
    absorb_hits, candidate_rank_key, context_verification_factor, is_same_work,
    pick_unambiguous_total_title_match, record_completeness_score,
    verify_candidate_against_context, TotalTitlePick,
};
use super::{GuidedSearchHints, MetadataLookupScope, ResolveOutcome, WaterfallClients};
use crate::config::{normalize_metadata_source_priority, AppConfig};
use crate::db::Database;
use crate::error::{CoreError, Result};
use crate::metadata::extract::looks_like_garbage_title;
use crate::metadata::journal_abbrev::{
    apply_iso4_journal_fallback, is_preprint_or_generic_venue, journal_name_needing_abbrev,
    looks_abbreviated_journal, normalize_record_curated_journal, normalize_record_journals_locally,
};
use crate::metadata::models::{
    clean_metadata_text, BibliographicRecord, CandidateMatch, ExtractedIdentifiers, WorkType,
};
use crate::metadata::mrlookup::{
    compute_title_similarity, normalize_title_words, significant_title_tokens,
    titles_represent_same_work,
};
use futures_util::FutureExt;
use rusqlite::params;
use std::collections::HashSet;
use std::panic::AssertUnwindSafe;

/// Resolves metadata for a document via the configurable waterfall:
/// 1. AMS MRLookup (MathSciNet)
/// 3. Crossref (polite/public adaptive)
/// 4. arXiv API
/// 5. Open Library (books only, strict 1 req/s cached)
pub async fn resolve_document_metadata(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    document_id: i64,
    scope: MetadataLookupScope,
) -> Result<ResolveOutcome> {
    resolve_document_metadata_with_hints(db, clients, config, document_id, scope, None).await
}

pub async fn resolve_document_metadata_with_hints(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    document_id: i64,
    scope: MetadataLookupScope,
    hints: Option<GuidedSearchHints>,
) -> Result<ResolveOutcome> {
    match AssertUnwindSafe(resolve_document_metadata_inner(
        db,
        clients,
        config,
        document_id,
        scope,
        hints,
    ))
    .catch_unwind()
    .await
    {
        Ok(res) => res,
        Err(payload) => {
            let panic_msg = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic payload");
            tracing::error!(
                document_id,
                panic = %panic_msg,
                "unexpected panic while resolving bibliographic metadata"
            );
            Err(CoreError::Network(format!(
                "internal error while resolving metadata for document {document_id}: {panic_msg}"
            )))
        }
    }
}

async fn resolve_document_metadata_inner(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    document_id: i64,
    scope: MetadataLookupScope,
    hints: Option<GuidedSearchHints>,
) -> Result<ResolveOutcome> {
    let verified = {
        let r = db.reader();
        is_document_metadata_verified(&r, document_id)?
    };
    if verified {
        let w = db.writer();
        let _ = clear_metadata_jobs_for_doc(&w, document_id);
        return Ok(ResolveOutcome {
            document_id,
            status: "verified_locked".to_string(),
            source: None,
            candidates_count: 0,
        });
    }

    let ctx = if let Some(h) = hints {
        build_guided_context_from_hints(db, document_id, h)?
    } else {
        gather_document_context_async(db, config, document_id, scope).await?
    };
    let mut working_ids = ctx.ids.clone();
    if !ctx.is_guided {
        let w = db.writer();
        apply_extracted_identifiers_to_doc(&w, document_id, &working_ids, None)?;
    }

    if !config.network_lookups_enabled {
        return Ok(ResolveOutcome {
            document_id,
            status: "offline_only".to_string(),
            source: None,
            candidates_count: 0,
        });
    }

    let allow_mrlookup = match scope {
        MetadataLookupScope::SingleRecordUserAction => config.mrlookup_enabled_single,
        MetadataLookupScope::BulkBackgroundScan => config.mrlookup_enabled_bulk,
    };

    let mut all_candidates: Vec<CandidateMatch> = Vec::new();
    let mut best_certain: Option<CandidateMatch> = None;

    let ordered_sources = normalize_metadata_source_priority(&config.metadata_source_priority);

    // Identifier Bridge (Zotero-inspired, zero external non-public services):
    // When a PDF has an explicit DOI, Elsevier PII, or arXiv ID on front pages/filename, resolve its
    // exact canonical Title + Author first so prioritized math sources without DOI endpoints (like MRLookup #1)
    // receive clean queries AND any footnote-citation ID failing front-matter verification is discarded.
    let mut bridge_record: Option<BibliographicRecord> = None;
    let mut bridge_hit: Option<CandidateMatch> = None;
    if let Some(doi_val) = working_ids
        .doi
        .clone()
        .filter(|d| !d.starts_with("10.48550/"))
    {
        let mut doi_hit = if config.crossref_enabled {
            clients
                .crossref
                .lookup_exact_doi(db, &doi_val)
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        if doi_hit.is_none() && config.openalex_enabled {
            doi_hit = clients
                .openalex
                .lookup_exact_doi(db, &doi_val)
                .await
                .ok()
                .flatten();
        }
        if doi_hit.is_none() && (config.crossref_enabled || config.datacite_enabled) {
            doi_hit = clients
                .crossref
                .lookup_doi_content_negotiation(db, &doi_val)
                .await
                .ok()
                .flatten();
        }
        if let Some(hit) = doi_hit {
            if verify_candidate_against_context(&hit, &ctx) {
                enrich_working_ids_from_bridge(&mut working_ids, &hit.record, &ctx);
                bridge_record = Some(hit.record.clone());
                bridge_hit = Some(hit);
            } else if !ctx.is_guided {
                // The extracted DOI belonged to a cited paper (e.g. page-1 footnote) rather than this PDF!
                working_ids.doi = None;
                let w = db.writer();
                let _ = w.execute(
                    "UPDATE documents SET doi = NULL WHERE id = ?1 AND COALESCE(metadata_source, 'heuristic') = 'heuristic'",
                    params![document_id],
                );
            }
        }
    }

    if bridge_record.is_none() && config.crossref_enabled {
        if let Some(pii_val) = working_ids.pii.clone() {
            if let Ok(Some(pii_hit)) = clients.crossref.lookup_alternative_id(db, &pii_val).await {
                if verify_candidate_against_context(&pii_hit, &ctx) {
                    enrich_working_ids_from_bridge(&mut working_ids, &pii_hit.record, &ctx);
                    if working_ids.doi.is_none() {
                        working_ids.doi = pii_hit.record.doi.clone();
                    }
                    bridge_record = Some(pii_hit.record.clone());
                    bridge_hit = Some(pii_hit);
                } else if !ctx.is_guided {
                    working_ids.pii = None;
                }
            }
        }
    }

    if bridge_record.is_none() && config.arxiv_enabled {
        if let Some(ax_id) = working_ids.arxiv_id.clone() {
            let ax_only = ExtractedIdentifiers {
                arxiv_id: Some(ax_id),
                ..ExtractedIdentifiers::default()
            };
            if let Ok(ax_hits) = clients.arxiv.lookup(db, &ax_only).await {
                if let Some(top_ax) = ax_hits.into_iter().next().filter(|h| h.score >= 0.95) {
                    if verify_candidate_against_context(&top_ax, &ctx) {
                        enrich_working_ids_from_bridge(&mut working_ids, &top_ax.record, &ctx);
                        if working_ids
                            .doi
                            .as_deref()
                            .is_none_or(|d| d.starts_with("10.48550/"))
                        {
                            if let Some(pub_doi) = top_ax
                                .record
                                .doi
                                .as_ref()
                                .filter(|d| !d.starts_with("10.48550/"))
                            {
                                working_ids.doi = Some(pub_doi.clone());
                            }
                        }
                        bridge_record = Some(top_ax.record.clone());
                        bridge_hit = Some(top_ax);
                    } else if !ctx.is_guided {
                        working_ids.arxiv_id = None;
                        working_ids.arxiv_version = None;
                    }
                }
            }
        }
    }

    // ISBN Bridge for books: resolve canonical book Title + Author (+ publisher, place, series, DOI)
    // via Crossref / Harvard LibraryCloud / Library of Congress / Google Books / Open Library
    // before running the title waterfall so prioritized math sources (MRLookup / zbMATH) get clean book queries.
    if bridge_record.is_none() {
        if let Some(isbn_val) = working_ids.isbn.clone() {
            let isbn_only = ExtractedIdentifiers {
                isbn: Some(isbn_val.clone()),
                looks_like_book: true,
                ..ExtractedIdentifiers::default()
            };
            let mut isbn_hit = if config.crossref_enabled {
                clients
                    .crossref
                    .lookup_isbn(db, &isbn_val)
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };
            for book_src in ["harvard", "loc", "googlebooks", "openlibrary"] {
                if isbn_hit.is_some() {
                    break;
                }
                let hits = match book_src {
                    "harvard" if config.harvard_enabled => {
                        clients.harvard.lookup_book(db, &isbn_only).await.unwrap_or_default()
                    }
                    "loc" if config.loc_enabled => {
                        clients.loc.lookup_book(db, &isbn_only).await.unwrap_or_default()
                    }
                    "googlebooks" if config.googlebooks_enabled => {
                        clients.googlebooks.lookup_book(db, &isbn_only).await.unwrap_or_default()
                    }
                    "openlibrary" if config.openlibrary_enabled => {
                        clients.openlibrary.lookup_book(db, &isbn_only).await.unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                isbn_hit = hits.into_iter().next().filter(|h| h.score >= 0.95);
            }
            // Enrich Crossref ISBN hit with MARC place/series/pages from Harvard when missing
            if let Some(ref mut cr_hit) = isbn_hit {
                if cr_hit.source == "crossref"
                    && config.harvard_enabled
                    && (cr_hit.record.publisher.is_none()
                        || cr_hit.record.address.is_none()
                        || cr_hit.record.pages.is_none())
                {
                    if let Ok(h_hits) = clients.harvard.lookup_book(db, &isbn_only).await {
                        if let Some(h_top) = h_hits.first() {
                            if is_same_work(&cr_hit.record, &h_top.record) {
                                enrich_record_from_same_work(&mut cr_hit.record, &h_top.record);
                            }
                        }
                    }
                }
            }
            if let Some(hit) = isbn_hit {
                let fn_title_ok = !ctx.isbn_from_filename
                    || !ctx.locked_title
                    || ctx.ids.heuristic_title.as_deref().is_none_or(|qt| {
                        let (full_sim, _, _) = compute_title_similarity(qt, &hit.record.title);
                        full_sim >= 0.45 || titles_represent_same_work(qt, &hit.record.title)
                    });
                if fn_title_ok && verify_candidate_against_context(&hit, &ctx) {
                    enrich_working_ids_from_bridge(&mut working_ids, &hit.record, &ctx);
                    if working_ids.doi.is_none() {
                        working_ids.doi = hit.record.doi.clone();
                    }
                    working_ids.looks_like_book = true;
                    bridge_record = Some(hit.record.clone());
                    bridge_hit = Some(hit);
                } else if !ctx.is_guided || ctx.isbn_from_filename {
                    working_ids.isbn = None;
                }
            }
        }
    }

    run_waterfall_pass(
        db,
        clients,
        config,
        allow_mrlookup,
        scope,
        &ordered_sources,
        &working_ids,
        &ctx,
        &mut best_certain,
        &mut all_candidates,
    )
    .await;

    // Multi-hypothesis title fallback: if Pass 1 did not yield a confident match (e.g. primary title
    // had mangled PDF math symbols, subtitle noise, or differed from embedded/filename title), try up to
    // 2 alternative title hypotheses across the prioritized waterfall (1 in bulk book mode).
    if best_certain.is_none() && bridge_record.is_none() && !working_ids.alt_heuristic_titles.is_empty() {
        let max_alts = if scope == MetadataLookupScope::BulkBackgroundScan && working_ids.looks_like_book {
            1
        } else {
            2
        };
        // Avoid repeating 5s-rate-limited MRLookup in secondary bulk passes if Pass 1 already queried it.
        let allow_mrlookup_alt =
            allow_mrlookup && scope == MetadataLookupScope::SingleRecordUserAction;
        let alt_list: Vec<String> = working_ids
            .alt_heuristic_titles
            .iter()
            .take(max_alts)
            .cloned()
            .collect();
        for alt_ti in alt_list {
            if best_certain.is_some() {
                break;
            }
            let mut alt_ids = working_ids.clone();
            alt_ids.heuristic_title = Some(alt_ti);
            run_waterfall_pass(
                db,
                clients,
                config,
                allow_mrlookup_alt,
                scope,
                &ordered_sources,
                &alt_ids,
                &ctx,
                &mut best_certain,
                &mut all_candidates,
            )
            .await;
        }
    }

    if best_certain.is_none() {
        if let Some(bh) = bridge_hit {
            best_certain = Some(bh);
        }
    }

    // Final title-only double-check: if extracted authors/year/IDs/keywords polluted queries or
    // `documents.title` held a clean title, retry enabled sources with ONLY the title and accept
    // only an unambiguous total title match verified against front-matter context.
    if best_certain.is_none() {
        let allow_mrlookup_dc =
            allow_mrlookup && scope == MetadataLookupScope::SingleRecordUserAction;
        run_final_title_only_double_check(
            db,
            clients,
            config,
            allow_mrlookup_dc,
            scope,
            &ordered_sources,
            &working_ids,
            &ctx,
            &mut best_certain,
            &mut all_candidates,
        )
        .await;
    }

    if let Some(mut chosen) = best_certain {
        if let Some(ref bridge) = bridge_record {
            if is_same_work(&chosen.record, bridge) {
                enrich_record_from_same_work(&mut chosen.record, bridge);
            }
        }
        for cand in &all_candidates {
            if cand.score >= 0.85
                && verify_candidate_against_context(cand, &ctx)
                && is_same_work(&chosen.record, &cand.record)
            {
                enrich_record_from_same_work(&mut chosen.record, &cand.record);
            }
        }
        // If a book matched a math/article index (e.g. zbMATH / OpenAlex) that lacked publisher or place,
        // enrich missing book fields from Harvard LibraryCloud / Library of Congress MARC catalogs.
        if (chosen.record.work_type == WorkType::Book || working_ids.looks_like_book)
            && (chosen.record.publisher.is_none() || chosen.record.address.is_none())
            && chosen.source != "harvard"
            && chosen.source != "loc"
        {
            let enrich_ids = ExtractedIdentifiers {
                isbn: chosen.record.isbn.clone().or_else(|| working_ids.isbn.clone()),
                heuristic_title: Some(chosen.record.title.clone()),
                heuristic_first_author: chosen
                    .record
                    .authors
                    .first()
                    .map(|a| a.family_name.clone())
                    .or_else(|| working_ids.heuristic_first_author.clone()),
                heuristic_year: chosen.record.year.or(working_ids.heuristic_year),
                looks_like_book: true,
                ..ExtractedIdentifiers::default()
            };
            if config.harvard_enabled {
                if let Ok(h_hits) = clients.harvard.lookup_book(db, &enrich_ids).await {
                    if let Some(best_h) = h_hits
                        .into_iter()
                        .find(|h| h.score >= 0.85 && is_same_work(&chosen.record, &h.record))
                    {
                        enrich_record_from_same_work(&mut chosen.record, &best_h.record);
                    }
                }
            }
            if chosen.record.publisher.is_none() && config.loc_enabled {
                if let Ok(l_hits) = clients.loc.lookup_book(db, &enrich_ids).await {
                    if let Some(best_l) = l_hits
                        .into_iter()
                        .find(|h| h.score >= 0.85 && is_same_work(&chosen.record, &h.record))
                    {
                        enrich_record_from_same_work(&mut chosen.record, &best_l.record);
                    }
                }
            }
        }
        let lock_abbrev = {
            let r = db.reader();
            load_locked_fields(&r, document_id)?.contains("journal_abbrev")
        };
        resolve_record_journal_fields(db, clients, config, &mut chosen.record, lock_abbrev).await;
        let w = db.writer();
        if is_document_metadata_verified(&w, document_id)? {
            return Ok(ResolveOutcome {
                document_id,
                status: "verified_locked".to_string(),
                source: None,
                candidates_count: 0,
            });
        }
        apply_record_respecting_locks(&w, document_id, &chosen.record, false)?;
        w.execute(
            "DELETE FROM metadata_candidates WHERE document_id = ?1",
            params![document_id],
        )?;
        return Ok(ResolveOutcome {
            document_id,
            status: "updated".to_string(),
            source: Some(chosen.source),
            candidates_count: 0,
        });
    }

    let rank_of = |src: &str| -> usize {
        ordered_sources
            .iter()
            .position(|s| s == src)
            .unwrap_or(ordered_sources.len())
    };
    all_candidates.retain(|c| c.score >= 0.45);
    all_candidates.sort_by(|a, b| {
        candidate_rank_key(b)
            .total_cmp(&candidate_rank_key(a))
            .then_with(|| {
                record_completeness_score(&b.record).cmp(&record_completeness_score(&a.record))
            })
            .then_with(|| rank_of(&a.source).cmp(&rank_of(&b.source)))
            .then_with(|| b.score.total_cmp(&a.score))
    });
    let mut deduped_candidates: Vec<CandidateMatch> =
        Vec::with_capacity(all_candidates.len().min(8));
    for cand in all_candidates {
        if let Some(existing) = deduped_candidates
            .iter_mut()
            .find(|kept| is_same_work(&kept.record, &cand.record))
        {
            if (cand.score - existing.score).abs() <= 0.05 {
                enrich_record_from_same_work(&mut existing.record, &cand.record);
            }
        } else {
            deduped_candidates.push(cand);
        }
    }
    deduped_candidates.truncate(8);
    let mut all_candidates = deduped_candidates;

    if !all_candidates.is_empty() {
        for cand in &mut all_candidates {
            normalize_record_journals_locally(&mut cand.record, false);
        }
        let now = chrono::Utc::now().timestamp();
        let w = db.writer();
        if is_document_metadata_verified(&w, document_id)? {
            return Ok(ResolveOutcome {
                document_id,
                status: "verified_locked".to_string(),
                source: None,
                candidates_count: 0,
            });
        }
        let tx = w.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM metadata_candidates WHERE document_id = ?1",
            params![document_id],
        )?;
        for cand in &all_candidates {
            let json = serde_json::to_string(&cand.record)?;
            tx.execute(
                "INSERT INTO metadata_candidates (document_id, source, match_score, candidate_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![document_id, cand.source, cand.score as f64, json, now],
            )?;
        }
        tx.commit()?;
        return Ok(ResolveOutcome {
            document_id,
            status: "candidates_found".to_string(),
            source: None,
            candidates_count: all_candidates.len(),
        });
    }

    Ok(ResolveOutcome {
        document_id,
        status: "unchanged".to_string(),
        source: None,
        candidates_count: 0,
    })
}

async fn fetch_source_hits(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    allow_mrlookup: bool,
    scope: MetadataLookupScope,
    src: &str,
    ids: &ExtractedIdentifiers,
) -> Vec<CandidateMatch> {
    if ids.looks_like_book {
        // Skip preprint/biomedical paper-only APIs on monographs so 300-book syncs don't waste
        // sequential rate-limit windows (arXiv 3s/req, DBLP 0.9s/req, INSPIRE, EuropePMC).
        if src == "europepmc" {
            return Vec::new();
        }
        if src == "arxiv" && ids.arxiv_id.is_none() {
            return Vec::new();
        }
        if scope == MetadataLookupScope::BulkBackgroundScan
            && ids.doi.is_none()
            && matches!(src, "inspirehep" | "dblp")
        {
            return Vec::new();
        }
    }

    let allow_book_catalog = ids.looks_like_book
        || ids.isbn.is_some()
        || (ids.is_user_query && scope == MetadataLookupScope::SingleRecordUserAction);

    let res = match src {
        "mrlookup" if allow_mrlookup => clients.mrlookup.lookup(db, ids).await,
        "zbmath" if config.zbmath_enabled => clients.zbmath.lookup(db, ids).await,
        "crossref" if config.crossref_enabled => clients.crossref.lookup(db, ids).await,
        "dblp" if config.dblp_enabled => clients.dblp.lookup(db, ids).await,
        "openalex" if config.openalex_enabled => clients.openalex.lookup(db, ids).await,
        "inspirehep" if config.inspirehep_enabled => clients.inspirehep.lookup(db, ids).await,
        "arxiv" if config.arxiv_enabled => clients.arxiv.lookup(db, ids).await,
        "datacite" if config.datacite_enabled => clients.datacite.lookup(db, ids).await,
        "semanticscholar" if config.semanticscholar_enabled => {
            clients.semanticscholar.lookup(db, ids).await
        }
        "europepmc" if config.europepmc_enabled => clients.europepmc.lookup(db, ids).await,
        "harvard" if config.harvard_enabled && allow_book_catalog => {
            clients.harvard.lookup_book(db, ids).await
        }
        "loc" if config.loc_enabled && allow_book_catalog => {
            clients.loc.lookup_book(db, ids).await
        }
        "googlebooks" if config.googlebooks_enabled && allow_book_catalog => {
            clients.googlebooks.lookup_book(db, ids).await
        }
        "openlibrary" if config.openlibrary_enabled && allow_book_catalog => {
            clients.openlibrary.lookup_book(db, ids).await
        }
        _ => return Vec::new(),
    };
    res.unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
async fn run_waterfall_pass(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    allow_mrlookup: bool,
    scope: MetadataLookupScope,
    ordered_sources: &[String],
    working_ids: &ExtractedIdentifiers,
    ctx: &GatheredDocContext,
    best_certain: &mut Option<CandidateMatch>,
    all_candidates: &mut Vec<CandidateMatch>,
) {
    for src in ordered_sources {
        if best_certain.is_some() {
            break;
        }
        let hits =
            fetch_source_hits(db, clients, config, allow_mrlookup, scope, src, working_ids).await;
        if !hits.is_empty() {
            absorb_hits(hits, ctx, best_certain, all_candidates);
        }
    }
}


fn push_unique_verified_candidates(
    mut hits: Vec<CandidateMatch>,
    ctx: &GatheredDocContext,
    all_candidates: &mut Vec<CandidateMatch>,
) {
    for h in &mut hits {
        h.score *= context_verification_factor(h, ctx);
        if !all_candidates
            .iter()
            .any(|existing| existing.source == h.source && is_same_work(&existing.record, &h.record))
        {
            all_candidates.push(h.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_final_title_only_double_check(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    allow_mrlookup: bool,
    scope: MetadataLookupScope,
    ordered_sources: &[String],
    working_ids: &ExtractedIdentifiers,
    ctx: &GatheredDocContext,
    best_certain: &mut Option<CandidateMatch>,
    all_candidates: &mut Vec<CandidateMatch>,
) {
    // If the user already locked or strictly specified non-title fields, respect those constraints rather than dropping them.
    if ctx.is_guided {
        let can_try_title_only = working_ids.heuristic_title.is_some()
            && !ctx.locked_authors
            && !ctx.strict_author_filter
            && !ctx.locked_year
            && working_ids.doi.is_none()
            && working_ids.arxiv_id.is_none()
            && working_ids.mr_number.is_none()
            && working_ids.zbl_number.is_none()
            && working_ids.isbn.is_none();
        if can_try_title_only {
            if let Some(ref q_title) = working_ids.heuristic_title {
                if let TotalTitlePick::Match(chosen) =
                    pick_unambiguous_total_title_match(q_title, all_candidates, ctx)
                {
                    *best_certain = Some(*chosen);
                }
            }
        }
        return;
    }

    let mut title_candidates: Vec<String> = Vec::new();
    let mut seen_norms: HashSet<String> = HashSet::new();
    for raw in [&working_ids.heuristic_title, &ctx.db_title]
        .into_iter()
        .flatten()
    {
        let trimmed = raw.trim();
        if looks_like_garbage_title(trimmed) {
            continue;
        }
        let norm = normalize_title_words(&clean_metadata_text(trimmed));
        if significant_title_tokens(&norm).len() < 3 || norm.len() < 18 {
            continue;
        }
        if seen_norms.insert(norm) {
            title_candidates.push(trimmed.to_string());
        }
    }

    let pass1_was_title_only = working_ids.doi.is_none()
        && working_ids.pii.is_none()
        && working_ids.arxiv_id.is_none()
        && working_ids.isbn.is_none()
        && working_ids.mr_number.is_none()
        && working_ids.zbl_number.is_none()
        && working_ids.heuristic_first_author.is_none()
        && working_ids.heuristic_authors.is_empty()
        && working_ids.heuristic_year.is_none()
        && working_ids.filename_keywords.is_empty();

    for q_title in title_candidates {
        if best_certain.is_some() {
            break;
        }
        if pass1_was_title_only
            && working_ids
                .heuristic_title
                .as_deref()
                .map(str::trim)
                == Some(q_title.as_str())
        {
            if let TotalTitlePick::Match(chosen) =
                pick_unambiguous_total_title_match(&q_title, all_candidates, ctx)
            {
                *best_certain = Some(*chosen);
                break;
            }
            continue;
        }

        let title_only_ids = ExtractedIdentifiers {
            heuristic_title: Some(q_title.clone()),
            looks_like_book: working_ids.looks_like_book,
            ..ExtractedIdentifiers::default()
        };
        for src in ordered_sources {
            let hits = fetch_source_hits(
                db,
                clients,
                config,
                allow_mrlookup,
                scope,
                src,
                &title_only_ids,
            )
            .await;
            if hits.is_empty() {
                continue;
            }
            push_unique_verified_candidates(hits.clone(), ctx, all_candidates);
            match pick_unambiguous_total_title_match(&q_title, &hits, ctx) {
                TotalTitlePick::Match(chosen) => {
                    *best_certain = Some(*chosen);
                    break;
                }
                TotalTitlePick::AmbiguousCollision => break,
                TotalTitlePick::None => {}
            }
        }
    }
}

fn enrich_working_ids_from_bridge(
    working_ids: &mut ExtractedIdentifiers,
    bridge: &BibliographicRecord,
    ctx: &GatheredDocContext,
) {
    if !ctx.locked_title && !bridge.title.trim().is_empty() {
        working_ids.heuristic_title = Some(bridge.title.clone());
    }
    if !ctx.locked_authors && !bridge.authors.is_empty() {
        if let Some(first) = bridge.authors.first() {
            if !first.family_name.trim().is_empty() {
                working_ids.heuristic_first_author = Some(first.family_name.clone());
            }
        }
        working_ids.heuristic_authors = bridge
            .authors
            .iter()
            .filter_map(|a| {
                if a.family_name.trim().is_empty() {
                    None
                } else if a.given_name.trim().is_empty() {
                    Some(a.family_name.clone())
                } else {
                    Some(format!("{}, {}", a.family_name.trim(), a.given_name.trim()))
                }
            })
            .collect();
    }
    if !ctx.locked_year && bridge.year.is_some() {
        working_ids.heuristic_year = bridge.year;
    }
}

/// Fills missing bibliographic/identifier fields on the winning record from corroborated records
/// of the exact same work (e.g. combining MRLookup's MR number + BibTeX with Crossref/zbMATH's DOI, Zbl, abstract).
pub(super) fn enrich_record_from_same_work(
    target: &mut BibliographicRecord,
    donor: &BibliographicRecord,
) {
    if target.doi.is_none() {
        target.doi = donor.doi.clone();
    }
    if target.arxiv_id.is_none() {
        target.arxiv_id = donor.arxiv_id.clone();
        target.arxiv_version = donor.arxiv_version.clone();
    }
    if target.mr_number.is_none() {
        target.mr_number = donor.mr_number.clone();
        target.mr_number_display = donor.mr_number_display.clone();
    }
    if target.zbl_number.is_none() {
        target.zbl_number = donor.zbl_number.clone();
    }
    if target.msc_primary.is_none() {
        target.msc_primary = donor.msc_primary.clone();
    }
    if target.msc_secondary.is_empty() && !donor.msc_secondary.is_empty() {
        target.msc_secondary = donor.msc_secondary.clone();
    }
    if target.issn.is_none() {
        target.issn = donor.issn.clone();
    }
    if target.isbn.is_none() {
        target.isbn = donor.isbn.clone();
    }
    if target.publisher.is_none() && donor.publisher.is_some() {
        target.publisher = donor.publisher.clone();
    }
    if target.address.is_none() && donor.address.is_some() {
        target.address = donor.address.clone();
    }
    if target.series.is_none() && donor.series.is_some() {
        target.series = donor.series.clone();
    }
    if target.volume.is_none() && donor.volume.is_some() {
        target.volume = donor.volume.clone();
    }
    if target.edition.is_none() && donor.edition.is_some() {
        target.edition = donor.edition.clone();
    }
    if target.pages.is_none() && donor.pages.is_some() {
        target.pages = donor.pages.clone();
    }
    if target.abstract_text.is_none() {
        target.abstract_text = donor.abstract_text.clone();
    }
    if target.url.is_none() {
        target.url = donor.url.clone();
    }
    if target.issn.is_none() && donor.issn.is_some() {
        target.issn = donor.issn.clone();
    }
    if target.journal_full.is_none() {
        if let Some(ref abbr) = target.journal_abbrev {
            if !looks_abbreviated_journal(abbr) && !is_preprint_or_generic_venue(abbr) {
                target.journal_full = Some(abbr.clone());
            }
        }
    }
    if target.journal_full.is_none() && donor.journal_full.is_some() {
        target.journal_full = donor.journal_full.clone();
    }
    let donor_abbr_is_abbrev = donor
        .journal_abbrev
        .as_deref()
        .is_some_and(looks_abbreviated_journal);
    let target_abbr_is_abbrev = target
        .journal_abbrev
        .as_deref()
        .is_some_and(looks_abbreviated_journal);
    if donor.journal_abbrev.is_some()
        && (target.journal_abbrev.is_none() || (donor_abbr_is_abbrev && !target_abbr_is_abbrev))
    {
        target.journal_abbrev = donor.journal_abbrev.clone();
    }
}

pub(super) async fn resolve_record_journal_fields(
    db: &Database,
    clients: &WaterfallClients,
    config: &AppConfig,
    rec: &mut BibliographicRecord,
    lock_abbrev: bool,
) {
    if lock_abbrev {
        return;
    }
    normalize_record_curated_journal(rec, false);
    if config.zbmath_enabled {
        if let Some(full_name) = journal_name_needing_abbrev(rec) {
            if let Ok(Some(abbr)) = clients
                .zbmath
                .lookup_serial_abbrev(db, Some(&full_name), rec.issn.as_deref())
                .await
            {
                rec.journal_abbrev = Some(abbr);
            }
        }
    }
    apply_iso4_journal_fallback(rec, false);
}
