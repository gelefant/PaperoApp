use super::context::{gather_document_identifiers, GatheredDocContext};
use super::merge::replace_authors_in_tx;
use super::scoring::{
    absorb_hits, book_vs_article_factor, context_verification_factor, parsed_article_page_count,
    verify_candidate_against_context, word_stem_without_last_char,
};
use super::waterfall::{enrich_record_from_same_work, resolve_record_journal_fields};
use super::*;
use crate::db::Database;
use crate::metadata::models::{BibliographicRecord, CandidateMatch, ExtractedIdentifiers, WorkType};
use crate::text_norm::normalize_math_text;
use rusqlite::params;
use crate::db::repos::docs::{create_heuristic_document, insert_file_record, NewFileRecord};
use crate::db::repos::roots::{insert_source_root, NewSourceRoot};
use tempfile::tempdir;

#[test]
fn search_documents_metadata_filters_work_category_and_sorts_alphabetically() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("meta_filter.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Library".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();

        let add_doc = |title: &str,
                           work_type: &str,
                           family: Option<&str>,
                           given: &str,
                           year: Option<i64>,
                           rel: &str| {
            let doc_id = create_heuristic_document(&w, title).unwrap();
            w.execute(
                "UPDATE documents SET work_type = ?1, year = ?2 WHERE id = ?3",
                params![work_type, year, doc_id],
            )
            .unwrap();
            if let Some(fam) = family {
                replace_authors_in_tx(
                    &w,
                    doc_id,
                    &[BibliographicAuthor {
                        family_name: fam.to_string(),
                        given_name: given.to_string(),
                        role: "author".to_string(),
                    }],
                )
                .unwrap();
            }
            insert_file_record(
                &w,
                &NewFileRecord {
                    document_id: doc_id,
                    root_id: "r1",
                    rel_path: rel,
                    format: "pdf",
                    size_bytes: 100,
                    mtime_ns: 0,
                    blake3_hash: rel,
                    index_state: "bm25_done",
                },
            )
            .unwrap();
        };

        add_doc(
            "Zeta Functions on Varieties",
            "article",
            Some("Grothendieck"),
            "Alexander",
            Some(1964),
            "groth.pdf",
        );
        add_doc(
            "Algebraic Geometry",
            "book",
            Some("Hartshorne"),
            "Robin",
            Some(1977),
            "hartshorne.pdf",
        );
        add_doc(
            "Mixed Finite Elements for Saddle Point Problems",
            "article",
            Some("Brezzi"),
            "Franco",
            Some(1974),
            "brezzi.pdf",
        );
        add_doc(
            "Approximation by Polynomials",
            "article",
            Some("Čebyšev"),
            "Pafnuty",
            Some(1854),
            "cebysev.pdf",
        );
        add_doc(
            "Notes Without Author",
            "book",
            None,
            "",
            None,
            "anon_book.pdf",
        );
    }

    let r = db.reader();

    // 1. Filter only papers vs only books
    let papers = search_documents_metadata(
        &r,
        &MetadataSearchFilter {
            work_category: Some("paper".into()),
            sort_by: Some("title".into()),
            sort_dir: Some("asc".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(papers.len(), 3);
    assert!(papers.iter().all(|d| d.work_type != "book"));
    assert_eq!(papers[0].title, "Approximation by Polynomials");
    assert_eq!(papers[1].title, "Mixed Finite Elements for Saddle Point Problems");
    assert_eq!(papers[2].title, "Zeta Functions on Varieties");

    let books = search_documents_metadata(
        &r,
        &MetadataSearchFilter {
            work_category: Some("book".into()),
            sort_by: Some("title".into()),
            sort_dir: Some("desc".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(books.len(), 2);
    assert!(books.iter().all(|d| d.work_type == "book"));
    assert_eq!(books[0].title, "Notes Without Author");
    assert_eq!(books[1].title, "Algebraic Geometry");

    // 2. Sort by author ascending and descending (empty authors stay last)
    let by_author_asc = search_documents_metadata(
        &r,
        &MetadataSearchFilter {
            sort_by: Some("author".into()),
            sort_dir: Some("asc".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let asc_authors: Vec<&str> = by_author_asc.iter().map(|d| d.authors_summary.as_str()).collect();
    assert_eq!(
        asc_authors,
        vec![
            "Brezzi, Franco",
            "Čebyšev, Pafnuty",
            "Grothendieck, Alexander",
            "Hartshorne, Robin",
            "",
        ]
    );

    let by_author_desc = search_documents_metadata(
        &r,
        &MetadataSearchFilter {
            sort_by: Some("author".into()),
            sort_dir: Some("desc".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let desc_authors: Vec<&str> = by_author_desc.iter().map(|d| d.authors_summary.as_str()).collect();
    assert_eq!(
        desc_authors,
        vec![
            "Hartshorne, Robin",
            "Grothendieck, Alexander",
            "Čebyšev, Pafnuty",
            "Brezzi, Franco",
            "",
        ]
    );
}

#[test]
fn guided_lookup_uses_only_locked_fields_and_replaces_wrong_unlocked_metadata() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("guided.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();
    let cfg = AppConfig::default();

    let doc_id = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Library".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();

        let doc_id = create_heuristic_document(&w, "Wrong Conference Paper").unwrap();
        w.execute(
            "UPDATE documents SET
                work_type = 'inproceedings',
                journal_full = 'Wrong Journal',
                booktitle = 'Proceedings of Wrong Conf',
                year = 2019,
                doi = '10.9999/wrong.2019',
                raw_mrlookup_bibtex = '@inproceedings{wrong2019, title={Wrong}}',
                metadata_source = 'crossref'
             WHERE id = ?1",
            params![doc_id],
        )
        .unwrap();
        replace_authors_in_tx(
            &w,
            doc_id,
            &[BibliographicAuthor {
                family_name: "Smith".into(),
                given_name: "John".into(),
                role: "author".into(),
            }],
        )
        .unwrap();
        let file_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: "brezzi1974.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 0,
                blake3_hash: "hash_brezzi",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        // Noisy passage containing a cited paper's DOI on page 1
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 8, 'See also doi:10.1234/cited.noisy.paper for background.', X'')",
            params![doc_id, file_id],
        )
        .unwrap();
        doc_id
    };

    // Case 1: User enters & locks only the Title, resetting wrong unlocked fields
    let edit_title = ManualMetadataEdit {
        document_id: doc_id,
        work_type: "inproceedings".into(),
        title: "On the existence, uniqueness and approximation of saddle-point problems".into(),
        authors: vec![BibliographicAuthor {
            family_name: "Smith".into(),
            given_name: "John".into(),
            role: "author".into(),
        }],
        journal_abbrev: None,
        journal_full: Some("Wrong Journal".into()),
        booktitle: Some("Proceedings of Wrong Conf".into()),
        series: None,
        volume: None,
        issue_number: None,
        year: Some(2019),
        pages: None,
        edition: None,
        publisher: None,
        address: None,
        isbn: None,
        issn: None,
        doi: Some("10.9999/wrong.2019".into()),
        arxiv_id: None,
        mr_number: None,
        mr_reviewer: None,
        zbl_number: None,
        url: None,
        msc_primary: None,
        msc_secondary: vec![],
        abstract_text: None,
        citation_key_override: None,
        exclude_from_cloud_llm: false,
        tags: vec!["fem".into()],
        edited_fields: vec!["title".into()],
    };

    let after_reset = apply_manual_metadata_edit_with_locks(
        &db,
        &edit_title,
        Some(&["title".to_string()]),
        true,
    )
    .unwrap();

    assert_eq!(after_reset.manual_locked_fields, vec!["title".to_string()]);
    assert!(after_reset.authors.is_empty());
    assert_eq!(after_reset.journal_full, None);
    assert_eq!(after_reset.booktitle, None);
    assert_eq!(after_reset.doi, None);
    assert_eq!(after_reset.year, None);
    assert_eq!(after_reset.raw_mrlookup_bibtex, None);
    assert_eq!(after_reset.tags, vec!["fem".to_string()]);

    let ids = gather_document_identifiers(&db, &cfg, doc_id).unwrap();
    assert_eq!(
        ids.heuristic_title.as_deref(),
        Some("On the existence, uniqueness and approximation of saddle-point problems")
    );
    // Must ignore cited DOI in PDF text and cleared wrong metadata
    assert_eq!(ids.doi, None);
    assert_eq!(ids.heuristic_first_author, None);
    assert_eq!(ids.heuristic_year, None);

    // Apply resolved online record -> fills unlocked fields while keeping locked user title
    let resolved_rec = BibliographicRecord {
        work_type: WorkType::Article,
        title: "On the existence, uniqueness and approximation of saddle-point problems arising from Lagrangian multipliers".into(),
        authors: vec![BibliographicAuthor {
            family_name: "Brezzi".into(),
            given_name: "Franco".into(),
            role: "author".into(),
        }],
        journal_abbrev: Some("RAIRO Anal. Numér.".into()),
        journal_full: Some("Revue Française d'Automatique, Informatique, Recherche Opérationnelle. Analyse Numérique".into()),
        volume: Some("8".into()),
        issue_number: Some("R-2".into()),
        year: Some(1974),
        pages: Some("129--151".into()),
        mr_number: Some("0365287".into()),
        zbl_number: Some("0302.65067".into()),
        msc_primary: Some("65N30".into()),
        source: "zbmath".into(),
        ..Default::default()
    };
    {
        let w = db.writer();
        apply_record_respecting_locks(&w, doc_id, &resolved_rec, false).unwrap();
    }
    let final_meta = get_document_metadata(&db, doc_id).unwrap();
    // Locked title kept verbatim
    assert_eq!(
        final_meta.title,
        "On the existence, uniqueness and approximation of saddle-point problems"
    );
    // Remaining unlocked fields populated cleanly
    assert_eq!(final_meta.authors.len(), 1);
    assert_eq!(final_meta.authors[0].family_name, "Brezzi");
    assert_eq!(final_meta.journal_abbrev.as_deref(), Some("RAIRO Anal. Numér."));
    assert_eq!(final_meta.booktitle, None);
    assert_eq!(final_meta.year, Some(1974));
    assert_eq!(final_meta.pages.as_deref(), Some("129--151"));
    assert_eq!(final_meta.mr_number.as_deref(), Some("0365287"));
    assert_eq!(final_meta.metadata_source.as_deref(), Some("zbmath"));

    // Case 2: User unlocks Title and locks ONLY Authors ("De Giorgi, Ennio")
    let mut edit_author_only = edit_title.clone();
    edit_author_only.authors = vec![BibliographicAuthor {
        family_name: "De Giorgi".into(),
        given_name: "Ennio".into(),
        role: "author".into(),
    }];
    edit_author_only.edited_fields = vec!["authors".into()];
    let after_author_lock = apply_manual_metadata_edit_with_locks(
        &db,
        &edit_author_only,
        Some(&["authors".to_string()]),
        true,
    )
    .unwrap();
    assert_eq!(after_author_lock.manual_locked_fields, vec!["authors".to_string()]);
    assert_eq!(after_author_lock.title, "brezzi1974");
    let ids_author = gather_document_identifiers(&db, &cfg, doc_id).unwrap();
    assert_eq!(ids_author.heuristic_title, None);
    assert_eq!(ids_author.heuristic_first_author.as_deref(), Some("De Giorgi, Ennio"));
}

#[tokio::test]
async fn resolve_document_metadata_respects_custom_source_priority_and_fallback() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("prio.db"), 2).unwrap();
    let mut cfg = AppConfig {
        crossref_enabled: false,
        dblp_enabled: false,
        openalex_enabled: false,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let mut clients = WaterfallClients::from_config(&cfg).unwrap();
    clients.mrlookup = clients
        .mrlookup
        .with_endpoint("http://127.0.0.1:9/offline", std::time::Duration::from_millis(1));

    let title = "On the existence uniqueness and approximation of saddle point problems";
    let mrlookup_cache_key = format!("q:ti={}:au=brezzi:yr=0", normalize_math_text(title));
    let zbmath_cache_key = format!("q:{}", normalize_math_text(&format!("{title} Brezzi")));

    let mr_html = r#"<html><body><pre>
@article {MR0365287,
AUTHOR = {Brezzi, Franco},
 TITLE = {On the existence, uniqueness and approximation of saddle-point problems arising from {L}agrangian multipliers},
   JOURNAL = {Rev. Fran\c{c}aise Automat. Informat. Recherche Op\'{e}rationnelle S\'{e}r. Rouge},
VOLUME = {8},
  YEAR = {1974},
 PAGES = {129--151},
  MRCLASS = {65N30},
  MRNUMBER = {0365287},
}
</pre></body></html>"#;

    let zb_json = r#"{
        "result": [{
            "id": 30265067,
            "identifier": "0302.65067",
            "title": {"title": "On the existence, uniqueness and approximation of saddle-point problems arising from Lagrangian multipliers"},
            "contributors": {"authors": [{"name": "Brezzi, Franco"}]},
            "year": "1974",
            "msc": [{"code": "65N30"}],
            "source": {"series": [{"short_title": "RAIRO Anal. Numer.", "title": "RAIRO Analyse Numerique", "volume": "8", "pages": "129-151"}]}
        }]
    }"#;

    store_http_cache(&db, "mrlookup", &mrlookup_cache_key, 200, mr_html).unwrap();
    store_http_cache(&db, "zbmath", &zbmath_cache_key, 200, zb_json).unwrap();

    let make_locked_doc = || {
        let doc_id = {
            let w = db.writer();
            create_heuristic_document(&w, title).unwrap()
        };
        apply_manual_metadata_edit_with_locks(
            &db,
            &ManualMetadataEdit {
                document_id: doc_id,
                work_type: "article".into(),
                title: title.into(),
                authors: vec![BibliographicAuthor {
                    family_name: "Brezzi".into(),
                    given_name: "Franco".into(),
                    role: "author".into(),
                }],
                journal_abbrev: None,
                journal_full: None,
                booktitle: None,
                series: None,
                volume: None,
                issue_number: None,
                year: None,
                pages: None,
                edition: None,
                publisher: None,
                address: None,
                isbn: None,
                issn: None,
                doi: None,
                arxiv_id: None,
                mr_number: None,
                mr_reviewer: None,
                zbl_number: None,
                url: None,
                msc_primary: None,
                msc_secondary: vec![],
                abstract_text: None,
                citation_key_override: None,
                exclude_from_cloud_llm: false,
                tags: vec![],
                edited_fields: vec!["title".into(), "authors".into()],
            },
            Some(&["title".into(), "authors".into()]),
            true,
        )
        .unwrap();
        doc_id
    };

    // 1. MRLookup prioritized ahead of zbMATH -> MRLookup wins
    cfg.metadata_source_priority = vec!["mrlookup".into(), "zbmath".into()];
    let doc1 = make_locked_doc();
    let out1 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc1,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out1.status, "updated");
    assert_eq!(out1.source.as_deref(), Some("mrlookup"));
    let meta1 = get_document_metadata(&db, doc1).unwrap();
    assert_eq!(meta1.mr_number.as_deref(), Some("0365287"));

    // 2. zbMATH prioritized ahead of MRLookup -> zbMATH wins
    cfg.metadata_source_priority = vec!["zbmath".into(), "mrlookup".into()];
    let doc2 = make_locked_doc();
    let out2 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc2,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out2.status, "updated");
    assert_eq!(out2.source.as_deref(), Some("zbmath"));
    let meta2 = get_document_metadata(&db, doc2).unwrap();
    assert_eq!(meta2.zbl_number.as_deref(), Some("0302.65067"));

    // 3. MRLookup #1 returns empty -> automatically falls back to #2 zbMATH
    store_http_cache(&db, "mrlookup", &mrlookup_cache_key, 200, "<html><body>No matches</body></html>").unwrap();
    cfg.metadata_source_priority = vec!["mrlookup".into(), "zbmath".into()];
    let doc3 = make_locked_doc();
    let out3 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc3,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out3.status, "updated");
    assert_eq!(out3.source.as_deref(), Some("zbmath"));
}

#[test]
fn set_document_metadata_verified_persists_filters_and_skips_bulk_scan() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("verified.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    let (doc_a, doc_b) = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Lib".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let a = create_heuristic_document(&w, "Paper Alpha").unwrap();
        let b = create_heuristic_document(&w, "Paper Beta").unwrap();
        for (doc_id, rel, hash) in [(a, "alpha.pdf", "hash_ver_0"), (b, "beta.pdf", "hash_ver_1")] {
            insert_file_record(
                &w,
                &NewFileRecord {
                    document_id: doc_id,
                    root_id: "r1",
                    rel_path: rel,
                    format: "pdf",
                    size_bytes: 100,
                    mtime_ns: 1,
                    blake3_hash: hash,
                    index_state: "bm25_done",
                },
            )
            .unwrap();
        }
        (a, b)
    };

    let meta_a = set_document_metadata_verified(&db, doc_a, true).unwrap();
    assert!(meta_a.metadata_verified);
    assert!(!get_document_metadata(&db, doc_b).unwrap().metadata_verified);

    let r = db.reader();
    let verified_only = search_documents_metadata(
        &r,
        &MetadataSearchFilter {
            verified_filter: Some("verified".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(verified_only.len(), 1);
    assert_eq!(verified_only[0].document_id, doc_a);
    assert!(verified_only[0].metadata_verified);

    let unverified_only = search_documents_metadata(
        &r,
        &MetadataSearchFilter {
            verified_filter: Some("unverified".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(unverified_only.len(), 1);
    assert_eq!(unverified_only[0].document_id, doc_b);
    assert!(!unverified_only[0].metadata_verified);

    // Verified document is skipped by bulk metadata scans even if heuristic or force-all
    let bulk_unres = list_documents_for_bulk_metadata(&r, true).unwrap();
    assert_eq!(bulk_unres.len(), 1);
    assert_eq!(bulk_unres[0].0, doc_b);
    let bulk_all = list_documents_for_bulk_metadata(&r, false).unwrap();
    assert_eq!(bulk_all.len(), 1);
    assert_eq!(bulk_all[0].0, doc_b);
    drop(r);

    // Unchecking restores normal state and cleans empty archive
    let meta_a2 = set_document_metadata_verified(&db, doc_a, false).unwrap();
    assert!(!meta_a2.metadata_verified);
    let r2 = db.reader();
    assert_eq!(list_documents_for_bulk_metadata(&r2, true).unwrap().len(), 2);
}

#[tokio::test]
async fn verified_metadata_cannot_be_modified_by_search_or_extraction() {
    use crate::db::repos::docs::enqueue_index_job;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("verified_protect.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();
    let pdf_file = root_path.join("confirmed.pdf");
    std::fs::write(&pdf_file, b"%PDF-1.4\n%mock\n").unwrap();

    let doc_id = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Docs".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let d = create_heuristic_document(&w, "Confirmed Custom Title").unwrap();
        let f_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d,
                root_id: "r1",
                rel_path: "confirmed.pdf",
                format: "pdf",
                size_bytes: 15,
                mtime_ns: 1,
                blake3_hash: "hash-confirmed",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        enqueue_index_job(&w, f_id, "metadata", 10).unwrap();
        d
    };

    set_document_metadata_verified(&db, doc_id, true).unwrap();

    // Queued metadata job must be cleared on verify and skipped by background runner
    let remaining_jobs: i64 = db
        .reader()
        .query_row(
            "SELECT COUNT(*) FROM index_jobs WHERE stage = 'metadata'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining_jobs, 0);

    // Local extraction must NOT overwrite verified title/DOI/ISBN even on heuristic source
    {
        let w = db.writer();
        let ids = ExtractedIdentifiers {
            heuristic_title: Some("Extracted Different Title".into()),
            doi: Some("10.1000/overwrite-attempt".into()),
            isbn: Some("9780387902449".into()),
            ..Default::default()
        };
        apply_extracted_identifiers_to_doc(&w, doc_id, &ids, None).unwrap();

        let external_rec = BibliographicRecord {
            source: "crossref".into(),
            title: "Remote Overwrite Title".into(),
            doi: Some("10.1000/remote".into()),
            year: Some(2005),
            ..Default::default()
        };
        apply_record_respecting_locks(&w, doc_id, &external_rec, false).unwrap();
    }

    let cfg = AppConfig::default();
    let clients = WaterfallClients::from_config(&cfg).unwrap();
    let outcome = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_id,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(outcome.status, "verified_locked");

    let processed = run_pending_metadata_jobs(&db, &clients, &cfg, 10).await.unwrap();
    assert_eq!(processed, 0);

    let after = get_document_metadata(&db, doc_id).unwrap();
    assert_eq!(after.title, "Confirmed Custom Title");
    assert!(after.doi.is_none());
    assert!(after.year.is_none());
    assert!(after.metadata_verified);
}

#[tokio::test]
async fn resolve_document_metadata_bridges_page1_doi_into_mrlookup_and_heals_stale_doi() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("doi_bridge.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    let cfg = AppConfig {
        metadata_source_priority: vec!["mrlookup".into(), "crossref".into()],
        zbmath_enabled: false,
        dblp_enabled: false,
        openalex_enabled: false,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    let doc_id = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Lib".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let doc_id = create_heuristic_document(&w, "scan_001").unwrap();
        // Simulate a previously truncated Elsevier SICI DOI stuck in documents.doi
        w.execute(
            "UPDATE documents SET doi = '10.1016/s0022-1236(02' WHERE id = ?1",
            params![doc_id],
        )
        .unwrap();
        let file_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: "scan_001.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "hash_els_doi",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        // Page 1 has blatant Elsevier DOI with parentheses, even though header layout is messy
        let p1 = "JOURNAL OF FUNCTIONAL ANALYSIS 190 (2002) 1-42\n\
                  AVAILABLE ONLINE AT HTTP://WWW.IDEALIBRARY.COM\n\
                  doi:10.1016/S0022-1236(02)00045-2\n\
                  Sobolev Spaces on Metric Measure Spaces — Piotr Hajlasz\n\
                  Abstract. We establish sharp Sobolev embeddings on general metric measure spaces.";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 30, ?3, X'')",
            params![doc_id, file_id, p1],
        )
        .unwrap();
        doc_id
    };

    let full_doi = "10.1016/s0022-1236(02)00045-2";
    let cr_doi_json = r#"{
        "status": "ok",
        "message": {
            "DOI": "10.1016/s0022-1236(02)00045-2",
            "type": "journal-article",
            "title": ["Sobolev spaces on metric-measure spaces"],
            "author": [{"family": "Hajlasz", "given": "Piotr"}],
            "container-title": ["Journal of Functional Analysis"],
            "volume": "190",
            "page": "1-42",
            "published-print": {"date-parts": [[2002]]}
        }
    }"#;
    store_http_cache(&db, "crossref", &format!("doi:{full_doi}"), 200, cr_doi_json).unwrap();

    // MRLookup receives the clean bridged title + author from Crossref and wins at #1!
    let mr_ck = format!(
        "q:ti={}:au=hajlasz:yr=0",
        normalize_math_text("Sobolev spaces on metric-measure spaces")
    );
    let mr_html = r#"<html><body><pre>
@article {MR1906745,
AUTHOR = {Haj\l asz, Piotr},
 TITLE = {Sobolev spaces on metric-measure spaces},
   JOURNAL = {J. Funct. Anal.},
VOLUME = {190},
  YEAR = {2002},
 PAGES = {1--42},
   MRCLASS = {46E35},
  MRNUMBER = {1906745},
}
</pre></body></html>"#;
    store_http_cache(&db, "mrlookup", &mr_ck, 200, mr_html).unwrap();

    let out = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_id,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out.status, "updated");
    assert_eq!(out.source.as_deref(), Some("mrlookup"));

    let meta = get_document_metadata(&db, doc_id).unwrap();
    assert_eq!(meta.mr_number.as_deref(), Some("1906745"));
    assert_eq!(meta.msc_primary.as_deref(), Some("46E35"));
    // DOI healed and merged from Crossref bridge even though MRLookup BibTeX lacked DOI!
    assert_eq!(meta.doi.as_deref(), Some(full_doi));
}

#[tokio::test]
async fn resolve_document_metadata_title_only_succeeds_with_preprint_and_published_duplicates() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("title_only.db"), 2).unwrap();
    let cfg = AppConfig {
        mrlookup_enabled_single: false,
        zbmath_enabled: false,
        crossref_enabled: true,
        dblp_enabled: false,
        openalex_enabled: false,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    let title = "Discontinuous Galerkin Methods on Polytopic Meshes";
    let doc_id = {
        let w = db.writer();
        create_heuristic_document(&w, title).unwrap()
    };
    // User locks ONLY the title (zero authors)
    apply_manual_metadata_edit_with_locks(
        &db,
        &ManualMetadataEdit {
            document_id: doc_id,
            work_type: "article".into(),
            title: title.into(),
            authors: vec![],
            journal_abbrev: None,
            journal_full: None,
            booktitle: None,
            series: None,
            volume: None,
            issue_number: None,
            year: None,
            pages: None,
            edition: None,
            publisher: None,
            address: None,
            isbn: None,
            issn: None,
            doi: None,
            arxiv_id: None,
            mr_number: None,
            mr_reviewer: None,
            zbl_number: None,
            url: None,
            msc_primary: None,
            msc_secondary: vec![],
            abstract_text: None,
            citation_key_override: None,
            exclude_from_cloud_llm: false,
            tags: vec![],
            edited_fields: vec!["title".into()],
        },
        Some(&["title".into()]),
        true,
    )
    .unwrap();

    // Crossref returns BOTH a preprint (listed first!) AND the published journal version with identical title
    let cr_list_json = r#"{
        "status": "ok",
        "message": {
            "items": [
                {
                    "DOI": "10.2139/ssrn.999999",
                    "type": "posted-content",
                    "title": ["Discontinuous Galerkin Methods on Polytopic Meshes"],
                    "author": [{"family": "Antonietti", "given": "Paola F."}],
                    "published-online": {"date-parts": [[2020]]}
                },
                {
                    "DOI": "10.1007/s00211-021-01234-5",
                    "type": "journal-article",
                    "title": ["Discontinuous Galerkin Methods on Polytopic Meshes"],
                    "author": [
                        {"family": "Antonietti", "given": "Paola F."},
                        {"family": "Cangiani", "given": "Andrea"}
                    ],
                    "container-title": ["Numerische Mathematik"],
                    "volume": "149",
                    "page": "345-382",
                    "published-print": {"date-parts": [[2021]]}
                },
                {
                    "DOI": "10.1007/unrelated",
                    "type": "journal-article",
                    "title": ["Finite Differences on Structured Grids"],
                    "author": [{"family": "Other", "given": "A."}],
                    "published-print": {"date-parts": [[2018]]}
                }
            ]
        }
    }"#;
    let ck = format!("q:{}", normalize_math_text(title));
    store_http_cache(&db, "crossref", &ck, 200, cr_list_json).unwrap();

    let out = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_id,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out.status, "updated");
    assert_eq!(out.source.as_deref(), Some("crossref"));

    let meta = get_document_metadata(&db, doc_id).unwrap();
    // Published Numerische Mathematik version wins over the preprint!
    assert_eq!(meta.journal_full.as_deref(), Some("Numerische Mathematik"));
    assert_eq!(meta.volume.as_deref(), Some("149"));
    assert_eq!(meta.pages.as_deref(), Some("345--382"));
    assert_eq!(meta.doi.as_deref(), Some("10.1007/s00211-021-01234-5"));
    assert_eq!(meta.authors.len(), 2);
}

#[tokio::test]
async fn resolve_document_metadata_blocks_bibliography_doi_and_false_positive_candidates() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("anti_fp.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    let cfg = AppConfig {
        mrlookup_enabled_single: false,
        zbmath_enabled: false,
        crossref_enabled: true,
        dblp_enabled: false,
        openalex_enabled: false,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    let doc_id = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Lib".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let doc_id = create_heuristic_document(&w, "preprint").unwrap();
        let file_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: "preprint.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "hash_anti_fp",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        let p1 = "Optimal Error Estimates for Mixed Finite Elements\n\
                  Franco Brezzi\n\
                  Abstract. We prove optimal convergence rates in L2 and H(div) norms for mixed elements.";
        let p18_bib = "References\n\
                       [12] X. TotallyWrong, Quantum Black Holes in AdS, doi:10.1007/cited-biblio-doi, 2020.";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 25, ?3, X''), (?1, ?2, 18, 0, 15, ?4, X'')",
            params![doc_id, file_id, p1, p18_bib],
        )
        .unwrap();
        doc_id
    };

    // Even if Crossref had the cited bibliography DOI cached AND returned a paper with similar title
    // by a completely different author ("TotallyWrong") not present anywhere on pages 1-2:
    let cited_json = r#"{
        "status": "ok",
        "message": {
            "DOI": "10.1007/cited-biblio-doi",
            "type": "journal-article",
            "title": ["Quantum Black Holes in AdS"],
            "author": [{"family": "TotallyWrong", "given": "X."}]
        }
    }"#;
    store_http_cache(&db, "crossref", "doi:10.1007/cited-biblio-doi", 200, cited_json).unwrap();

    let wrong_author_list = r#"{
        "status": "ok",
        "message": {
            "items": [{
                "DOI": "10.1007/wrong-author",
                "type": "journal-article",
                "title": ["Optimal Error Estimates for Mixed Finite Elements"],
                "author": [{"family": "NonExistentAuthor", "given": "Z."}],
                "published-print": {"date-parts": [[1975]]}
            }]
        }
    }"#;
    let q_ck = format!(
        "q:{}",
        normalize_math_text("Optimal Error Estimates for Mixed Finite Elements Brezzi")
    );
    let q_no_au_ck = format!(
        "q:{}",
        normalize_math_text("Optimal Error Estimates for Mixed Finite Elements")
    );
    store_http_cache(&db, "crossref", &q_ck, 200, wrong_author_list).unwrap();
    store_http_cache(&db, "crossref", &q_no_au_ck, 200, wrong_author_list).unwrap();

    let out = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_id,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();

    // Must NOT auto-update to either the bibliography paper or the wrong-author paper!
    assert_eq!(out.status, "unchanged");
    let meta = get_document_metadata(&db, doc_id).unwrap();
    assert_eq!(meta.doi, None);
    assert_eq!(meta.title, "Optimal Error Estimates for Mixed Finite Elements");
}

