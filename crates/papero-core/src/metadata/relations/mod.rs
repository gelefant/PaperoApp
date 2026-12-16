mod citation_graph;
mod citations;
mod graph_layout;
mod matcher;
mod preprint;
mod similar;
#[cfg(test)]
mod tests;

pub use citation_graph::{build_catalog_citation_graph, build_collection_citation_graph};
pub use citations::{refresh_local_citations_for_doc, refresh_local_citations_on_db};
pub use graph_layout::{
    compute_citation_graph_layout, CitationGraphLayoutMode, CitationGraphLayoutResult,
    GraphLayoutEdgeInput, GraphLayoutNodeInput, GraphLayoutNodePos, GraphLayoutYearTick,
};
pub use matcher::{
    find_missing_cited_classics, resolve_citation_snippet_in_library, MissingClassicCiter,
    MissingClassicItem,
};
pub use preprint::detect_preprint_published_notice;
pub use similar::find_similar_documents;

use citations::hydrate_brief_docs;
use crate::error::Result;
use crate::index::vector::VectorIndex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarDocumentItem {
    pub document_id: i64,
    pub file_id: i64,
    pub title: String,
    pub authors_summary: String,
    pub year: Option<i64>,
    pub work_type: String,
    pub similarity: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationLinkItem {
    pub document_id: i64,
    pub file_id: i64,
    pub title: String,
    pub authors_summary: String,
    pub year: Option<i64>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreprintPublishedNotice {
    pub doi: Option<String>,
    pub mr_number: Option<String>,
    pub journal: Option<String>,
    pub year: Option<i64>,
    pub title: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocumentRelationsView {
    pub similar: Vec<SimilarDocumentItem>,
    pub cites: Vec<CitationLinkItem>,
    pub cited_by: Vec<CitationLinkItem>,
    pub published_notice: Option<PreprintPublishedNotice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationGraphNode {
    pub document_id: i64,
    pub file_id: i64,
    pub title: String,
    pub authors_summary: String,
    pub year: Option<i64>,
    pub work_type: String,
    #[serde(default)]
    pub msc_primary: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub in_collection: bool,
    pub in_degree: usize,
    pub out_degree: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationGraphEdge {
    pub source_doc_id: i64,
    pub target_doc_id: i64,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CollectionCitationGraph {
    pub collection_id: i64,
    pub collection_name: String,
    pub nodes: Vec<CitationGraphNode>,
    pub edges: Vec<CitationGraphEdge>,
    /// Total number of documents in the queried scope (collection or full catalog).
    #[serde(default)]
    pub total_documents: usize,
    /// Number of nodes omitted due to graph size cap (`max_nodes`).
    #[serde(default)]
    pub truncated_nodes: usize,
}

/// Loads similar documents (HNSW), outgoing/incoming local citations, and preprint published notice.
pub fn get_document_relations(
    conn: &Connection,
    vindex: Option<&VectorIndex>,
    document_id: i64,
    similar_limit: usize,
) -> Result<DocumentRelationsView> {
    let similar = match vindex {
        Some(vi) => find_similar_documents(conn, vi, document_id, similar_limit)?,
        None => Vec::new(),
    };

    let cites_ids: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT cited_doc_id, source FROM document_citations WHERE citing_doc_id = ?1 ORDER BY cited_doc_id ASC",
        )?;
        let rows = stmt.query_map(params![document_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let cited_by_ids: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT citing_doc_id, source FROM document_citations WHERE cited_doc_id = ?1 ORDER BY citing_doc_id ASC",
        )?;
        let rows = stmt.query_map(params![document_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let mut all_ids: Vec<i64> = cites_ids
        .iter()
        .chain(cited_by_ids.iter())
        .map(|(id, _)| *id)
        .collect();
    all_ids.sort_unstable();
    all_ids.dedup();
    let meta_map = hydrate_brief_docs(conn, &all_ids)?;

    let to_links = |pairs: Vec<(i64, String)>| -> Vec<CitationLinkItem> {
        pairs
            .into_iter()
            .filter_map(|(did, src)| {
                let (file_id, title, authors_summary, year, _) = meta_map.get(&did)?;
                Some(CitationLinkItem {
                    document_id: did,
                    file_id: *file_id,
                    title: title.clone(),
                    authors_summary: authors_summary.clone(),
                    year: *year,
                    source: src,
                })
            })
            .collect()
    };

    let published_notice = detect_preprint_published_notice(conn, document_id)?;

    Ok(DocumentRelationsView {
        similar,
        cites: to_links(cites_ids),
        cited_by: to_links(cited_by_ids),
        published_notice,
    })
}
