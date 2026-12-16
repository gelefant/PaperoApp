use super::*;
use crate::db::repos::docs::{
    create_heuristic_document, insert_file_record, replace_file_pages_and_passages,
    FilePageInsert, NewFileRecord, PassageInsert,
};
use crate::db::repos::roots::{insert_source_root, NewSourceRoot};
use crate::db::Database;
use tempfile::tempdir;

#[test]
fn finds_similar_docs_local_citations_and_preprint_published_notice() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("rel.db"), 2).unwrap();
    let vindex = VectorIndex::open(&dir.path().join("rel.usearch"), 4).unwrap();
    let w = db.writer();
    insert_source_root(
        &w,
        &NewSourceRoot {
            id: "r1".into(),
            label: "Math".into(),
            root_path: dir.path().to_string_lossy().into_owned(),
            is_network_or_cloud: false,
        },
    )
    .unwrap();

    let d1 = create_heuristic_document(&w, "Optimal Transport Paper").unwrap();
    w.execute(
        "UPDATE documents SET arxiv_id = '2301.12345' WHERE id = ?1",
        params![d1],
    )
    .unwrap();
    let f1 = insert_file_record(
        &w,
        &NewFileRecord {
            document_id: d1,
            root_id: "r1",
            rel_path: "ot.pdf",
            format: "pdf",
            size_bytes: 100,
            mtime_ns: 1,
            blake3_hash: "h1",
            index_state: "ready",
        },
    )
    .unwrap();
    let p1 = replace_file_pages_and_passages(
        &w,
        f1,
        1,
        true,
        None,
        &[FilePageInsert {
            file_id: f1,
            page_ord: 1,
            printed_label: Some("1".into()),
            width_pts: 600.0,
            height_pts: 800.0,
            text_source: "test".into(),
        }],
        &[PassageInsert {
            document_id: d1,
            file_id: f1,
            page_ord: 1,
            printed_label: Some("1".into()),
            chunk_index: 0,
            is_alt_formula: false,
            token_count: 15,
            text_content: "References: [1] See DOI 10.1007/s00222-020-00999-1 for Wasserstein bounds."
                .into(),
            bboxes_blob: Vec::new(),
        }],
    )
    .unwrap();

    let d2 = create_heuristic_document(&w, "Wasserstein Bounds").unwrap();
    w.execute(
        "UPDATE documents SET doi = '10.1007/s00222-020-00999-1' WHERE id = ?1",
        params![d2],
    )
    .unwrap();
    let f2 = insert_file_record(
        &w,
        &NewFileRecord {
            document_id: d2,
            root_id: "r1",
            rel_path: "wass.pdf",
            format: "pdf",
            size_bytes: 100,
            mtime_ns: 1,
            blake3_hash: "h2",
            index_state: "ready",
        },
    )
    .unwrap();
    let p2 = replace_file_pages_and_passages(
        &w,
        f2,
        1,
        true,
        None,
        &[FilePageInsert {
            file_id: f2,
            page_ord: 1,
            printed_label: Some("1".into()),
            width_pts: 600.0,
            height_pts: 800.0,
            text_source: "test".into(),
        }],
        &[PassageInsert {
            document_id: d2,
            file_id: f2,
            page_ord: 1,
            printed_label: Some("1".into()),
            chunk_index: 0,
            is_alt_formula: false,
            token_count: 10,
            text_content: "Wasserstein gradient flow".into(),
            bboxes_blob: Vec::new(),
        }],
    )
    .unwrap();

    // Seed cached arXiv response carrying `<arxiv:doi>`
    w.execute(
        "INSERT INTO metadata_http_cache (source, lookup_key, response_body, status_code, fetched_at)
         VALUES ('arxiv', 'id:2301.12345', '<entry><arxiv:doi>10.1090/jams/999</arxiv:doi><arxiv:journal_ref>J. Amer. Math. Soc. 2024</arxiv:journal_ref></entry>', 200, 1)",
        [],
    )
    .unwrap();

    vindex
        .upsert_batch(&[
            (p1[0], vec![0.95, 0.31, 0.0, 0.0]),
            (p2[0], vec![0.93, 0.36, 0.0, 0.0]),
        ])
        .unwrap();

    let added = refresh_local_citations_for_doc(&w, d1).unwrap();
    assert_eq!(added, 1);

    let rel1 = get_document_relations(&w, Some(&vindex), d1, 5).unwrap();
    assert_eq!(rel1.similar.len(), 1);
    assert_eq!(rel1.similar[0].document_id, d2);
    assert_eq!(rel1.cites.len(), 1);
    assert_eq!(rel1.cites[0].document_id, d2);
    assert_eq!(
        rel1.published_notice.as_ref().and_then(|n| n.doi.as_deref()),
        Some("10.1090/jams/999")
    );

    let rel2 = get_document_relations(&w, Some(&vindex), d2, 5).unwrap();
    assert_eq!(rel2.cited_by.len(), 1);
    assert_eq!(rel2.cited_by[0].document_id, d1);
}

