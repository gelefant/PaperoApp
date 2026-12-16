<script lang="ts">
  import type { Lang } from '../i18n';
  import type {
    AnnotationSearchHit,
    CollectionView,
    ContentSearchDocResult,
    ContentSearchPassageHit,
    DocumentListItem,
    DuplicateFileMember,
    DuplicateGroupView,
    HybridSearchStats,
    LlmAnswerResult,
    LlmCitation,
    LlmPromptPreview,
    LlmProvider,
    MetadataSearchFilter,
    ReadingStatus,
    SortDirection,
    SortField,
    VerifiedFilter,
    WorkCategory,
  } from '../types';
  import DocumentList from './DocumentList.svelte';
  import ContentResults from './ContentResults.svelte';
  import NotesSearchResults from './NotesSearchResults.svelte';
  import type { ContextTarget } from './ContextMenu.svelte';

  interface Props {
    lang: Lang;
    width: number;
    notesScopeActive: boolean;
    activeLeftView: 'library' | 'duplicates';
    query: string;
    committedContentQuery: string;
    notesHits: AnnotationSearchHit[];
    notesLoading: boolean;
    duplicateGroups: DuplicateGroupView[];
    scanningDedup: boolean;
    displayedSearchResults: ContentSearchDocResult[] | null;
    searchStats: HybridSearchStats | null;
    workCategory: WorkCategory;
    statementsOnly: boolean;
    statementKindGroup: string;
    activeFilterChips: string[];
    metaFilter: MetadataSearchFilter;
    llmProvider: LlmProvider;
    llmPreview: LlmPromptPreview | null;
    llmAnswer: LlmAnswerResult | null;
    llmStreamText: string;
    llmLoading: boolean;
    llmError: string;
    documents: DocumentListItem[];
    selectedDocId: number | null;
    selectedDocIds: number[];
    collections: CollectionView[];
    listFontSize: string;
    verifiedFilter: VerifiedFilter;
    unverifiedCount: number;
    sortBy: SortField;
    sortDir: SortDirection;
    onOpenNoteHit: (hit: AnnotationSearchHit) => void;
    onExitNotesScope: () => void;
    onRunDedup: () => void;
    onMergeDuplicates: (groupId: number, keepDocId: number) => void;
    onResolveDuplicate: (groupId: number, decision: 'distinct' | 'versions' | 'editions') => void;
    onOpenSideBySide: (members: DuplicateFileMember[]) => void;
    onOpenDuplicateMember: (member: DuplicateFileMember) => void;
    onRevealFile: (fileId: number) => void;
    onChangeWorkCategory: (cat: WorkCategory) => void;
    onToggleStatementsOnly: (active: boolean) => void;
    onChangeStatementKindGroup: (group: string) => void;
    onChangeContentMetaFilters: (patch: Partial<MetadataSearchFilter>) => void;
    onClearContentFilters: () => void;
    onGenerateLlmAnswer: () => void;
    onOpenCitation: (citation: LlmCitation) => void;
    onOpenPassage: (doc: ContentSearchDocResult, pass: ContentSearchPassageHit) => void;
    onChangeVerifiedFilter: (vf: VerifiedFilter) => void;
    onChangeSortBy: (sb: SortField) => void;
    onToggleSortDir: () => void;
    onToggleVerified: (docId: number, verified: boolean) => void;
    onToggleStarred: (docId: number, starred: boolean) => void;
    onSetReadingStatus: (docId: number, status: ReadingStatus) => void;
    onSelectDoc: (doc: DocumentListItem) => void;
    onChangeSelectedDocIds: (ids: number[]) => void;
    onOpenDoc: (doc: DocumentListItem) => void;
    onConfirmMsc: (docId: number, mscCode: string | null) => Promise<void>;
    onRejectMsc: (docId: number) => Promise<void>;
    onBatchAddTag: (docIds: number[], tagName: string) => Promise<void>;
    onBatchRemoveTag: (docIds: number[], tagName: string) => Promise<void>;
    onBatchSetVerified: (docIds: number[], verified: boolean) => Promise<void>;
    onBatchAddToCollection: (collectionId: number, docIds: number[]) => Promise<void>;
    onBatchExportBibtex: (docIds: number[]) => Promise<void>;
    onBatchExportCsv: (docIds: number[]) => Promise<void>;
    onBatchEnqueueOcr: (docIds: number[]) => Promise<void>;
    onOpenContextMenu: (target: ContextTarget) => void;
  }

  let {
    lang,
    width,
    notesScopeActive,
    activeLeftView,
    query,
    committedContentQuery,
    notesHits,
    notesLoading,
    duplicateGroups,
    scanningDedup,
    displayedSearchResults,
    searchStats,
    workCategory,
    statementsOnly,
    statementKindGroup,
    activeFilterChips,
    metaFilter,
    llmProvider,
    llmPreview,
    llmAnswer,
    llmStreamText,
    llmLoading,
    llmError,
    documents,
    selectedDocId,
    selectedDocIds,
    collections,
    listFontSize,
    verifiedFilter,
    unverifiedCount,
    sortBy,
    sortDir,
    onOpenNoteHit,
    onExitNotesScope,
    onRunDedup,
    onMergeDuplicates,
    onResolveDuplicate,
    onOpenSideBySide,
    onOpenDuplicateMember,
    onRevealFile,
    onChangeWorkCategory,
    onToggleStatementsOnly,
    onChangeStatementKindGroup,
    onChangeContentMetaFilters,
    onClearContentFilters,
    onGenerateLlmAnswer,
    onOpenCitation,
    onOpenPassage,
    onChangeVerifiedFilter,
    onChangeSortBy,
    onToggleSortDir,
    onToggleVerified,
    onToggleStarred,
    onSetReadingStatus,
    onSelectDoc,
    onChangeSelectedDocIds,
    onOpenDoc,
    onConfirmMsc,
    onRejectMsc,
    onBatchAddTag,
    onBatchRemoveTag,
    onBatchSetVerified,
    onBatchAddToCollection,
    onBatchExportBibtex,
    onBatchExportCsv,
    onBatchEnqueueOcr,
    onOpenContextMenu,
  }: Props = $props();