#[tokio::test]
async fn resolve_document_metadata_bridges_elsevier_pii_and_doiorg_csl_and_fuses_fields() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("wave2_bridge.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    let cfg = AppConfig {
        metadata_source_priority: vec!["mrlookup".into(), "crossref".into()],
        mrlookup_enabled_single: true,
        zbmath_enabled: false,
        crossref_enabled: true,
        dblp_enabled: false,
        openalex_enabled: false,
        datacite_enabled: true,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    // Subtest A: ScienceDirect filename `1-s2.0-S0021999118307125-main.pdf` with NO DOI on page 1
    // and OT1 ligatures ("Diﬀusion") -> Crossref `alternative-id` PII bridge resolves canonical title + DOI,
    // #1 MRLookup wins, and Cross-Source Field Fusion attaches DOI + abstract to MRLookup's record!
    let doc_pii = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Lib".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let doc_id = create_heuristic_document(&w, "1-s2.0-S0021999118307125-main").unwrap();
        let file_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: "1-s2.0-S0021999118307125-main.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "hash_pii_1",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        let p1 = "Discontinuous Galerkin Schemes for Diﬀusion Equations\n\
                  Franco Brezzi and L. Donatella Marini\n\
                  Abstract. We analyze discontinuous Galerkin discretizations for elliptic diffusion.";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 22, ?3, X'')",
            params![doc_id, file_id, p1],
        )
        .unwrap();
        doc_id
    };

    let pii_crossref_json = r#"{
        "status": "ok",
        "message": {
            "items": [{
                "DOI": "10.1016/j.jcp.2018.10.042",
                "type": "journal-article",
                "title": ["Discontinuous Galerkin Schemes for Diffusion Equations"],
                "author": [
                    {"family": "Brezzi", "given": "Franco"},
                    {"family": "Marini", "given": "L. Donatella"}
                ],
                "container-title": ["Journal of Computational Physics"],
                "volume": "378",
                "page": "120-144",
                "abstract": "<jats:p>Canonical abstract from Crossref.</jats:p>",
                "published-print": {"date-parts": [[2019]]}
            }]
        }
    }"#;
    store_http_cache(&db, "crossref", "pii:S0021999118307125", 200, pii_crossref_json).unwrap();

    let mr_ck = format!(
        "q:ti={}:au=brezzi:yr=0",
        normalize_math_text("Discontinuous Galerkin Schemes for Diffusion Equations")
    );
    let mr_html = r#"<html><body><pre>
