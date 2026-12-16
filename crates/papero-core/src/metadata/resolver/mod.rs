mod batch;
mod context;
mod merge;
mod scoring;
mod search;
#[cfg(test)]
mod tests;
mod waterfall;

pub use batch::{
    clear_metadata_jobs_for_doc, import_metadata_records_into_library, list_all_document_ids,
    list_documents_for_bulk_metadata, run_pending_metadata_jobs,
    run_pending_metadata_jobs_cancellable,
};
pub use merge::{
    apply_extracted_identifiers_to_doc, apply_manual_metadata_edit,
    apply_manual_metadata_edit_with_locks, apply_record_respecting_locks,
    confirm_metadata_candidate, confirm_metadata_candidate_with_options,
    dismiss_metadata_candidate, get_document_metadata, get_documents_metadata_for_export,
    is_document_metadata_verified, prepare_guided_search_edit, set_document_metadata_verified,
    ManualMetadataEdit,
};
pub use search::{search_documents_metadata, MetadataSearchFilter};
pub use waterfall::{resolve_document_metadata, resolve_document_metadata_with_hints};

use crate::config::AppConfig;
use crate::credentials::load_polite_email;
use crate::error::Result;
use crate::metadata::arxiv::ArxivClient;
use crate::metadata::crossref::CrossrefClient;
use crate::metadata::datacite::DataCiteClient;
use crate::metadata::dblp::DblpClient;
use crate::metadata::europepmc::EuropePmcClient;
use crate::metadata::googlebooks::GoogleBooksClient;
use crate::metadata::harvard::HarvardClient;
use crate::metadata::inspirehep::InspireHepClient;
use crate::metadata::loc::LocClient;
use crate::metadata::models::{BibliographicAuthor, DocumentMetadataView};
use crate::metadata::mrlookup::MrLookupClient;
use crate::metadata::openalex::OpenAlexClient;
use crate::metadata::openlibrary::OpenLibraryClient;
use crate::metadata::semanticscholar::SemanticScholarClient;
use crate::metadata::zbmath::ZbMathClient;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataLookupScope {
    SingleRecordUserAction,
    BulkBackgroundScan,
}

#[derive(Debug)]
pub struct WaterfallClients {
    pub mrlookup: MrLookupClient,
    pub zbmath: ZbMathClient,
    pub crossref: CrossrefClient,
    pub dblp: DblpClient,
    pub openalex: OpenAlexClient,
    pub datacite: DataCiteClient,
    pub inspirehep: InspireHepClient,
    pub europepmc: EuropePmcClient,
    pub semanticscholar: SemanticScholarClient,
    pub arxiv: ArxivClient,
    pub harvard: HarvardClient,
    pub loc: LocClient,
    pub googlebooks: GoogleBooksClient,
    pub openlibrary: OpenLibraryClient,
}

impl WaterfallClients {
    pub fn from_config(config: &AppConfig) -> Result<Self> {
        const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
        let email = load_polite_email(config).filter(|m| {
            !m.is_empty() && m.bytes().all(|b| (0x20..=0x7E).contains(&b))
        });
        let ua = match email.as_deref() {
            Some(mail) => format!("Papero/{APP_VERSION} ({mail})"),
            None => format!("Papero/{APP_VERSION}"),
        };
        Ok(Self {
            mrlookup: MrLookupClient::new(ua.clone())?,
            zbmath: ZbMathClient::new(ua.clone())?,
            crossref: CrossrefClient::new(APP_VERSION, email.clone())?,
            dblp: DblpClient::new(ua.clone())?,
            openalex: OpenAlexClient::new(APP_VERSION, email.clone())?,
            datacite: DataCiteClient::new(ua.clone())?,
            inspirehep: InspireHepClient::new(ua.clone())?,
            europepmc: EuropePmcClient::new(ua.clone())?,
            semanticscholar: SemanticScholarClient::new(ua.clone())?,
            arxiv: ArxivClient::new(ua.clone())?,
            harvard: HarvardClient::new(ua.clone())?,
            loc: LocClient::new(ua.clone())?,
            googlebooks: GoogleBooksClient::new(ua)?,
            openlibrary: OpenLibraryClient::new(APP_VERSION, email)?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveOutcome {
    pub document_id: i64,
    pub status: String, // "updated" | "candidates_found" | "offline_only" | "verified_locked" | "unchanged"
    pub source: Option<String>,
    pub candidates_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveAndFetchResult {
    pub outcome: ResolveOutcome,
    pub metadata: DocumentMetadataView,
}

#[derive(Debug, Clone, Default)]
pub struct GuidedSearchHints {
    pub title: Option<String>,
    pub authors: Vec<BibliographicAuthor>,
    pub strict_author_filter: bool,
    pub year: Option<i64>,
    pub work_type: Option<String>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub mr_number: Option<String>,
    pub zbl_number: Option<String>,
    pub isbn: Option<String>,
}
