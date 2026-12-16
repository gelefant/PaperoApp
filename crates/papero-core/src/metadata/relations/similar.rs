use super::{hydrate_brief_docs, SimilarDocumentItem};
use crate::error::Result;
use crate::index::vector::VectorIndex;
use crate::ml::embedder::l2_normalize;
use rusqlite::{params, Connection};
use std::collections::HashMap;

/// Computes top-K similar documents on-the-fly directly from the already-mmapped HNSW `usearch`
/// passage index (zero extra indexing, `< 5ms` even on large libraries).
pub fn find_similar_documents(
    conn: &Connection,
    vindex: &VectorIndex,
    document_id: i64,
    limit: usize,
) -> Result<Vec<SimilarDocumentItem>> {
    if limit == 0 || vindex.is_empty() {
        return Ok(Vec::new());
    }

    // Sample up to 24 evenly distributed / leading passage IDs via covering index `idx_passages_doc_page`.
    let target_pids: Vec<u64> = {
        let mut stmt = conn.prepare(
            "SELECT id FROM passages
             WHERE document_id = ?1
             ORDER BY page_ord ASC, chunk_index ASC
             LIMIT 24",
        )?;
        let rows = stmt.query_map(params![document_id], |r| Ok(r.get::<_, i64>(0)? as u64))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    if target_pids.is_empty() {
        return Ok(Vec::new());
    }

    let dim = vindex.dimensions();
    let mut sum = vec![0.0_f32; dim];
    let mut scratch = vec![0.0_f32; dim];
    let mut count = 0usize;
    for pid in target_pids {
        if vindex.read_vector_into(pid, &mut scratch) {
            for (dst, src) in sum.iter_mut().zip(scratch.iter()) {
                *dst += *src;
            }
            count += 1;
        }
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let inv = 1.0 / (count as f32);
    for v in &mut sum {
        *v *= inv;
    }
    l2_normalize(&mut sum);

    let search_k = (limit * 24).clamp(64, 180);
    let hits = vindex.search(&sum, search_k)?;
    if hits.is_empty() {
        return Ok(Vec::new());
    }

    let pid_list: Vec<i64> = hits.iter().map(|h| h.passage_id as i64).collect();
    let mut pid_to_doc: HashMap<u64, i64> = HashMap::with_capacity(pid_list.len());
    for chunk in pid_list.chunks(500) {
        let ph = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!("SELECT id, document_id FROM passages WHERE id IN ({ph})");
        let mut stmt = conn.prepare(&sql)?;
        let refs: Vec<&dyn rusqlite::ToSql> =
            chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
        let rows = stmt.query_map(refs.as_slice(), |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)?))
        })?;
        for r in rows {
            let (pid, did) = r?;
            pid_to_doc.insert(pid, did);
        }
    }

    // Aggregate top-2 passage cosine scores per candidate document (excluding self)
    let mut doc_scores: HashMap<i64, Vec<f32>> = HashMap::new();
    for h in hits {
        if let Some(&did) = pid_to_doc.get(&h.passage_id) {
            if did == document_id || h.score <= 0.05 {
                continue;
            }
            doc_scores.entry(did).or_default().push(h.score);
        }
    }

    let mut ranked: Vec<(i64, f32)> = doc_scores
        .into_iter()
        .map(|(did, mut scores)| {
            scores.sort_by(|a, b| b.total_cmp(a));
            let agg = if scores.len() >= 2 {
                0.65 * scores[0] + 0.35 * scores[1]
            } else {
                scores[0]
            };
            (did, agg)
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(limit);

    if ranked.is_empty() {
        return Ok(Vec::new());
    }

    let mut hydrated = hydrate_brief_docs(conn, &ranked.iter().map(|(id, _)| *id).collect::<Vec<_>>())?;
    let mut out = Vec::with_capacity(ranked.len());
    for (did, sim) in ranked {
        if let Some((file_id, title, authors_summary, year, work_type)) = hydrated.remove(&did) {
            out.push(SimilarDocumentItem {
                document_id: did,
                file_id,
                title,
                authors_summary,
                year,
                work_type,
                similarity: sim.clamp(0.0, 1.0),
            });
        }
    }
    Ok(out)
}