@article {MR3881234,
AUTHOR = {Brezzi, Franco and Marini, L. Donatella},
 TITLE = {Discontinuous {G}alerkin schemes for diffusion equations},
   JOURNAL = {J. Comput. Phys.},
  FJOURNAL = {Journal of Computational Physics},
VOLUME = {378},
  YEAR = {2019},
 PAGES = {120--144},
   MRCLASS = {65N30},
  MRNUMBER = {3881234},
}
</pre></body></html>"#;
    store_http_cache(&db, "mrlookup", &mr_ck, 200, mr_html).unwrap();

    let out_pii = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_pii,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out_pii.status, "updated");
    assert_eq!(out_pii.source.as_deref(), Some("mrlookup"));
    let meta_pii = get_document_metadata(&db, doc_pii).unwrap();
    assert_eq!(meta_pii.mr_number.as_deref(), Some("3881234"));
    assert_eq!(meta_pii.doi.as_deref(), Some("10.1016/j.jcp.2018.10.042"));
    assert_eq!(
        meta_pii.abstract_text.as_deref(),
        Some("Canonical abstract from Crossref.")
    );

    // Subtest B: Non-Crossref registration agency DOI (e.g. ETH / DataCite / mEDRA) returning 404 on Crossref
    // resolves via International DOI Foundation `doi.org` CSL-JSON content negotiation!
    let doc_csl = {
        let w = db.writer();
        let doc_id = create_heuristic_document(&w, "eth_thesis").unwrap();
        let file_id = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: doc_id,
                root_id: "r1",
                rel_path: "eth_paper.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "hash_csl_1",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        let p1 = "Adaptive Wavelet Methods for Boundary Integral Equations\n\
                  Christoph Schwab\n\
                  DOI: 10.3929/ethz-b-000123456\n\
                  Abstract. We study wavelet compression of boundary integral operators.";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 22, ?3, X'')",
            params![doc_id, file_id, p1],
        )
        .unwrap();
        doc_id
    };

    store_http_cache(&db, "crossref", "doi:10.3929/ethz-b-000123456", 404, "Not found").unwrap();
    let csl_json = r#"{
        "type": "report",
        "DOI": "10.3929/ethz-b-000123456",
        "title": "Adaptive Wavelet Methods for Boundary Integral Equations",
        "author": [{"family": "Schwab", "given": "Christoph"}],
        "publisher": "ETH Zurich",
        "issued": {"date-parts": [[2004]]}
    }"#;
    store_http_cache(&db, "doiorg", "doi:10.3929/ethz-b-000123456", 200, csl_json).unwrap();
    // MRLookup does not index this technical report -> bridge_hit promotes CSL-JSON record directly!
    let mr_empty_ck = format!(
        "q:ti={}:au=schwab:yr=0",
        normalize_math_text("Adaptive Wavelet Methods for Boundary Integral Equations")
    );
    store_http_cache(&db, "mrlookup", &mr_empty_ck, 200, "<html></html>").unwrap();

    let mut cfg_no_dc = cfg.clone();
    cfg_no_dc.datacite_enabled = false;
    let out_csl = resolve_document_metadata(
        &db,
        &clients,
        &cfg_no_dc,
        doc_csl,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out_csl.status, "updated");
    let meta_csl = get_document_metadata(&db, doc_csl).unwrap();
    assert_eq!(
        meta_csl.title,
        "Adaptive Wavelet Methods for Boundary Integral Equations"
    );
    assert_eq!(meta_csl.doi.as_deref(), Some("10.3929/ethz-b-000123456"));
    assert_eq!(meta_csl.year, Some(2004));
}

