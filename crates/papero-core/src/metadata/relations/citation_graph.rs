use super::citations::{
    discover_local_citations_for_doc_with_lut, hydrate_brief_docs, hydrate_doc_msc_and_tags,
    load_library_id_lookup, persist_discovered_citations,
};
use super::{CitationGraphEdge, CitationGraphNode, CollectionCitationGraph};
use crate::error::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet};

/// Builds an on-demand local citation graph for a Collection (`100%` offline from cached
/// bibliographic references and extracted bibliography pages).
///
/// When `include_neighbors` is `false`, returns only citation edges between papers inside the
/// collection. When `true`, also includes up to 80 directly linked local papers outside the
/// collection (ordered by number of connections to the collection).
pub fn build_collection_citation_graph(
    db: &crate::db::Database,
    collection_id: i64,
    include_neighbors: bool,
) -> Result<CollectionCitationGraph> {
    let (collection_name, member_ids): (String, Vec<i64>) = {
        let r = db.reader();
        let name: Option<String> = r
            .query_row(
                "SELECT name FROM collections WHERE id = ?1",
                params![collection_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(collection_name) = name else {
            return Err(crate::error::CoreError::NotFound(format!(
                "collection {collection_id}"
            )));
        };
        let mut stmt = r.prepare(
            "SELECT document_id FROM collection_documents WHERE collection_id = ?1 ORDER BY document_id ASC",
        )?;
        let rows = stmt.query_map(params![collection_id], |row| row.get::<_, i64>(0))?;
        let ids = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        (collection_name, ids)
    };

    if member_ids.is_empty() {
        return Ok(CollectionCitationGraph {
            collection_id,
            collection_name,
            nodes: Vec::new(),
            edges: Vec::new(),
            total_documents: 0,
            truncated_nodes: 0,
        });
    }

    // Refresh local citation edges for collection members (100% offline, capped at 250 members)
    // Hoist `load_library_id_lookup` once instead of repeating 250 full `documents` scans!
    let mut batch_new_edges: Vec<(i64, Vec<(i64, &'static str)>)> = Vec::new();
    {
        let r = db.reader();
        if let Ok(lut) = load_library_id_lookup(&r) {
            if !lut.by_doi.is_empty() || !lut.by_arxiv.is_empty() || !lut.by_mr.is_empty() {
                for &doc_id in member_ids.iter().take(250) {
                    if let Ok((edges, _)) =
                        discover_local_citations_for_doc_with_lut(&r, doc_id, &lut)
                    {
                        if !edges.is_empty() {
                            batch_new_edges.push((doc_id, edges));
                        }
                    }
                }
            }
        }
    }
    if !batch_new_edges.is_empty() {
        let w = db.writer();
        if let Ok(tx) = w.unchecked_transaction() {
            for (doc_id, edges) in &batch_new_edges {
                let _ = persist_discovered_citations(&tx, *doc_id, edges);
            }
            let _ = tx.commit();
        };
    }

    let member_set: HashSet<i64> = member_ids.iter().copied().collect();
    let r = db.reader();

    // Fetch all citation edges touching at least one member of the collection.
    // Always query `citing_doc_id IN (...) OR cited_doc_id IN (...)` per chunk and apply
    // `!include_neighbors` against `member_set` in Rust below so edges crossing 400-ID chunk
    // boundaries are never missed!
    let mut raw_edges: Vec<(i64, i64, String)> = Vec::new();
    for chunk in member_ids.chunks(400) {
        let ph = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = if include_neighbors {
            format!(
                "SELECT citing_doc_id, cited_doc_id, source
                 FROM document_citations
                 WHERE citing_doc_id IN ({ph}) OR cited_doc_id IN ({ph})"
            )
        } else {
            format!(
                "SELECT citing_doc_id, cited_doc_id, source
                 FROM document_citations
                 WHERE citing_doc_id IN ({ph})"
            )
        };
        let mut stmt = r.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::ToSql> =
            chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
        let rows = stmt.query_map(refs.as_slice(), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            raw_edges.push(row?);
        }
    }

    // Deduplicate edges and cap external neighbor nodes to keep large graphs legible
    let mut seen_pairs: HashSet<(i64, i64)> = HashSet::new();
    let mut dedup_edges: Vec<(i64, i64, String)> = Vec::new();
    let mut neighbor_counts: HashMap<i64, usize> = HashMap::new();
    for (src, dst, origin) in raw_edges {
        if src == dst {
            continue;
        }
        let src_in = member_set.contains(&src);
        let dst_in = member_set.contains(&dst);
        if !include_neighbors && !(src_in && dst_in) {
            continue;
        }
        if include_neighbors && !src_in && !dst_in {
            continue;
        }
        if !seen_pairs.insert((src, dst)) {
            continue;
        }
        if !src_in {
            *neighbor_counts.entry(src).or_insert(0) += 1;
        }
        if !dst_in {
            *neighbor_counts.entry(dst).or_insert(0) += 1;
        }
        dedup_edges.push((src, dst, origin));
    }

    let allowed_neighbors: HashSet<i64> = if include_neighbors && !neighbor_counts.is_empty() {
        let mut ranked: Vec<(i64, usize)> = neighbor_counts.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.into_iter().take(80).map(|(id, _)| id).collect()
    } else {
        HashSet::new()
    };

    let mut all_node_ids: Vec<i64> = member_ids.clone();
    all_node_ids.extend(allowed_neighbors.iter().copied());
    all_node_ids.sort_unstable();
    all_node_ids.dedup();

    let meta_map = hydrate_brief_docs(&r, &all_node_ids)?;
    let (msc_map, tags_map) = hydrate_doc_msc_and_tags(&r, &all_node_ids)?;

    let mut edges: Vec<CitationGraphEdge> = Vec::new();
    let mut in_deg: HashMap<i64, usize> = HashMap::new();
    let mut out_deg: HashMap<i64, usize> = HashMap::new();
    for (src, dst, origin) in dedup_edges {
        if !meta_map.contains_key(&src) || !meta_map.contains_key(&dst) {
            continue;
        }
        let src_ok = member_set.contains(&src) || allowed_neighbors.contains(&src);
        let dst_ok = member_set.contains(&dst) || allowed_neighbors.contains(&dst);
        if !src_ok || !dst_ok {
            continue;
        }
        *out_deg.entry(src).or_insert(0) += 1;
        *in_deg.entry(dst).or_insert(0) += 1;
        edges.push(CitationGraphEdge {
            source_doc_id: src,
            target_doc_id: dst,
            source: origin,
        });
    }

    let mut nodes: Vec<CitationGraphNode> = all_node_ids
        .into_iter()
        .filter_map(|did| {
            let (file_id, title, authors_summary, year, work_type) = meta_map.get(&did)?;
            Some(CitationGraphNode {
                document_id: did,
                file_id: *file_id,
                title: title.clone(),
                authors_summary: authors_summary.clone(),
                year: *year,
                work_type: work_type.clone(),
                msc_primary: msc_map.get(&did).cloned(),
                tags: tags_map.get(&did).cloned().unwrap_or_default(),
                in_collection: member_set.contains(&did),
                in_degree: *in_deg.get(&did).unwrap_or(&0),
                out_degree: *out_deg.get(&did).unwrap_or(&0),
            })
        })
        .collect();

    nodes.sort_by(|a, b| {
        b.in_collection
            .cmp(&a.in_collection)
            .then_with(|| (b.in_degree + b.out_degree).cmp(&(a.in_degree + a.out_degree)))
            .then_with(|| a.year.unwrap_or(9999).cmp(&b.year.unwrap_or(9999)))
            .then_with(|| a.title.cmp(&b.title))
    });

    let total_documents = member_ids.len();
    Ok(CollectionCitationGraph {
        collection_id,
        collection_name,
        nodes,
        edges,
        total_documents,
        truncated_nodes: 0,
    })
}

/// Builds an on-demand local citation graph across the **entire library catalog** of papers & books
/// (`100%` offline from cached bibliographic references and extracted bibliography passages).
///
/// - When `include_isolated` is `false` and at least one citation edge exists, only documents
///   participating in at least one citation link are returned (keeps large catalogs legible).
/// - When `include_isolated` is `true` (or when zero citation links have been discovered yet),
///   isolated documents are also included up to `max_nodes`.
/// - `max_nodes` caps the rendered node count (prioritizing highest total degree, then most recent)
///   and reports any omitted count in `truncated_nodes`.
pub fn build_catalog_citation_graph(
    db: &crate::db::Database,
    include_isolated: bool,
    max_nodes: usize,
) -> Result<CollectionCitationGraph> {
    let cap = max_nodes.clamp(20, 2000);
    let all_doc_ids: Vec<i64> = {
        let r = db.reader();
        let mut stmt = r.prepare(
            "SELECT DISTINCT d.id
             FROM documents d
             JOIN files f ON f.document_id = d.id
             ORDER BY d.id ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let total_documents = all_doc_ids.len();
    if total_documents == 0 {
        return Ok(CollectionCitationGraph {
            collection_id: 0,
            collection_name: String::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            total_documents: 0,
            truncated_nodes: 0,
        });
    }

    // Refresh local citation edges across catalog documents (100% offline, O(N) with hoisted LUT)
    let mut batch_new_edges: Vec<(i64, Vec<(i64, &'static str)>)> = Vec::new();
    {
        let r = db.reader();
        if let Ok(lut) = load_library_id_lookup(&r) {
            if !lut.by_doi.is_empty() || !lut.by_arxiv.is_empty() || !lut.by_mr.is_empty() {
                for &doc_id in all_doc_ids.iter().take(1200) {
                    if let Ok((edges, _)) =
                        discover_local_citations_for_doc_with_lut(&r, doc_id, &lut)
                    {
                        if !edges.is_empty() {
                            batch_new_edges.push((doc_id, edges));
                        }
                    }
                }
            }
        }
    }
    if !batch_new_edges.is_empty() {
        let w = db.writer();
        if let Ok(tx) = w.unchecked_transaction() {
            for (doc_id, edges) in &batch_new_edges {
                let _ = persist_discovered_citations(&tx, *doc_id, edges);
            }
            let _ = tx.commit();
        };
    }

    let valid_doc_set: HashSet<i64> = all_doc_ids.iter().copied().collect();
    let r = db.reader();

    let raw_edges: Vec<(i64, i64, String)> = {
        let mut stmt = r.prepare(
            "SELECT citing_doc_id, cited_doc_id, source FROM document_citations",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let mut seen_pairs: HashSet<(i64, i64)> = HashSet::new();
    let mut dedup_edges: Vec<(i64, i64, String)> = Vec::new();
    let mut total_deg: HashMap<i64, usize> = HashMap::new();
    for (src, dst, origin) in raw_edges {
        if src == dst || !valid_doc_set.contains(&src) || !valid_doc_set.contains(&dst) {
            continue;
        }
        if !seen_pairs.insert((src, dst)) {
            continue;
        }
        *total_deg.entry(src).or_insert(0) += 1;
        *total_deg.entry(dst).or_insert(0) += 1;
        dedup_edges.push((src, dst, origin));
    }

    let show_isolated = include_isolated || dedup_edges.is_empty();
    let mut candidate_ids: Vec<i64> = if show_isolated {
        all_doc_ids
    } else {
        total_deg.keys().copied().collect()
    };

    // Rank candidates by total degree DESC, then id DESC (newer additions first) before capping
    candidate_ids.sort_by(|a, b| {
        let da = total_deg.get(a).copied().unwrap_or(0);
        let db_deg = total_deg.get(b).copied().unwrap_or(0);
        db_deg.cmp(&da).then_with(|| b.cmp(a))
    });

    let truncated_nodes = candidate_ids.len().saturating_sub(cap);
    candidate_ids.truncate(cap);
    let kept_set: HashSet<i64> = candidate_ids.iter().copied().collect();

    let meta_map = hydrate_brief_docs(&r, &candidate_ids)?;
    let (msc_map, tags_map) = hydrate_doc_msc_and_tags(&r, &candidate_ids)?;

    let mut edges: Vec<CitationGraphEdge> = Vec::new();
    let mut in_deg: HashMap<i64, usize> = HashMap::new();
    let mut out_deg: HashMap<i64, usize> = HashMap::new();
    for (src, dst, origin) in dedup_edges {
        if !kept_set.contains(&src)
            || !kept_set.contains(&dst)
            || !meta_map.contains_key(&src)
            || !meta_map.contains_key(&dst)
        {
            continue;
        }
        *out_deg.entry(src).or_insert(0) += 1;
        *in_deg.entry(dst).or_insert(0) += 1;
        edges.push(CitationGraphEdge {
            source_doc_id: src,
            target_doc_id: dst,
            source: origin,
        });
    }

    let mut nodes: Vec<CitationGraphNode> = candidate_ids
        .into_iter()
        .filter_map(|did| {
            let (file_id, title, authors_summary, year, work_type) = meta_map.get(&did)?;
            Some(CitationGraphNode {
                document_id: did,
                file_id: *file_id,
                title: title.clone(),
                authors_summary: authors_summary.clone(),
                year: *year,
                work_type: work_type.clone(),
                msc_primary: msc_map.get(&did).cloned(),
                tags: tags_map.get(&did).cloned().unwrap_or_default(),
                in_collection: true,
                in_degree: *in_deg.get(&did).unwrap_or(&0),
                out_degree: *out_deg.get(&did).unwrap_or(&0),
            })
        })
        .collect();

    nodes.sort_by(|a, b| {
        (b.in_degree + b.out_degree)
            .cmp(&(a.in_degree + a.out_degree))
            .then_with(|| a.year.unwrap_or(9999).cmp(&b.year.unwrap_or(9999)))
            .then_with(|| a.title.cmp(&b.title))
    });

    Ok(CollectionCitationGraph {
        collection_id: 0,
        collection_name: String::new(),
        nodes,
        edges,
        total_documents,
        truncated_nodes,
    })
}