#[test]
fn finds_missing_cited_classics_filtered_by_paper_and_book() {
    let db = Database::in_memory().unwrap();
    let w = db.writer();
    let d1 = create_heuristic_document(&w, "My Paper A").unwrap();
    let d2 = create_heuristic_document(&w, "My Paper B").unwrap();
    let owned = create_heuristic_document(&w, "Already Owned Classic").unwrap();
    w.execute(
        "UPDATE documents SET doi = '10.1000/paper-a' WHERE id = ?1",
        params![d1],
    )
    .unwrap();
    w.execute(
        "UPDATE documents SET doi = '10.1000/paper-b' WHERE id = ?1",
        params![d2],
    )
    .unwrap();
    w.execute(
        "UPDATE documents SET doi = '10.1000/owned' WHERE id = ?1",
        params![owned],
    )
    .unwrap();

    let cr_body = r#"{
        "message": {
            "reference": [
                {"DOI": "10.1000/owned", "article-title": "Already Owned Classic", "year": "1990"},
                {"DOI": "10.1000/classic-paper", "article-title": "On Spectral Operators", "author": "Kato", "journal-title": "Ann. of Math.", "year": "1966"},
                {"ISBN": "9780387900513", "volume-title": "Functional Analysis", "author": "Rudin", "year": "1973"}
            ]
        }
    }"#;
    w.execute(
        "INSERT INTO metadata_http_cache (source, lookup_key, response_body, status_code, fetched_at)
         VALUES ('crossref', 'doi:10.1000/paper-a', ?1, 200, 1)",
        params![cr_body],
    )
    .unwrap();
    w.execute(
        "INSERT INTO metadata_http_cache (source, lookup_key, response_body, status_code, fetched_at)
         VALUES ('crossref', 'doi:10.1000/paper-b', ?1, 200, 1)",
        params![cr_body],
    )
    .unwrap();

    let all = find_missing_cited_classics(&w, Some("all"), 20).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|c| c.cited_by_count == 2));
    assert!(all.iter().all(|c| c.doi.as_deref() != Some("10.1000/owned")));

    let books = find_missing_cited_classics(&w, Some("book"), 20).unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].title, "Functional Analysis");
    assert_eq!(books[0].work_category, "book");

    let papers = find_missing_cited_classics(&w, Some("paper"), 20).unwrap();
    assert_eq!(papers.len(), 1);
    assert_eq!(papers[0].title, "On Spectral Operators");
    assert_eq!(papers[0].work_category, "paper");
}