</script>

<section class="left-pane" style="width: {width}px;">
  {#if notesScopeActive}
    <NotesSearchResults
      {lang}
      {query}
      hits={notesHits}
      loading={notesLoading}
      onOpenHit={onOpenNoteHit}
      onExitNotesScope={onExitNotesScope}
    />
  {:else if activeLeftView === 'duplicates'}
    {#await import('./DuplicatesView.svelte') then { default: DuplicatesViewComp }}
      <DuplicatesViewComp
        {lang}
        groups={duplicateGroups}
        {scanningDedup}
        onRunDedup={onRunDedup}
        onMerge={onMergeDuplicates}
        onResolve={onResolveDuplicate}
        onOpenSideBySide={onOpenSideBySide}
        onOpenMember={onOpenDuplicateMember}
        onRevealFile={onRevealFile}
      />
    {/await}
  {:else if displayedSearchResults !== null}
    <ContentResults
      {lang}
      query={committedContentQuery || query}
      results={displayedSearchResults}
      {searchStats}
      {workCategory}
      {statementsOnly}
      {statementKindGroup}
      {activeFilterChips}
      authorFilter={metaFilter.author ?? ''}
      yearFromFilter={metaFilter.year_from ?? null}
      yearToFilter={metaFilter.year_to ?? null}
      {onChangeWorkCategory}
      {onToggleStatementsOnly}
      {onChangeStatementKindGroup}
      {onChangeContentMetaFilters}
      {onClearContentFilters}
      {llmProvider}
      {llmPreview}
      {llmAnswer}
      {llmStreamText}
      {llmLoading}
      {llmError}
      onGenerateAnswer={onGenerateLlmAnswer}
      {onOpenCitation}
      onOpenDocTopMatch={(doc) => {
        const first = doc.passages[0];
        if (first) onOpenPassage(doc, first);
      }}
      {onOpenPassage}
      onContextMenu={(e, doc, pageOrd) => {
        onOpenContextMenu({
          x: e.clientX,
          y: e.clientY,
          documentId: doc.document_id,
          fileId: doc.file_id,
          format: doc.format,
          isAvailable: doc.is_available,
          pageOrd,
        });
      }}
    />
  {:else}
    <DocumentList
      {lang}
      {documents}
      {selectedDocId}
      {selectedDocIds}
      {collections}
      {listFontSize}
      {workCategory}
      {verifiedFilter}
      {unverifiedCount}
      {sortBy}
      {sortDir}
      {onChangeWorkCategory}
      {onChangeVerifiedFilter}
      {onChangeSortBy}
      {onToggleSortDir}
      {onToggleVerified}
      {onToggleStarred}
      {onSetReadingStatus}
      {onSelectDoc}
      {onChangeSelectedDocIds}
      {onOpenDoc}
      {onConfirmMsc}
      {onRejectMsc}
      {onBatchAddTag}
      {onBatchRemoveTag}
      {onBatchSetVerified}
      {onBatchAddToCollection}
      {onBatchExportBibtex}
      {onBatchExportCsv}
      {onBatchEnqueueOcr}
      onContextMenu={(e, doc) => {
        onOpenContextMenu({
          x: e.clientX,
          y: e.clientY,
          documentId: doc.document_id,
          fileId: doc.file_id,
          format: doc.format,
          isAvailable: doc.is_available,
          pageOrd: 1,
        });
      }}
    />
  {/if}
</section>

<style>
  .left-pane {
    flex-shrink: 0;
    max-width: 55vw;
    background: var(--bg-panel);
    overflow: hidden;
  }
</style>