#[test]
fn verify_candidate_handles_multibyte_utf8_word_endings_without_panic() {
    let rec = BibliographicRecord {
        title:
            "Moduloλ cohomologyℓ spaces² дифференциальные уравнения 代数几何学研究 varietà Poincaré"
                .to_string(),
        authors: vec![BibliographicAuthor {
            family_name: "Колмогоров".to_string(),
            given_name: "А.".to_string(),
            role: "author".to_string(),
        }],
        ..Default::default()
    };
    let cand = CandidateMatch {
        source: "crossref".to_string(),
        score: 0.92,
        record: rec,
    };
    let ctx = GatheredDocContext {
        ids: ExtractedIdentifiers::default(),
        db_title: None,
        verify_text: Some(normalize_math_text(
            "unrelated mathematical paper on harmonic analysis and partial differential operators in bounded domains with smooth boundary",
        )),
        is_guided: false,
        locked_title: false,
        locked_authors: false,
        strict_author_filter: false,
        locked_year: false,
        locked_book: false,
        page_count: 0,
        isbn_from_filename: false,
    };

    assert!(!verify_candidate_against_context(&cand, &ctx));
    assert_eq!(word_stem_without_last_char("moduloλ"), Some("modulo"));
    assert_eq!(word_stem_without_last_char("代数几何"), None);
}

#[tokio::test]
async fn final_title_only_double_check_resolves_when_author_or_year_noise_broke_pass1_and_guards_collisions() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("title_double_check.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    let cfg = AppConfig {
        mrlookup_enabled_single: false,
        zbmath_enabled: false,
        crossref_enabled: false,
        dblp_enabled: true,
        openalex_enabled: false,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    // Case 1: PDF front matter has the true title & author (`Saddle Point Problems`), yet page-1 layout
    // yields a noisy heuristic author (`NoisyUniversityHeader`) so Pass 1 DBLP `"{title} {surname}"` fails.
    // The final title-only double-check must retry DBLP with ONLY the title, confirm the exact title match
    // (and verify `Brezzi` against PDF front matter), and update the metadata automatically!
    let (doc_noisy_author, doc_scanned_collision, doc_partial_title) = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "Lib".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();

        // Doc 1: page 1 has noisy first author line, author Brezzi in body, exact title in DB & header.
        let d1 = create_heuristic_document(&w, "Preprint").unwrap();
        let f1 = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d1,
                root_id: "r1",
                rel_path: "paper1.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "h1",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        let p1 = "On the Existence and Approximation of Saddle-Point Problems\n\
                  By Politecnico Milano\n\
                  Franco Brezzi\n\
                  Abstract. We establish inf-sup stability conditions for mixed finite elements.";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 22, ?3, X'')",
            params![d1, f1, p1],
        )
        .unwrap();
        w.execute(
            "UPDATE documents SET title = ?1, title_norm = ?2 WHERE id = ?3",
            params![
                "On the Existence and Approximation of Saddle-Point Problems",
                normalize_math_text("On the Existence and Approximation of Saddle-Point Problems"),
                d1
            ],
        )
        .unwrap();

        // Doc 2: scanned/textless doc where DB title collides across TWO distinct authors in DBLP -> must NOT auto-pick!
        let d2 = create_heuristic_document(&w, "On Harmonic Maps Between Riemannian Manifolds").unwrap();
        let f2 = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d2,
                root_id: "r1",
                rel_path: "scan2.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 2,
                blake3_hash: "h2",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 0, '', X'')",
            params![d2, f2],
        )
        .unwrap();

        // Doc 3: DB has Part I, DBLP returns only Part II -> NOT a total title match!
        let d3 = create_heuristic_document(&w, "Theory of Elliptic Operators Part I").unwrap();
        (d1, d2, d3)
    };

    // Pass 1 DBLP query with noisy extracted author returns empty hits, while title-only DBLP query succeeds!
    let noisy_ck = format!(
        "q:{}",
        normalize_math_text("On the Existence and Approximation of Saddle-Point Problems Politecnico")
    );
    let empty_dblp = r#"{"result":{"hits":{"hit":[]}}}"#;
    store_http_cache(&db, "dblp", &noisy_ck, 200, empty_dblp).unwrap();

    let clean_ck = format!(
        "q:{}",
        normalize_math_text("On the Existence and Approximation of Saddle-Point Problems")
    );
    let exact_dblp = r#"{
        "result": {
            "hits": {
                "hit": [{
                    "info": {
                        "title": "On the Existence and Approximation of Saddle-Point Problems.",
                        "authors": {"author": [{"text": "Franco Brezzi"}]},
                        "venue": "RAIRO Anal. Numer.",
                        "year": "1974",
                        "doi": "10.1051/m2an/197408R201291"
                    }
                }]
            }
        }
    }"#;
    store_http_cache(&db, "dblp", &clean_ck, 200, exact_dblp).unwrap();

    let out1 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_noisy_author,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out1.status, "updated");
    let meta1 = get_document_metadata(&db, doc_noisy_author).unwrap();
    assert_eq!(meta1.doi.as_deref(), Some("10.1051/m2an/197408r201291"));
    assert_eq!(meta1.year, Some(1974));
    assert_eq!(meta1.authors.len(), 1);
    assert_eq!(meta1.authors[0].family_name, "Brezzi");

    // Doc 2: exact title collision between two distinct authors on textless PDF -> must NOT auto-pick
    let coll_ck = format!(
        "q:{}",
        normalize_math_text("On Harmonic Maps Between Riemannian Manifolds")
    );
    let coll_dblp = r#"{
        "result": {
            "hits": {
                "hit": [
                    {
                        "info": {
                            "title": "On Harmonic Maps Between Riemannian Manifolds",
                            "authors": {"author": [{"text": "James Eells"}]},
                            "year": "1964",
                            "doi": "10.2307/2373037"
                        }
                    },
                    {
                        "info": {
                            "title": "On Harmonic Maps Between Riemannian Manifolds",
                            "authors": {"author": [{"text": "Another Mathematician"}]},
                            "year": "1992",
                            "doi": "10.1007/other-harmonic"
                        }
                    }
                ]
            }
        }
    }"#;
    store_http_cache(&db, "dblp", &coll_ck, 200, coll_dblp).unwrap();
    let out2 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_scanned_collision,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out2.status, "candidates_found");
    assert!(out2.candidates_count >= 2);
    let meta2 = get_document_metadata(&db, doc_scanned_collision).unwrap();
    assert_eq!(meta2.doi, None);

    // Doc 3: Part I vs Part II must be rejected by total-title verification
    let part_ck = format!(
        "q:{}",
        normalize_math_text("Theory of Elliptic Operators Part I")
    );
    let part_dblp = r#"{
        "result": {
            "hits": {
                "hit": [{
                    "info": {
                        "title": "Theory of Elliptic Operators Part II",
                        "authors": {"author": [{"text": "H. Evans"}]},
                        "year": "1998",
                        "doi": "10.1007/wrong-part-ii"
                    }
                }]
            }
        }
    }"#;
    store_http_cache(&db, "dblp", &part_ck, 200, part_dblp).unwrap();
    let out3 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_partial_title,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_ne!(out3.status, "updated");
    let meta3 = get_document_metadata(&db, doc_partial_title).unwrap();
    assert_eq!(meta3.doi, None);

    // Doc 4: documents.title already has the exact title while page-1 text had a noisy header/garbled layout
    let doc_db_title = {
        let w = db.writer();
        let d4 = create_heuristic_document(
            &w,
            "Regularity of Weak Solutions to Parabolic Systems",
        )
        .unwrap();
        let f4 = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d4,
                root_id: "r1",
                rel_path: "scan_noisy_p1.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 4,
                blake3_hash: "h4",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        let noisy_p1 = "PROCEEDINGS OF THE MATHEMATICAL SOCIETY VOL 12\n\
                        M. Giaquinta and E. Giusti\n\
                        Abstract. We study partial regularity of weak solutions of nonlinear parabolic systems.";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 20, ?3, X'')",
            params![d4, f4, noisy_p1],
        )
        .unwrap();
        d4
    };
    let noisy_p1_ck = format!(
        "q:{}",
        normalize_math_text(
            "Abstract. We study partial regularity of weak solutions of nonlinear parabolic systems. Giaquinta"
        )
    );
    store_http_cache(&db, "dblp", &noisy_p1_ck, 200, empty_dblp).unwrap();
    let db_title_ck = format!(
        "q:{}",
        normalize_math_text("Regularity of Weak Solutions to Parabolic Systems")
    );
    let db_title_dblp = r#"{
        "result": {
            "hits": {
                "hit": [{
                    "info": {
                        "title": "Regularity of Weak Solutions to Parabolic Systems",
                        "authors": {"author": [{"text": "Mariano Giaquinta"}, {"text": "Enrico Giusti"}]},
                        "year": "1983",
                        "doi": "10.1007/parabolic-regularity"
                    }
                }]
            }
        }
    }"#;
    store_http_cache(&db, "dblp", &db_title_ck, 200, db_title_dblp).unwrap();
    let out4 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_db_title,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out4.status, "updated");
    let meta4 = get_document_metadata(&db, doc_db_title).unwrap();
    assert_eq!(meta4.doi.as_deref(), Some("10.1007/parabolic-regularity"));
    assert_eq!(meta4.year, Some(1983));
}