#[test]
fn excludes_already_owned_books_and_papers_across_fuzzy_variants_without_false_positives() {
    let db = Database::in_memory().unwrap();
    let w = db.writer();
    insert_source_root(
        &w,
        &NewSourceRoot {
            id: "r1".into(),
            label: "Math".into(),
            root_path: "/tmp/math".into(),
            is_network_or_cloud: false,
        },
    )
    .unwrap();

    let citer = create_heuristic_document(&w, "Citing Survey").unwrap();
    w.execute(
        "UPDATE documents SET doi = '10.1000/survey-1' WHERE id = ?1",
        params![citer],
    )
    .unwrap();

    // 1. Owned book with ISBN-10 and structured author (no DOI) -> cited with ISBN-13 & unstructured
    let hartshorne = create_heuristic_document(&w, "Algebraic Geometry").unwrap();
    w.execute(
        "UPDATE documents SET work_type = 'book', isbn = '0-387-90244-9', year = 1977 WHERE id = ?1",
        params![hartshorne],
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Hartshorne', 'Robin', 'hartshorne')",
        params![hartshorne],
    )
    .unwrap();

    // 2. Owned book with subtitle (Brezis) -> should NOT exclude Rudin's Functional Analysis!
    let brezis = create_heuristic_document(
        &w,
        "Functional Analysis, Sobolev Spaces and Partial Differential Equations",
    )
    .unwrap();
    w.execute(
        "UPDATE documents SET work_type = 'book', year = 2011 WHERE id = ?1",
        params![brezis],
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Brezis', 'Haim', 'brezis')",
        params![brezis],
    )
    .unwrap();

    // 3. Owned book with subtitle -> cited without subtitle by same author
    let folland = create_heuristic_document(&w, "Real Analysis: Modern Techniques and Their Applications").unwrap();
    w.execute(
        "UPDATE documents SET work_type = 'book', year = 1999 WHERE id = ?1",
        params![folland],
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Folland', 'Gerald', 'folland')",
        params![folland],
    )
    .unwrap();

    // 4. Owned unenriched heuristic PDF (no document_authors, no DOI/ISBN)
    let evans = create_heuristic_document(&w, "Evans - Partial Differential Equations").unwrap();
    insert_file_record(
        &w,
        &NewFileRecord {
            document_id: evans,
            root_id: "r1",
            rel_path: "Books/Evans - Partial Differential Equations.pdf",
            format: "pdf",
            size_bytes: 100,
            mtime_ns: 1,
            blake3_hash: "h-evans",
            index_state: "ready",
        },
    )
    .unwrap();

    // 5. Owned book with DOI -> cited via chapter DOI suffix `_4`
    let kato = create_heuristic_document(&w, "Perturbation Theory for Linear Operators").unwrap();
    w.execute(
        "UPDATE documents SET work_type = 'book', doi = '10.1007/978-3-642-66282-9' WHERE id = ?1",
        params![kato],
    )
    .unwrap();

    // 6. Owned paper Part I -> Part II by same author MUST still be suggested!
    let part1 = create_heuristic_document(&w, "Regularity for Navier-Stokes Equations I").unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Smith', 'Alice', 'smith')",
        params![part1],
    )
    .unwrap();

    // 7. Owned paper with minor typographic variant (en-dash vs hyphen, trailing period)
    let ckn = create_heuristic_document(
        &w,
        "Partial regularity of suitable weak solutions of the Navier-Stokes equations",
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Caffarelli', 'Luis', 'caffarelli')",
        params![ckn],
    )
    .unwrap();

    let cr_body = r#"{
        "message": {
            "reference": [
                {"ISBN": "978-0-387-90244-9", "volume-title": "Algebraic Geometry", "author": "R. Hartshorne", "year": "1977"},
                {"unstructured": "R. Hartshorne, Algebraic Geometry, Graduate Texts in Mathematics 52, Springer-Verlag, New York, 1977."},
                {"volume-title": "Real Analysis", "author": "G. B. Folland", "year": "1999"},
                {"volume-title": "Partial Differential Equations", "author": "L. C. Evans", "year": "1998"},
                {"unstructured": "L. C. Evans, Partial Differential Equations, AMS, 1998."},
                {"DOI": "10.1007/978-3-642-66282-9_4", "volume-title": "Chapter 4: Stability Theorems", "author": "T. Kato", "year": "1976"},
                {"article-title": "Partial regularity of suitable weak solutions of the Navier–Stokes equations.", "author": "L. Caffarelli", "journal-title": "Comm. Pure Appl. Math.", "year": "1982"},
                {"ISBN": "9780070542365", "volume-title": "Functional Analysis", "author": "W. Rudin", "year": "1991"},
                {"DOI": "10.1000/smith-part2", "article-title": "Regularity for Navier-Stokes Equations II", "author": "A. Smith", "journal-title": "Invent. Math.", "year": "2022"}
            ]
        }
    }"#;
    w.execute(
        "INSERT INTO metadata_http_cache (source, lookup_key, response_body, status_code, fetched_at)
         VALUES ('crossref', 'doi:10.1000/survey-1', ?1, 200, 1)",
        params![cr_body],
    )
    .unwrap();

    let res = find_missing_cited_classics(&w, Some("all"), 20).unwrap();
    let titles: Vec<&str> = res.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["Functional Analysis", "Regularity for Navier-Stokes Equations II"],
        "Expected only Rudin's Functional Analysis and Smith's Part II, got: {titles:?}"
    );
}

#[test]
fn resolve_citation_snippet_matches_owned_identifiers_and_fuzzy_bib_entries() {
    use crate::db::repos::docs::NewFileRecord;
    use crate::db::repos::roots::{insert_source_root, NewSourceRoot};
    use crate::db::Database;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("cite_bridge.sqlite"), 2).unwrap();
    let w = db.writer();
    insert_source_root(
        &w,
        &NewSourceRoot {
            id: "r1".into(),
            label: "Papers".into(),
            root_path: "/tmp/papers".into(),
            is_network_or_cloud: false,
        },
    )
    .unwrap();

    let add_with_file = |title: &str, name: &str| -> i64 {
        let doc_id = create_heuristic_document(&w, title).unwrap();
        let rel = format!("{name}.pdf");
        let hash = format!("b3_{name}");
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: &rel,
                format: "pdf",
                size_bytes: 1024,
                mtime_ns: 1,
                blake3_hash: &hash,
                index_state: "ready",
            },
        )
        .unwrap();
        doc_id
    };

    let citing = add_with_file("Current Survey Paper", "survey");
    let hartshorne = add_with_file("Algebraic Geometry", "hartshorne");
    w.execute(
        "UPDATE documents SET work_type = 'book', year = 1977, isbn = '0-387-90244-9' WHERE id = ?1",
        params![hartshorne],
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Hartshorne', 'Robin', 'hartshorne')",
        params![hartshorne],
    )
    .unwrap();

    let ckn = add_with_file(
        "Partial regularity of suitable weak solutions of the Navier-Stokes equations",
        "ckn82",
    );
    w.execute(
        "UPDATE documents SET year = 1982, doi = '10.1002/cpa.3160350604' WHERE id = ?1",
        params![ckn],
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Caffarelli', 'Luis', 'caffarelli')",
        params![ckn],
    )
    .unwrap();

    let part1 = add_with_file("Regularity for Navier-Stokes Equations I", "part1");
    w.execute(
        "UPDATE documents SET year = 2021 WHERE id = ?1",
        params![part1],
    )
    .unwrap();
    w.execute(
        "INSERT INTO document_authors (document_id, role, position, family_name, given_name, name_norm)
         VALUES (?1, 'author', 0, 'Smith', 'Alice', 'smith')",
        params![part1],
    )
    .unwrap();

    // 1. Unstructured book entry without ISBN matches Hartshorne via title + author + year
    let m1 = resolve_citation_snippet_in_library(
        &w,
        Some(citing),
        "[Har77] R. Hartshorne, Algebraic Geometry, Graduate Texts in Mathematics 52, Springer, 1977.",
    )
    .unwrap()
    .expect("should match Hartshorne");
    assert_eq!(m1.document_id, hartshorne);

    // 2. Entry with typographic en-dash and no DOI still matches CKN82
    let m2 = resolve_citation_snippet_in_library(
        &w,
        Some(citing),
        "[CKN82] L. Caffarelli, R. Kohn, L. Nirenberg, Partial regularity of suitable weak solutions of the Navier–Stokes equations, Comm. Pure Appl. Math. 35 (1982), 771–831.",
    )
    .unwrap()
    .expect("should match CKN82");
    assert_eq!(m2.document_id, ckn);

    // 3. Exact DOI match
    let m3 = resolve_citation_snippet_in_library(
        &w,
        Some(citing),
        "[14] See https://doi.org/10.1002/cpa.3160350604 for details.",
    )
    .unwrap()
    .expect("should match CKN82 by DOI");
    assert_eq!(m3.document_id, ckn);
    assert_eq!(m3.source, "doi");

    // 4. Unowned Part II must NOT falsely match owned Part I
    let miss = resolve_citation_snippet_in_library(
        &w,
        Some(citing),
        "[Sm22] A. Smith, Regularity for Navier-Stokes Equations II, Invent. Math., 2022.",
    )
    .unwrap();
    assert!(miss.is_none(), "Part II should not match Part I: {miss:?}");
}