#[tokio::test]
async fn journal_abbreviation_is_resolved_during_fetch_merge_and_zbmath_serial_lookup() {
    use crate::metadata::limiter::store_http_cache;
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("journal_abbrev.db"), 2).unwrap();
    let cfg = AppConfig {
        metadata_source_priority: vec!["dblp".into()],
        mrlookup_enabled_single: false,
        zbmath_enabled: false,
        crossref_enabled: false,
        dblp_enabled: true,
        openalex_enabled: false,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    let title = "Harmonic Analysis on Symplectic Manifolds";
    let doc_id = {
        let w = db.writer();
        create_heuristic_document(&w, title).unwrap()
    };
    let ck = format!("q:{}", normalize_math_text(title));
    let dblp_json = r#"{
        "result": {
            "hits": {
                "hit": [{
                    "info": {
                        "title": "Harmonic Analysis on Symplectic Manifolds",
                        "authors": {"author": [{"text": "Elena Conti"}]},
                        "venue": "Inventiones Mathematicae",
                        "type": "Journal Articles",
                        "year": "2020",
                        "doi": "10.1007/s00222-020-00001-0"
                    }
                }]
            }
        }
    }"#;
    store_http_cache(&db, "dblp", &ck, 200, dblp_json).unwrap();

    let outcome = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_id,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(outcome.status, "updated");

    let meta = get_document_metadata(&db, doc_id).unwrap();
    assert_eq!(meta.journal_full.as_deref(), Some("Inventiones Mathematicae"));
    assert_eq!(meta.journal_abbrev.as_deref(), Some("Invent. Math."));

    // Verify same-work enrichment transfers genuine abbreviations and preserves full titles.
    let mut target = BibliographicRecord {
        work_type: WorkType::Article,
        title: title.into(),
        journal_abbrev: Some("Inventiones Mathematicae".into()),
        journal_full: None,
        ..Default::default()
    };
    let donor = BibliographicRecord {
        work_type: WorkType::Article,
        title: title.into(),
        journal_abbrev: Some("Invent. Math.".into()),
        journal_full: Some("Inventiones Mathematicae".into()),
        issn: Some("0020-9910".into()),
        ..Default::default()
    };
    enrich_record_from_same_work(&mut target, &donor);
    assert_eq!(target.journal_full.as_deref(), Some("Inventiones Mathematicae"));
    assert_eq!(target.journal_abbrev.as_deref(), Some("Invent. Math."));
    assert_eq!(target.issn.as_deref(), Some("0020-9910"));

    // Verify resolve_record_journal_fields queries cached zbMATH serials before ISO-4 fallback.
    let mut zbm_cfg = cfg.clone();
    zbm_cfg.zbmath_enabled = true;
    let zbm_clients = WaterfallClients::from_config(&zbm_cfg).unwrap();
    let serial_ck = format!("ti:{}", normalize_math_text("Carpathian Journal of Weird Analysis"));
    store_http_cache(
        &db,
        "zbmath_serial",
        &serial_ck,
        200,
        r#"{"result":[{"id":777,"title":"Carpathian Journal of Weird Analysis","short_title":"Carpathian J. Weird Anal.","issn":[]}]}"#,
    )
    .unwrap();

    let mut custom_rec = BibliographicRecord {
        work_type: WorkType::Article,
        title: "Weird Analysis".into(),
        journal_abbrev: Some("Carpathian Journal of Weird Analysis".into()),
        journal_full: None,
        ..Default::default()
    };
    resolve_record_journal_fields(&db, &zbm_clients, &zbm_cfg, &mut custom_rec, false).await;
    assert_eq!(
        custom_rec.journal_full.as_deref(),
        Some("Carpathian Journal of Weird Analysis")
    );
    assert_eq!(
        custom_rec.journal_abbrev.as_deref(),
        Some("Carpathian J. Weird Anal.")
    );
}

#[test]
fn manual_metadata_edit_derives_and_normalizes_journal_abbrev_respecting_locks() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("manual_journal.db"), 2).unwrap();

    let doc_id = {
        let w = db.writer();
        create_heuristic_document(&w, "Manual Journal Doc").unwrap()
    };

    // 1. User enters full journal name without abbreviation -> abbreviation is auto-filled.
    let after_full = apply_manual_metadata_edit(
        &db,
        &ManualMetadataEdit {
            document_id: doc_id,
            work_type: "article".into(),
            title: "Manual Journal Doc".into(),
            authors: vec![],
            journal_abbrev: None,
            journal_full: Some("Advances in Mathematics".into()),
            booktitle: None,
            series: None,
            volume: None,
            issue_number: None,
            year: None,
            pages: None,
            edition: None,
            publisher: None,
            address: None,
            isbn: None,
            issn: None,
            doi: None,
            arxiv_id: None,
            mr_number: None,
            mr_reviewer: None,
            zbl_number: None,
            url: None,
            msc_primary: None,
            msc_secondary: vec![],
            abstract_text: None,
            citation_key_override: None,
            exclude_from_cloud_llm: false,
            tags: vec![],
            edited_fields: vec!["journal_full".into()],
        },
    )
    .unwrap();
    assert_eq!(after_full.journal_full.as_deref(), Some("Advances in Mathematics"));
    assert_eq!(after_full.journal_abbrev.as_deref(), Some("Adv. Math."));
    assert!(
        !after_full
            .manual_locked_fields
            .iter()
            .any(|f| f == "journal_abbrev"),
        "derived journal_abbrev must remain unlocked unless user edits it"
    );

    // 2. User clears journal_abbrev explicitly -> clear is respected and field locks.
    let after_clear = apply_manual_metadata_edit(
        &db,
        &ManualMetadataEdit {
            document_id: doc_id,
            work_type: "article".into(),
            title: "Manual Journal Doc".into(),
            authors: vec![],
            journal_abbrev: None,
            journal_full: Some("Advances in Mathematics".into()),
            booktitle: None,
            series: None,
            volume: None,
            issue_number: None,
            year: None,
            pages: None,
            edition: None,
            publisher: None,
            address: None,
            isbn: None,
            issn: None,
            doi: None,
            arxiv_id: None,
            mr_number: None,
            mr_reviewer: None,
            zbl_number: None,
            url: None,
            msc_primary: None,
            msc_secondary: vec![],
            abstract_text: None,
            citation_key_override: None,
            exclude_from_cloud_llm: false,
            tags: vec![],
            edited_fields: vec!["journal_abbrev".into()],
        },
    )
    .unwrap();
    assert_eq!(after_clear.journal_abbrev, None);
    assert!(after_clear
        .manual_locked_fields
        .iter()
        .any(|f| f == "journal_abbrev"));

    // 3. User pastes an unabbreviated journal title directly into `journal_abbrev` on a fresh doc.
    let doc2 = {
        let w = db.writer();
        create_heuristic_document(&w, "Manual Journal Doc 2").unwrap()
    };
    let after_pasted = apply_manual_metadata_edit(
        &db,
        &ManualMetadataEdit {
            document_id: doc2,
            work_type: "article".into(),
            title: "Manual Journal Doc 2".into(),
            authors: vec![],
            journal_abbrev: Some("Communications in Mathematical Physics".into()),
            journal_full: None,
            booktitle: None,
            series: None,
            volume: None,
            issue_number: None,
            year: None,
            pages: None,
            edition: None,
            publisher: None,
            address: None,
            isbn: None,
            issn: None,
            doi: None,
            arxiv_id: None,
            mr_number: None,
            mr_reviewer: None,
            zbl_number: None,
            url: None,
            msc_primary: None,
            msc_secondary: vec![],
            abstract_text: None,
            citation_key_override: None,
            exclude_from_cloud_llm: false,
            tags: vec![],
            edited_fields: vec!["journal_abbrev".into()],
        },
    )
    .unwrap();
    assert_eq!(
        after_pasted.journal_full.as_deref(),
        Some("Communications in Mathematical Physics")
    );
    assert_eq!(
        after_pasted.journal_abbrev.as_deref(),
        Some("Comm. Math. Phys.")
    );
}

#[tokio::test]
async fn title_only_ieee_conference_proceedings_resolution_and_candidate_ranking() {
    use crate::metadata::limiter::store_http_cache;

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("ieee_proceedings.db"), 2).unwrap();
    let root_path = dir.path().join("docs");
    std::fs::create_dir_all(&root_path).unwrap();

    let cfg = AppConfig {
        metadata_source_priority: vec!["crossref".into(), "openalex".into()],
        mrlookup_enabled_single: false,
        zbmath_enabled: false,
        crossref_enabled: true,
        dblp_enabled: false,
        openalex_enabled: true,
        datacite_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..Default::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    let (doc_title_only, doc_text_without_authors, doc_qt_fallback) = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r1".into(),
                label: "IEEE".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();

        // 1. Numeric IEEE Xplore filename (`04587670.pdf`), textless, only DB title populated.
        let d1 = create_heuristic_document(&w, "Large-Scale Manifold Learning").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d1,
                root_id: "r1",
                rel_path: "04587670.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 1,
                blake3_hash: "ieee1",
                index_state: "bm25_done",
            },
        )
        .unwrap();

        // 2. PDF with page-1 text >= 12 words containing only the title & IEEE venue boilerplate,
        // without parseable author names on page 1.
        let d2 = create_heuristic_document(&w, "04587670").unwrap();
        let f2 = insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d2,
                root_id: "r1",
                rel_path: "cvpr08.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 2,
                blake3_hash: "ieee2",
                index_state: "bm25_done",
            },
        )
        .unwrap();
        let p1_text = "Large-Scale Manifold Learning\n\
                       2008 IEEE Conference on Computer Vision and Pattern Recognition\n\
                       Authorized licensed use limited to IEEE Xplore library download";
        w.execute(
            "INSERT INTO passages (document_id, file_id, page_ord, chunk_index, token_count, text_content, bboxes_blob)
             VALUES (?1, ?2, 1, 0, 20, ?3, X'')",
            params![d2, f2, p1_text],
        )
        .unwrap();

        // 3. Unique IEEE proceeding where bibliographic search misses strong match and `query.title` hits.
        let d3 = create_heuristic_document(&w, "Deep Residual Learning for Image Recognition").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d3,
                root_id: "r1",
                rel_path: "07780459.pdf",
                format: "pdf",
                size_bytes: 100,
                mtime_ns: 3,
                blake3_hash: "ieee3",
                index_state: "bm25_done",
            },
        )
        .unwrap();

        (d1, d2, d3)
    };

    let cr_lsml = r#"{
        "status": "ok",
        "message": {
            "items": [
                {
                    "DOI": "10.1201/b11431-12",
                    "type": "book-chapter",
                    "title": ["Large-Scale Manifold Learning"],
                    "container-title": ["Manifold Learning Theory and Applications"],
                    "page": "145-168",
                    "published-print": {"date-parts": [[2011, 12, 20]]}
                },
                {
                    "DOI": "10.1109/cvpr.2008.4587670",
                    "type": "proceedings-article",
                    "title": ["Large-scale manifold learning"],
                    "container-title": ["2008 IEEE Conference on Computer Vision and Pattern Recognition"],
                    "author": [
                        {"family": "Talwalkar", "given": "Ameet"},
                        {"family": "Kumar", "given": "Sanjiv"},
                        {"family": "Rowley", "given": "Henry"}
                    ],
                    "page": "1-8",
                    "published-print": {"date-parts": [[2008, 6]]}
                }
            ]
        }
    }"#;
    let oa_lsml = r#"{
        "results": [
            {
                "title": "Large-scale manifold learning",
                "type": "conference-paper",
                "publication_year": 2008,
                "doi": "https://doi.org/10.1109/cvpr.2008.4587670",
                "primary_location": {
                    "source": {"display_name": "2008 IEEE Conference on Computer Vision and Pattern Recognition"}
                },
                "authorships": [
                    {"author": {"display_name": "Ameet Talwalkar"}},
                    {"author": {"display_name": "Sanjiv Kumar"}},
                    {"author": {"display_name": "Henry Rowley"}}
                ]
            }
        ]
    }"#;
    let lsml_norm = normalize_math_text("Large-Scale Manifold Learning");
    store_http_cache(&db, "crossref", &format!("q:{lsml_norm}"), 200, cr_lsml).unwrap();
    store_http_cache(&db, "openalex", &format!("q:{lsml_norm}"), 200, oa_lsml).unwrap();
    store_http_cache(&db, "openalex", &format!("ts:{lsml_norm}"), 200, oa_lsml).unwrap();

    // Case 1: book-chapter (0 authors) must NOT collapse with or override IEEE CVPR 2008;
    // both remain distinct, deduplicated across Crossref & OpenAlex, with IEEE CVPR 2008 ranked #1.
    let out1 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_title_only,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out1.status, "candidates_found");
    let m1 = get_document_metadata(&db, doc_title_only).unwrap();
    assert_eq!(m1.pending_candidates.len(), 2);
    assert_eq!(
        m1.pending_candidates[0].record.doi.as_deref(),
        Some("10.1109/cvpr.2008.4587670")
    );
    assert_eq!(
        m1.pending_candidates[0].record.booktitle.as_deref(),
        Some("2008 IEEE Conference on Computer Vision and Pattern Recognition")
    );
    assert_eq!(
        m1.pending_candidates[1].record.doi.as_deref(),
        Some("10.1201/b11431-12")
    );

    // Case 2: PDF page 1 has text >= 12 words without readable authors; IEEE CVPR 2008
    // is retained in pending candidates instead of being dropped below 0.45.
    let out2 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_text_without_authors,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    let m2 = get_document_metadata(&db, doc_text_without_authors).unwrap();
    assert_eq!(out2.status, "candidates_found", "out2={out2:?} m2={m2:?}");
    assert!(m2
        .pending_candidates
        .iter()
        .any(|c| c.record.doi.as_deref() == Some("10.1109/cvpr.2008.4587670")));

    // Case 3: `query.bibliographic` returns an unrelated low-scoring hit, so `query.title`
    // fallback runs and resolves the IEEE CVPR proceeding automatically.
    let resnet_norm = normalize_math_text("Deep Residual Learning for Image Recognition");
    let cr_bib_miss = r#"{
        "status": "ok",
        "message": {
            "items": [{
                "DOI": "10.9999/butterflies",
                "type": "posted-content",
                "title": ["Multiple butterflies recognition using deep learning survey"],
                "author": [{"family": "Smith", "given": "J."}],
                "published-print": {"date-parts": [[2023]]}
            }]
        }
    }"#;
    let cr_title_hit = r#"{
        "status": "ok",
        "message": {
            "items": [{
                "DOI": "10.1109/cvpr.2016.90",
                "type": "proceedings-article",
                "title": ["Deep Residual Learning for Image Recognition"],
                "container-title": ["2016 IEEE Conference on Computer Vision and Pattern Recognition"],
                "author": [
                    {"family": "He", "given": "Kaiming"},
                    {"family": "Zhang", "given": "Xiangyu"},
                    {"family": "Ren", "given": "Shaoqing"},
                    {"family": "Sun", "given": "Jian"}
                ],
                "page": "770-778",
                "published-print": {"date-parts": [[2016, 6]]}
            }]
        }
    }"#;
    store_http_cache(&db, "crossref", &format!("q:{resnet_norm}"), 200, cr_bib_miss).unwrap();
    store_http_cache(&db, "crossref", &format!("qt:{resnet_norm}"), 200, cr_title_hit).unwrap();
    store_http_cache(&db, "openalex", &format!("q:{resnet_norm}"), 200, r#"{"results":[]}"#).unwrap();
    store_http_cache(&db, "openalex", &format!("ts:{resnet_norm}"), 200, r#"{"results":[]}"#).unwrap();

    let out3 = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_qt_fallback,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_eq!(out3.status, "updated");
    let m3 = get_document_metadata(&db, doc_qt_fallback).unwrap();
    assert_eq!(m3.doi.as_deref(), Some("10.1109/cvpr.2016.90"));
    assert_eq!(m3.work_type, "inproceedings");
    assert_eq!(
        m3.booktitle.as_deref(),
        Some("2016 IEEE Conference on Computer Vision and Pattern Recognition")
    );
}

#[tokio::test]
async fn candidate_sort_is_strictly_transitive_and_isbn_bridge_resolves_books() {
    // 1. Adversarial 20-element score ladder spaced by 0.009 with inverted completeness scores
    //    (previously triggered a non-transitive cycle in Rust's `driftsort` `slice::sort_by`).
    let ctx = GatheredDocContext {
        ids: ExtractedIdentifiers::default(),
        db_title: None,
        verify_text: None,
        is_guided: false,
        locked_title: false,
        locked_authors: false,
        strict_author_filter: false,
        locked_year: false,
        locked_book: false,
        page_count: 0,
        isbn_from_filename: false,
    };
    let mut hits = Vec::new();
    for i in 0..20usize {
        let mut rec = BibliographicRecord {
            work_type: if i % 2 == 0 { WorkType::Book } else { WorkType::Misc },
            title: format!("Distinct Mathematical Monograph Number {i}"),
            year: Some(1990 + (i as i64)),
            source: "crossref".to_string(),
            ..Default::default()
        };
        if i >= 5 {
            rec.authors.push(BibliographicAuthor {
                family_name: format!("Author{i}"),
                given_name: "A.".to_string(),
                role: "author".to_string(),
            });
        }
        if i >= 10 {
            rec.doi = Some(format!("10.1007/978-0-387-000{i:02}-0"));
            rec.volume = Some(format!("{i}"));
        }
        if i >= 15 {
            rec.mr_number = Some(format!("12345{i:02}"));
            rec.zbl_number = Some(format!("0999.{i:05}"));
        }
        hits.push(CandidateMatch {
            score: 0.78 - (i as f32) * 0.009,
            source: "crossref".to_string(),
            record: rec,
        });
    }
    let mut best_certain = None;
    let mut all_candidates = Vec::new();
    absorb_hits(hits, &ctx, &mut best_certain, &mut all_candidates);
    assert_eq!(all_candidates.len(), 20);

    // 2. ISBN Bridge resolves a book whose front page had a noisy series title
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("isbn_bridge.db"), 2).unwrap();
    let root_path = dir.path().join("books");
    std::fs::create_dir_all(&root_path).unwrap();
    let doc_id = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r_books".into(),
                label: "Books".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let d = create_heuristic_document(&w, "Graduate Texts in Mathematics 142").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d,
                root_id: "r_books",
                rel_path: "Halmos - Measure theory.pdf",
                format: "pdf",
                size_bytes: 10_000,
                mtime_ns: 1,
                blake3_hash: "h_isbn_book",
                index_state: "ready",
            },
        )
        .unwrap();
        w.execute(
            "UPDATE documents SET work_type = 'book', year = 1974, isbn = '9781468494426' WHERE id = ?1",
            params![d],
        )
        .unwrap();
        d
    };

    let cr_isbn_json = r#"{
        "message": {
            "items": [{
                "type": "book",
                "title": ["Measure Theory"],
                "author": [{"given": "Paul R.", "family": "Halmos"}],
                "publisher": "Springer New York",
                "DOI": "10.1007/978-1-4684-9440-2",
                "ISBN": ["9781468494426"],
                "published-print": {"date-parts": [[1974]]}
            }]
        }
    }"#;
    crate::metadata::limiter::store_http_cache(
        &db,
        "crossref",
        "isbn:9781468494426",
        200,
        cr_isbn_json,
    )
    .unwrap();
    crate::metadata::limiter::store_http_cache(
        &db,
        "crossref",
        "doi:10.1007/978-1-4684-9440-2",
        200,
        r#"{"message":{"type":"book","title":["Measure Theory"],"author":[{"given":"Paul R.","family":"Halmos"}],"publisher":"Springer New York","DOI":"10.1007/978-1-4684-9440-2","ISBN":["9781468494426"],"published-print":{"date-parts":[[1974]]}}}"#,
    )
    .unwrap();

    let cfg = AppConfig {
        zbmath_enabled: false,
        mrlookup_enabled_bulk: false,
        openalex_enabled: false,
        datacite_enabled: false,
        semanticscholar_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..AppConfig::default()
    };
    let clients = WaterfallClients::from_config(&cfg).unwrap();

    let out = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_id,
        MetadataLookupScope::BulkBackgroundScan,
    )
    .await
    .unwrap();
    assert_eq!(out.status, "updated");
    let meta = get_document_metadata(&db, doc_id).unwrap();
    assert_eq!(meta.title, "Measure Theory");
    assert_eq!(meta.authors[0].family_name, "Halmos");
    assert_eq!(meta.doi.as_deref(), Some("10.1007/978-1-4684-9440-2"));
}

#[tokio::test]
async fn guided_partial_title_and_subtitle_variants_overwrite_official_title_authors_and_bibtex()
{
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("guided_partial.db"), 2).unwrap();
    let root_path = dir.path().join("lib");
    std::fs::create_dir_all(&root_path).unwrap();
    let (doc_brezzi, doc_book, doc_author_only) = {
        let w = db.writer();
        insert_source_root(
            &w,
            &NewSourceRoot {
                id: "r_guided_partial".into(),
                label: "Library".into(),
                root_path: root_path.to_string_lossy().into_owned(),
                is_network_or_cloud: false,
            },
        )
        .unwrap();
        let d1 = create_heuristic_document(&w, "scan_brezzi_74").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d1,
                root_id: "r_guided_partial",
                rel_path: "scan_brezzi_74.pdf",
                format: "pdf",
                size_bytes: 5_000,
                mtime_ns: 1,
                blake3_hash: "h_partial_1",
                index_state: "ready",
            },
        )
        .unwrap();
        w.execute(
            "UPDATE documents SET doi = '10.1000/stale_wrong_doi' WHERE id = ?1",
            params![d1],
        )
        .unwrap();

        let d2 = create_heuristic_document(&w, "Collana Mondo Matematico").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d2,
                root_id: "r_guided_partial",
                rel_path: "numeri_primi.pdf",
                format: "pdf",
                size_bytes: 12_000,
                mtime_ns: 2,
                blake3_hash: "h_partial_2",
                index_state: "ready",
            },
        )
        .unwrap();

        let d3 = create_heuristic_document(&w, "Titolo parziale bloccato").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d3,
                root_id: "r_guided_partial",
                rel_path: "brezzi_other.pdf",
                format: "pdf",
                size_bytes: 8_000,
                mtime_ns: 3,
                blake3_hash: "h_partial_3",
                index_state: "ready",
            },
        )
        .unwrap();
        (d1, d2, d3)
    };

    let cfg = AppConfig {
        mrlookup_enabled_single: true,
        zbmath_enabled: false,
        crossref_enabled: false,
        dblp_enabled: false,
        openalex_enabled: false,
        inspirehep_enabled: false,
        arxiv_enabled: false,
        datacite_enabled: false,
        semanticscholar_enabled: false,
        europepmc_enabled: false,
        harvard_enabled: false,
        loc_enabled: false,
        googlebooks_enabled: false,
        openlibrary_enabled: false,
        ..AppConfig::default()
    };
    let mut clients = WaterfallClients::from_config(&cfg).unwrap();
    clients.mrlookup = clients
        .mrlookup
        .with_endpoint("http://127.0.0.1:9/offline", std::time::Duration::from_millis(1));
    let mrlookup_brezzi_html = r#"<html><body><pre>