#[test]
fn builds_collection_citation_graph_with_and_without_external_neighbors() {
    use crate::db::repos::docs::NewFileRecord;
    use crate::db::repos::roots::{insert_source_root, NewSourceRoot};

    let dir = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&dir.path().join("col_graph.sqlite"), 2).unwrap();
    {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Papers".into(),
                root_path: "/tmp/r1".into(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let add_doc = |title: &str, year: i64, hash: &str| -> i64 {
            let did = create_heuristic_document(&w, title).unwrap();
            w.execute("UPDATE documents SET year = ?1 WHERE id = ?2", params![year, did])
                .unwrap();
            let rel = format!("{hash}.pdf");
            insert_file_record(
                &w,
                &NewFileRecord {
                    document_id: did,
                    root_id: "r1",
                    rel_path: &rel,
                    format: "pdf",
                    size_bytes: 100,
                    mtime_ns: 1,
                    blake3_hash: hash,
                    index_state: "ready",
                },
            )
            .unwrap();
            did
        };
        let d1 = add_doc("Foundations of Hodge Theory", 1978, "d1");
        let d2 = add_doc("Non-abelian Hodge Correspondence", 1992, "d2");
        let d3 = add_doc("External Survey on Higgs Bundles", 2018, "d3");

        w.execute(
            "INSERT INTO collections (id, name, color_hex, sort_order, created_at, updated_at)
             VALUES (10, 'Hodge', '#3b82f6', 0, 1, 1)",
            [],
        )
        .unwrap();
        w.execute(
            "INSERT INTO collection_documents (collection_id, document_id, added_at)
             VALUES (10, ?1, 1), (10, ?2, 1)",
            params![d1, d2],
        )
        .unwrap();
        // d2 cites d1 (internal); d3 cites d1 (external neighbor)
        w.execute(
            "INSERT INTO document_citations (citing_doc_id, cited_doc_id, source)
             VALUES (?1, ?2, 'doi'), (?3, ?2, 'arxiv')",
            params![d2, d1, d3],
        )
        .unwrap();
    }

    let inner = build_collection_citation_graph(&db, 10, false).unwrap();
    assert_eq!(inner.collection_name, "Hodge");
    assert_eq!(inner.nodes.len(), 2);
    assert_eq!(inner.edges.len(), 1);
    assert!(inner.nodes.iter().all(|n| n.in_collection));

    let with_ext = build_collection_citation_graph(&db, 10, true).unwrap();
    assert_eq!(with_ext.nodes.len(), 3);
    assert_eq!(with_ext.edges.len(), 2);
    assert_eq!(with_ext.nodes.iter().filter(|n| !n.in_collection).count(), 1);

    // Add an isolated 4th book to verify full-catalog citation graph filtering
    {
        let w = db.writer();
        let d4 = create_heuristic_document(&w, "Algebraic Geometry Textbook").unwrap();
        w.execute(
            "UPDATE documents SET year = 1977, work_type = 'book' WHERE id = ?1",
            params![d4],
        )
        .unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d4,
                root_id: "r1",
                rel_path: "d4.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "d4",
                index_state: "ready",
            },
        )
        .unwrap();
    }

    let cat_connected = build_catalog_citation_graph(&db, false, 200).unwrap();
    assert_eq!(cat_connected.collection_id, 0);
    assert_eq!(cat_connected.total_documents, 4);
    assert_eq!(cat_connected.nodes.len(), 3);
    assert_eq!(cat_connected.edges.len(), 2);

    let cat_all = build_catalog_citation_graph(&db, true, 200).unwrap();
    assert_eq!(cat_all.total_documents, 4);
    assert_eq!(cat_all.nodes.len(), 4);
    assert_eq!(cat_all.edges.len(), 2);
    assert!(cat_all.nodes.iter().any(|n| n.work_type == "book"));
}