@article {MR0365287,
AUTHOR = {Brezzi, Franco},
 TITLE = {On the existence, uniqueness and approximation of saddle-point problems arising from {L}agrangian multipliers},
   JOURNAL = {Rev. Fran\c{c}aise Automat. Informat. Recherche Op\'erationnelle S\'er. Rouge},
  YEAR = {1974},
VOLUME = {8},
NUMBER = {R-2},
 PAGES = {129--151},
   MRCLASS = {65N30},
  MRNUMBER = {0365287},
}
</pre></body></html>"#;
    crate::metadata::limiter::store_http_cache(
        &db,
        "mrlookup",
        "q:ti=existence saddle lagrangian:au=brezzi:yr=0",
        200,
        mrlookup_brezzi_html,
    )
    .unwrap();

    let mut edit1 = ManualMetadataEdit {
        document_id: doc_brezzi,
        work_type: "article".to_string(),
        title: "existence saddle lagrangian".to_string(),
        authors: vec![BibliographicAuthor {
            family_name: "Brezzi".to_string(),
            given_name: String::new(),
            role: "author".to_string(),
        }],
        doi: Some("10.1000/stale_wrong_doi".to_string()),
        edited_fields: vec!["title".to_string(), "authors".to_string()],
        ..Default::default()
    };
    let hints1 = prepare_guided_search_edit(&db, &edit1, &[]).unwrap();
    assert!(hints1.doi.is_none(), "stale unedited DOI must not pollute guided query");
    let out1 = resolve_document_metadata_with_hints(
        &db,
        &clients,
        &cfg,
        doc_brezzi,
        MetadataLookupScope::SingleRecordUserAction,
        Some(hints1),
    )
    .await
    .unwrap();
    assert_eq!(out1.status, "updated");
    let meta1 = get_document_metadata(&db, doc_brezzi).unwrap();
    assert_eq!(
        meta1.title,
        "On the existence, uniqueness and approximation of saddle-point problems arising from Lagrangian multipliers"
    );
    assert_eq!(meta1.authors.len(), 1);
    assert_eq!(meta1.authors[0].family_name, "Brezzi");
    assert_eq!(meta1.authors[0].given_name, "Franco");
    assert_eq!(meta1.mr_number.as_deref(), Some("0365287"));
    assert!(meta1.doi.is_none());
    assert!(
        meta1
            .raw_mrlookup_bibtex
            .as_deref()
            .is_some_and(|b| b.contains("@article {MR0365287")),
        "unlocked overwriteable guided search must preserve verbatim MRLookup BibTeX"
    );

    // 2. Subtitle separator mismatch ('-' vs ':') + omitted subtitle tail -> overwrites with full official title
    let mrlookup_book_html = r#"<html><body><pre>
@book {MR2000001,
AUTHOR = {du Sautoy, Marcus},
 TITLE = {I numeri primi: Un lungo cammino verso l'infinito},
 PUBLISHER = {BUR Rizzoli},
  YEAR = {2005},
  ISBN = {9788817004626},
  MRNUMBER = {2000001},
}
</pre></body></html>"#;
    crate::metadata::limiter::store_http_cache(
        &db,
        "mrlookup",
        "q:ti=i numeri primi - un lungo cammino:au=du sautoy:yr=0",
        200,
        mrlookup_book_html,
    )
    .unwrap();

    edit1.document_id = doc_book;
    edit1.work_type = "book".to_string();
    edit1.title = "I numeri primi - Un lungo cammino".to_string();
    edit1.authors = vec![BibliographicAuthor {
        family_name: "du Sautoy".to_string(),
        given_name: String::new(),
        role: "author".to_string(),
    }];
    edit1.doi = None;
    let hints2 = prepare_guided_search_edit(&db, &edit1, &[]).unwrap();
    let out2 = resolve_document_metadata_with_hints(
        &db,
        &clients,
        &cfg,
        doc_book,
        MetadataLookupScope::SingleRecordUserAction,
        Some(hints2),
    )
    .await
    .unwrap();
    assert_eq!(out2.status, "updated");
    let meta2 = get_document_metadata(&db, doc_book).unwrap();
    assert_eq!(
        meta2.title,
        "I numeri primi: Un lungo cammino verso l'infinito"
    );
    assert_eq!(meta2.authors[0].given_name, "Marcus");

    // 3. Author-only guided search surfaces candidates >= 0.45, and confirming with overwrite_query_fields=true
    //    overwrites even a previously locked title/author!
    let mrlookup_au_only_html = r#"<html><body><pre>
@article {MR0365287,
AUTHOR = {Brezzi, Franco},
 TITLE = {On the existence, uniqueness and approximation of saddle-point problems arising from {L}agrangian multipliers},
   JOURNAL = {RAIRO},
  YEAR = {1974},
  MRNUMBER = {0365287},
}
</pre><pre>
@book {MR1116295,
AUTHOR = {Brezzi, Franco and Fortin, Michel},
 TITLE = {Mixed and hybrid finite element methods},
 PUBLISHER = {Springer-Verlag, New York},
  YEAR = {1991},
  MRNUMBER = {1116295},
}
</pre></body></html>"#;
    crate::metadata::limiter::store_http_cache(
        &db,
        "mrlookup",
        "q:ti=:au=brezzi:yr=0",
        200,
        mrlookup_au_only_html,
    )
    .unwrap();

    let edit3 = ManualMetadataEdit {
        document_id: doc_author_only,
        work_type: "book".to_string(),
        title: String::new(),
        authors: vec![BibliographicAuthor {
            family_name: "Brezzi".to_string(),
            given_name: String::new(),
            role: "author".to_string(),
        }],
        edited_fields: vec!["authors".to_string()],
        ..Default::default()
    };
    let hints3 = prepare_guided_search_edit(&db, &edit3, &[]).unwrap();
    let out3 = resolve_document_metadata_with_hints(
        &db,
        &clients,
        &cfg,
        doc_author_only,
        MetadataLookupScope::SingleRecordUserAction,
        Some(hints3),
    )
    .await
    .unwrap();
    assert_eq!(out3.status, "candidates_found");
    assert_eq!(out3.candidates_count, 2);

    // Simulate a stale lock on "title" and verify confirm_metadata_candidate_with_options(..., true) overwrites it
    {
        let w = db.writer();
        w.execute(
            "UPDATE documents SET title = 'Titolo vecchio errato', manual_locked_fields = '[\"title\"]' WHERE id = ?1",
            params![doc_author_only],
        )
        .unwrap();
    }
    let pre_confirm = get_document_metadata(&db, doc_author_only).unwrap();
    let mixed_cand = pre_confirm
        .pending_candidates
        .iter()
        .find(|c| c.record.mr_number.as_deref() == Some("1116295"))
        .expect("Mixed finite element book candidate present");
    let confirmed =
        confirm_metadata_candidate_with_options(&db, doc_author_only, mixed_cand.id, true)
            .unwrap();
    assert_eq!(confirmed.title, "Mixed and hybrid finite element methods");
    assert_eq!(confirmed.authors.len(), 2);
    assert_eq!(confirmed.authors[1].family_name, "Fortin");
    assert!(!confirmed.manual_locked_fields.contains(&"title".to_string()));
    assert!(confirmed.raw_mrlookup_bibtex.is_some());

    // 4. Local catalog search matches non-adjacent partial title words, ':' vs '-' subtitles, and combined author+title
    {
        let r_conn = db.reader();
        let hits_non_adj = search_documents_metadata(
            &r_conn,
            &MetadataSearchFilter {
                title: Some("existence saddle lagrangian".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits_non_adj.len(), 1);
        assert_eq!(hits_non_adj[0].document_id, doc_brezzi);

        let hits_sub = search_documents_metadata(
            &r_conn,
            &MetadataSearchFilter {
                title: Some("numeri primi - lungo cammino".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits_sub.len(), 1);
        assert_eq!(hits_sub[0].document_id, doc_book);

        let hits_combined = search_documents_metadata(
            &r_conn,
            &MetadataSearchFilter {
                text: Some("fortin mixed finite".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits_combined.len(), 1);
        assert_eq!(hits_combined[0].document_id, doc_author_only);
    }

    // 5. Locked title + author when work is NOT in database (only a wrong work by same author shares words):
    //    must NOT auto-accept wrong metadata, must preserve imposed title/author, and marking verified clears candidates!
    let doc_locked_missing = {
        let w = db.writer();
        let d = create_heuristic_document(&w, "Titolo errato trovato prima").unwrap();
        insert_file_record(
            &w,
            &NewFileRecord {
                document_id: d,
                root_id: "r_guided_partial",
                rel_path: "dispense_brezzi.pdf",
                format: "pdf",
                size_bytes: 9_000,
                mtime_ns: 4,
                blake3_hash: "h_partial_4",
                index_state: "ready",
            },
        )
        .unwrap();
        w.execute(
            "UPDATE documents SET journal_abbrev = 'Wrong J.', doi = '10.9999/wrong', metadata_source = 'mrlookup' WHERE id = ?1",
            params![d],
        )
        .unwrap();
        d
    };

    let locked_missing_title = "Appunti su saddle point problems";
    crate::metadata::limiter::store_http_cache(
        &db,
        "mrlookup",
        &format!("q:ti={}:au=brezzi:yr=0", normalize_math_text(locked_missing_title)),
        200,
        mrlookup_brezzi_html,
    )
    .unwrap();

    apply_manual_metadata_edit_with_locks(
        &db,
        &ManualMetadataEdit {
            document_id: doc_locked_missing,
            work_type: "book".to_string(),
            title: locked_missing_title.to_string(),
            authors: vec![BibliographicAuthor {
                family_name: "Brezzi".to_string(),
                given_name: "Franco".to_string(),
                role: "author".to_string(),
            }],
            edited_fields: vec!["title".to_string(), "authors".to_string()],
            ..Default::default()
        },
        Some(&["title".to_string(), "authors".to_string()]),
        true,
    )
    .unwrap();

    let out_locked = resolve_document_metadata(
        &db,
        &clients,
        &cfg,
        doc_locked_missing,
        MetadataLookupScope::SingleRecordUserAction,
    )
    .await
    .unwrap();
    assert_ne!(
        out_locked.status, "updated",
        "must never auto-apply wrong paper when locked title is absent from DB"
    );
    let verified_meta = set_document_metadata_verified(&db, doc_locked_missing, true).unwrap();
    assert!(verified_meta.metadata_verified);
    assert_eq!(verified_meta.title, locked_missing_title);
    assert_eq!(verified_meta.authors[0].family_name, "Brezzi");
    assert!(verified_meta.doi.is_none());
    assert!(verified_meta.pending_candidates.is_empty());
}

#[test]
fn manual_metadata_edit_clears_wrong_fetched_fields_including_year_and_mr_display() {
    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("clear_wrong_fields.db"), 2).unwrap();

    let doc_id = {
        let w = db.writer();
        let id = create_heuristic_document(&w, "Principal Component Analysis").unwrap();
        let wrong_article = BibliographicRecord {
            work_type: WorkType::Article,
            title: "Principal Component Analysis".into(),
            authors: vec![BibliographicAuthor {
                family_name: "Jolliffe".into(),
                given_name: "I. T.".into(),
                role: "author".into(),
            }],
            journal_abbrev: Some("Philos. Trans. Roy. Soc. A".into()),
            journal_full: Some("Philosophical Transactions of the Royal Society A".into()),
            volume: Some("374".into()),
            issue_number: Some("2065".into()),
            year: Some(2016),
            pages: Some("20150202, 16".into()),
            issn: Some("1364-503X,1471-2962".into()),
            doi: Some("10.1098/rsta.2015.0202".into()),
            arxiv_id: Some("1601.00001".into()),
            arxiv_version: Some("v2".into()),
            mr_number: Some("3479904".into()),
            mr_number_display: Some("3479904 (2016m:62001)".into()),
            url: Some("https://doi.org/10.1098/rsta.2015.0202".into()),
            msc_primary: Some("62H25".into()),
            msc_secondary: vec!["62-02".into()],
            source: "mrlookup".into(),
            ..Default::default()
        };
        apply_record_respecting_locks(&w, id, &wrong_article, false).unwrap();
        id
    };

    // User clears all wrong fetched fields (leaving them empty) and keeps book + title + author
    let cleared = apply_manual_metadata_edit_with_locks(
        &db,
        &ManualMetadataEdit {
            document_id: doc_id,
            work_type: "book".into(),
            title: "Principal Component Analysis".into(),
            authors: vec![BibliographicAuthor {
                family_name: "Jolliffe".into(),
                given_name: "I. T.".into(),
                role: "author".into(),
            }],
            year: None,
            journal_abbrev: None,
            journal_full: None,
            volume: None,
            issue_number: None,
            pages: None,
            issn: None,
            doi: None,
            arxiv_id: None,
            mr_number: None,
            url: None,
            msc_primary: None,
            msc_secondary: vec![],
            edited_fields: vec![
                "year".into(),
                "journal_abbrev".into(),
                "journal_full".into(),
                "volume".into(),
                "issue_number".into(),
                "pages".into(),
                "issn".into(),
                "doi".into(),
                "arxiv_id".into(),
                "mr_number".into(),
                "url".into(),
                "msc_primary".into(),
                "msc_secondary".into(),
            ],
            ..Default::default()
        },
        Some(&[
            "authors".to_string(),
            "title".to_string(),
            "work_type".to_string(),
        ]),
        false,
    )
    .unwrap();

    assert_eq!(cleared.work_type, "book");
    assert_eq!(cleared.title, "Principal Component Analysis");
    assert_eq!(cleared.year, None);
    assert_eq!(cleared.journal_abbrev, None);
    assert_eq!(cleared.journal_full, None);
    assert_eq!(cleared.volume, None);
    assert_eq!(cleared.issue_number, None);
    assert_eq!(cleared.pages, None);
    assert_eq!(cleared.issn, None);
    assert_eq!(cleared.doi, None);
    assert_eq!(cleared.arxiv_id, None);
    assert_eq!(cleared.arxiv_version, None);
    assert_eq!(cleared.mr_number, None);
    assert_eq!(cleared.mr_number_display, None);
    assert_eq!(cleared.url, None);
    assert_eq!(cleared.msc_primary, None);
    assert_eq!(cleared.msc_primary_status, "none");
    assert!(cleared.msc_secondary.is_empty());
    assert_eq!(cleared.metadata_source.as_deref(), Some("manual"));

    let bib = crate::metadata::io::export_documents_bibtex(
        &[cleared],
        &crate::bibtex::BibtexExportOptions::default(),
    );
    assert!(!bib.contains("3479904"), "stale MRNUMBER must be removed from BibTeX: {bib}");
    assert!(!bib.contains("10.1098/rsta.2015.0202"), "cleared DOI must not remain in BibTeX: {bib}");
    assert!(!bib.contains("2016"), "cleared YEAR must not remain in BibTeX: {bib}");
}

#[test]
fn book_vs_article_rejects_reviews_preserves_long_papers_and_uses_filename_isbn_in_guided_mode() {
    // 1. Page span parsing
    assert_eq!(parsed_article_page_count("84"), Some(1));
    assert_eq!(parsed_article_page_count("888"), Some(1));
    assert_eq!(parsed_article_page_count("84--86"), Some(3));
    assert_eq!(parsed_article_page_count("577--685"), Some(109));
    assert_eq!(parsed_article_page_count("20150202, 16"), Some(16));

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("book_guard.db"), 2).unwrap();
    let cfg = AppConfig::default();

    // 2. Jolliffe book with locked title/authors/work_type and ISBN in filename (518 pages)
    let jolliffe_id = {
        let w = db.writer();
        let id = create_heuristic_document(&w, "Principal Component Analysis").unwrap();
        let now = chrono::Utc::now().timestamp();
        w.execute(
            "INSERT INTO source_roots (id, root_path, label, is_enabled, is_reachable, created_at)
             VALUES ('r1', '/tmp/books', 'Books', 1, 1, ?1)",
            params![now],
        )
        .unwrap();
        w.execute(
            "INSERT INTO files (document_id, root_id, rel_path, format, size_bytes, mtime_ns, blake3_hash, is_available, page_count, has_text_layer, created_at, updated_at)
             VALUES (?1, 'r1', 'Principal Component Analysis (Springer Series in Statistics) -- I_ T_ Jolliffe -- Springer -- 9780387224404 -- Anna.pdf', 'pdf', 3315850, 1, 'hash-jolliffe', 1, 518, 1, ?2, ?2)",
            params![id, now],
        )
        .unwrap();
        id
    };

    apply_manual_metadata_edit_with_locks(
        &db,
        &ManualMetadataEdit {
            document_id: jolliffe_id,
            work_type: "book".into(),
            title: "Principal Component Analysis".into(),
            authors: vec![BibliographicAuthor {
                family_name: "Jolliffe".into(),
                given_name: "I. T.".into(),
                role: "author".into(),
            }],
            edited_fields: vec!["work_type".into(), "title".into(), "authors".into()],
            ..Default::default()
        },
        Some(&[
            "work_type".to_string(),
            "title".to_string(),
            "authors".to_string(),
        ]),
        false,
    )
    .unwrap();

    let ids = gather_document_identifiers(&db, &cfg, jolliffe_id).unwrap();
    assert!(ids.looks_like_book);
    assert_eq!(
        ids.isbn.as_deref(),
        Some("9780387224404"),
        "guided book lookup must still harvest checksum-valid ISBN from filename"
    );

    let book_ctx = GatheredDocContext {
        ids: ids.clone(),
        db_title: Some("Principal Component Analysis".into()),
        verify_text: None,
        is_guided: true,
        locked_title: true,
        locked_authors: true,
        strict_author_filter: true,
        locked_year: false,
        locked_book: true,
        page_count: 518,
        isbn_from_filename: true,
    };

    // 2016 16-page survey article must be heavily penalized on a locked book
    let jolliffe_2016_article = CandidateMatch {
        source: "mrlookup".into(),
        score: 0.96,
        record: BibliographicRecord {
            work_type: WorkType::Article,
            title: "Principal component analysis: a review and recent developments".into(),
            authors: vec![BibliographicAuthor {
                family_name: "Jolliffe".into(),
                given_name: "Ian T.".into(),
                role: "author".into(),
            }],
            journal_abbrev: Some("Philos. Trans. Roy. Soc. A".into()),
            pages: Some("20150202, 16".into()),
            year: Some(2016),
            ..Default::default()
        },
    };
    assert!(
        context_verification_factor(&jolliffe_2016_article, &book_ctx) <= 0.45,
        "16-page @article must never auto-match a locked 518-page @book"
    );

    // 1-page JSTOR book review (like Simmons / Jackson) must be discarded (< 0.30)
    let jstor_review = CandidateMatch {
        source: "crossref".into(),
        score: 0.95,
        record: BibliographicRecord {
            work_type: WorkType::Article,
            title: "Calculus with Analytic Geometry".into(),
            journal_abbrev: Some("Amer. Math. Monthly".into()),
            publisher: Some("JSTOR".into()),
            pages: Some("888".into()),
            year: Some(1988),
            ..Default::default()
        },
    };
    assert!(
        context_verification_factor(&jstor_review, &book_ctx) <= 0.26,
        "1-page JSTOR book review must be rejected for books"
    );

    // Real book candidate must pass with factor 1.0
    let jolliffe_book = CandidateMatch {
        source: "harvard".into(),
        score: 0.98,
        record: BibliographicRecord {
            work_type: WorkType::Book,
            title: "Principal component analysis".into(),
            authors: vec![BibliographicAuthor {
                family_name: "Jolliffe".into(),
                given_name: "I. T.".into(),
                role: "author".into(),
            }],
            publisher: Some("Springer".into()),
            address: Some("New York".into()),
            series: Some("Springer Series in Statistics".into()),
            isbn: Some("9780387224404".into()),
            year: Some(2002),
            ..Default::default()
        },
    };
    assert!((context_verification_factor(&jolliffe_book, &book_ctx) - 1.0).abs() < 1e-6);

    // Long legitimate journal article (109 pages in a 110-page PDF, unlocked work_type) stays accepted
    let long_paper_ctx = GatheredDocContext {
        ids: ExtractedIdentifiers {
            looks_like_book: true,
            ..Default::default()
        },
        db_title: Some("Long Annals Paper".into()),
        verify_text: None,
        is_guided: false,
        locked_title: false,
        locked_authors: false,
        strict_author_filter: false,
        locked_year: false,
        locked_book: false,
        page_count: 110,
        isbn_from_filename: false,
    };
    let long_annals_paper = CandidateMatch {
        source: "mrlookup".into(),
        score: 0.97,
        record: BibliographicRecord {
            work_type: WorkType::Article,
            title: "Long Annals Paper".into(),
            journal_abbrev: Some("Ann. of Math. (2)".into()),
            pages: Some("577--685".into()),
            year: Some(2005),
            ..Default::default()
        },
    };
    assert!(
        (book_vs_article_factor(&long_annals_paper, &long_paper_ctx) - 1.0).abs() < 1e-6,
        "legitimate 109-page journal paper must not be penalized"
    );

    // Applying an article record to a locked book must never pollute journal fields
    {
        let w = db.writer();
        apply_record_respecting_locks(&w, jolliffe_id, &jolliffe_2016_article.record, false)
            .unwrap();
    }
    let after = get_document_metadata(&db, jolliffe_id).unwrap();
    assert_eq!(after.work_type, "book");
    assert_eq!(after.journal_abbrev, None);
    assert_eq!(after.journal_full, None);
    assert_eq!(after.issue_number, None);
    assert_eq!(after.issn, None);
}
