<script lang="ts">
  import { onDestroy } from 'svelte';
  import { APP_VERSION } from '../appVersion';
  import { tr, type Lang } from '../i18n';
  import Icon from './Icon.svelte';
  import PaperoLogo from './PaperoLogo.svelte';
  import type {
    MetadataSearchFilter,
    SortDirection,
    SortField,
    SourceRoot,
    VerifiedFilter,
    WorkCategory,
  } from '../types';

  interface Props {
    lang?: Lang;
    query: string;
    searchMode: 'content' | 'metadata';
    metaFilter: MetadataSearchFilter;
    activeLeftView: 'library' | 'duplicates';
    pendingDuplicatesCount: number;
    scanning: boolean;
    scanPaused?: boolean;
    totalDocsCount?: number;
    unresolvedMetaCount?: number;
    fetchingBulkMeta?: boolean;
    roots: SourceRoot[];
    inspectorOpen: boolean;
    notesScopeActive?: boolean;
    hasNotes?: boolean;
    statementsOnly?: boolean;
    statementKindGroup?: string;
    catalogCollapsed?: boolean;
    updateAvailableVersion?: string | null;
    onSearch: (q: string) => void;
    onClearSearch: () => void;
    onSearchModeChange: (mode: 'content' | 'metadata') => void;
    onMetaFilterChange: (next: MetadataSearchFilter) => void;
    onWorkCategoryChange?: (cat: WorkCategory) => void;
    onToggleNotesScope?: (active: boolean) => void;
    onToggleStatementsOnly?: (active: boolean) => void;
    onStatementKindGroupChange?: (group: string) => void;
    onToggleCatalog?: () => void;
    onOpenClassics?: () => void;
    onOpenCatalogGraph?: () => void;
    onVerifiedFilterChange?: (vf: VerifiedFilter) => void;
    onSortByChange?: (sortBy: SortField) => void;
    onToggleSortDir?: () => void;
    onToggleLeftView: (view: 'library' | 'duplicates') => void;
    onToggleInspector: () => void;
    onAddFolder: () => void;
    onRescan: () => void;
    onControlRescan: (action: 'pause' | 'resume' | 'cancel') => void;
    onFetchAllMetadata?: () => void;
    onCancelBulkMetadata?: () => void;
    onExportBibtex: () => void;
    onExportCsv: () => void;
    onImportMetadata: () => void;
    onOpenSettings: () => void;
  }

  let {
    lang = 'it',
    query = $bindable(),
    searchMode,
    metaFilter,
    activeLeftView,
    pendingDuplicatesCount,
    scanning,
    scanPaused = false,
    totalDocsCount = 0,
    unresolvedMetaCount = 0,
    fetchingBulkMeta = false,
    roots,
    inspectorOpen,
    notesScopeActive = false,
    hasNotes = false,
    statementsOnly = false,
    statementKindGroup = 'all',
    catalogCollapsed = false,
    updateAvailableVersion = null,
    onSearch,
    onClearSearch,
    onSearchModeChange,
    onMetaFilterChange,
    onWorkCategoryChange,
    onToggleNotesScope,
    onToggleStatementsOnly,
    onStatementKindGroupChange,
    onToggleCatalog,
    onOpenClassics,
    onOpenCatalogGraph,
    onVerifiedFilterChange,
    onSortByChange,
    onToggleSortDir,
    onToggleLeftView,
    onToggleInspector,
    onAddFolder,
    onRescan,
    onControlRescan,
    onFetchAllMetadata,
    onCancelBulkMetadata,
    onExportBibtex,
    onExportCsv,
    onImportMetadata,
    onOpenSettings,
  }: Props = $props();

  let searchInputEl = $state<HTMLInputElement | null>(null);
  let metaDebounceTimer: ReturnType<typeof setTimeout> | null = null;
  let filterDebounceTimer: ReturnType<typeof setTimeout> | null = null;
  let pendingFilterPatch: Partial<MetadataSearchFilter> = {};

  const effectiveWorkCat = $derived<WorkCategory>(
    metaFilter.work_category === 'paper' || metaFilter.work_category === 'book'
      ? metaFilter.work_category
      : 'all'
  );
  const effectiveVerifiedFilter = $derived<VerifiedFilter>(
    metaFilter.verified_filter === 'unverified' || metaFilter.verified_filter === 'verified'
      ? metaFilter.verified_filter
      : 'all'
  );
  const effectiveSortBy = $derived<SortField>(metaFilter.sort_by ?? 'updated');
  const effectiveSortDir = $derived<SortDirection>(
    metaFilter.sort_dir ??
      (effectiveSortBy === 'title' || effectiveSortBy === 'author' ? 'asc' : 'desc')
  );

  function scheduleMetadataSearch(q: string) {
    if (metaDebounceTimer) clearTimeout(metaDebounceTimer);
    metaDebounceTimer = setTimeout(() => {
      metaDebounceTimer = null;
      onSearch(q);
    }, 160);
  }

  function scheduleMetaFilterChange(patch: Partial<MetadataSearchFilter>) {
    pendingFilterPatch = { ...pendingFilterPatch, ...patch };
    if (filterDebounceTimer) clearTimeout(filterDebounceTimer);
    filterDebounceTimer = setTimeout(() => {
      filterDebounceTimer = null;
      const merged = pendingFilterPatch;
      pendingFilterPatch = {};
      onMetaFilterChange({ ...metaFilter, ...merged });
    }, 160);
  }

  onDestroy(() => {
    if (metaDebounceTimer) {
      clearTimeout(metaDebounceTimer);
      metaDebounceTimer = null;
    }
    if (filterDebounceTimer) {
      clearTimeout(filterDebounceTimer);
      filterDebounceTimer = null;
    }
  });

  export function focusSearch() {
    searchInputEl?.focus();
    searchInputEl?.select();
  }

  function submitSearch(e: Event) {
    e.preventDefault();
    if (metaDebounceTimer) {
      clearTimeout(metaDebounceTimer);
      metaDebounceTimer = null;
    }
    onSearch(query);
  }
</script>

<header class="topbar">
  <div class="brand">
    <PaperoLogo size={24} class="brand-logo" />
    <strong class="brand-name" title={`Papero v${APP_VERSION}`}>Papero</strong>
    <span class="brand-version" title={`Papero v${APP_VERSION}`}>{APP_VERSION}</span>
    <span
      class="roots-pill"
      title={roots.length > 0
        ? roots.map((r) => `${r.label}: ${r.root_path}`).join('\n')
        : lang === 'en'
          ? 'No source folders configured'
          : 'Nessuna cartella sorgente configurata'}
    >
      <Icon name="folder" size={12} />
      <span>{roots.length}</span>
    </span>
  </div>

  <form class="search-form" onsubmit={submitSearch}>
    <select
      class="search-mode-select"
      aria-label={lang === 'en' ? 'Search mode' : 'Modalità di ricerca'}
      title={searchMode === 'content'
        ? lang === 'en'
          ? 'Full-text search (BM25 + hybrid semantics)'
          : 'Ricerca nel testo completo (BM25 + semantica ibrida)'
        : lang === 'en'
          ? 'Filter by title, author, year, journal, MSC'
          : 'Filtra per titolo, autore, anno, rivista, MSC'}
      value={searchMode}
      onchange={(e) => {
        if (metaDebounceTimer) {
          clearTimeout(metaDebounceTimer);
          metaDebounceTimer = null;
        }
        onSearchModeChange((e.currentTarget as HTMLSelectElement).value as 'content' | 'metadata');
      }}
    >
      <option value="content">{tr(lang, 'modeContent')}</option>
      <option value="metadata">{tr(lang, 'modeMetadata')}</option>
    </select>
    <select
      class="search-scope-select"
      class:filtered={notesScopeActive || effectiveWorkCat !== 'all'}
      aria-label={lang === 'en' ? 'Filter scope' : 'Ambito ricerca'}
      title={lang === 'en'
        ? 'Contextual scope: All, Papers, Books' + (hasNotes ? ', or Notes' : '')
        : 'Ambito ricerca: Tutti, solo Paper, solo Libri' + (hasNotes ? ' o solo Note' : '')}
      value={notesScopeActive && hasNotes ? 'notes' : effectiveWorkCat}
      onchange={(e) => {
        const raw = (e.currentTarget as HTMLSelectElement).value;
        if (raw === 'notes') {
          onToggleNotesScope?.(true);
        } else {
          if (notesScopeActive) onToggleNotesScope?.(false);
          const val = raw as WorkCategory;
          if (onWorkCategoryChange) onWorkCategoryChange(val);
          else onMetaFilterChange({ ...metaFilter, work_category: val });
        }
      }}
    >
      <option value="all">{tr(lang, 'filterAll')}</option>
      <option value="paper">{tr(lang, 'filterPapers')}</option>
      <option value="book">{tr(lang, 'filterBooks')}</option>
      {#if hasNotes}
        <option value="notes">{tr(lang, 'filterNotes')}</option>
      {/if}
    </select>
    <input
      class="search-input"
      bind:this={searchInputEl}
      type="search"
      placeholder={notesScopeActive
        ? lang === 'en'
          ? 'Semantic & keyword search in your notes, ink notes & highlights…'
          : 'Ricerca semantica e testuale nelle tue note, note a mano ed evidenziazioni…'
        : searchMode === 'content'
          ? statementsOnly
            ? lang === 'en'
              ? 'Search Theorems, Lemmas, Propositions, Definitions…'
              : 'Cerca Teoremi, Lemmi, Proposizioni, Definizioni…'
            : tr(lang, 'searchContentPlaceholder')
          : tr(lang, 'searchMetadataPlaceholder')}
      bind:value={query}
      oninput={() => {
        if (notesScopeActive || searchMode === 'metadata') scheduleMetadataSearch(query);
      }}
    />
    {#if searchMode === 'content' && !notesScopeActive && onToggleStatementsOnly}
      <button
        type="button"
        class="stmt-pill-btn"
        class:active={statementsOnly}
        aria-pressed={statementsOnly}
        title={lang === 'en'
          ? 'Statements only: Theorems, Lemmas, Propositions, Definitions, Remarks, Examples'
          : 'Solo enunciati: Teoremi, Lemmi, Proposizioni, Definizioni, Osservazioni, Esempi'}
        onclick={() => onToggleStatementsOnly(!statementsOnly)}
      >
        § {tr(lang, 'statementsShortLabel')}
      </button>
      {#if statementsOnly && onStatementKindGroupChange}
        <select
          class="stmt-kind-select"
          aria-label={tr(lang, 'statementsOnlyLabel')}
          value={statementKindGroup}
          onchange={(e) =>
            onStatementKindGroupChange((e.currentTarget as HTMLSelectElement).value)}
        >
          <option value="all">{tr(lang, 'stmtAll')}</option>
          <option value="theorem">{tr(lang, 'stmtTheoremGroup')}</option>
          <option value="definition">{tr(lang, 'stmtDefinitions')}</option>
          <option value="remark">{tr(lang, 'stmtRemarks')}</option>
          <option value="example">{tr(lang, 'stmtExamples')}</option>
          <option value="conjecture">{tr(lang, 'stmtConjectures')}</option>
        </select>
      {/if}
    {/if}
    {#if query.trim()}
      <button
        type="button"
        class="search-clear-btn"
        aria-label={tr(lang, 'btnClear')}
        title={tr(lang, 'btnClear')}
        onclick={() => {
          if (metaDebounceTimer) {
            clearTimeout(metaDebounceTimer);
            metaDebounceTimer = null;
          }
          onClearSearch();
        }}
      >
        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true">
          <path d="M18 6 6 18M6 6l12 12" />
        </svg>
      </button>
    {/if}
    <button
      type="submit"
      class="search-submit-btn primary"
      aria-label={tr(lang, 'btnSearch')}
      title={tr(lang, 'btnSearch')}
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <circle cx="11" cy="11" r="7" />
        <path d="m20 20-3.5-3.5" />
      </svg>
    </button>
  </form>

  <div class="actions">
    <!-- Gruppo 1: Cartelle, Scansione & Metadati -->
    <div class="btn-group">
      <button
        type="button"
        class="icon-btn"
        data-tip={lang === 'en' ? 'Add source folder…' : 'Aggiungi cartella…'}
        aria-label={tr(lang, 'addFolder')}
        onclick={onAddFolder}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
          <path d="M12 10v6M9 13h6" />
        </svg>
      </button>

      <button
        type="button"
        class="icon-btn"
        class:primary={!scanning && roots.length > 0 && totalDocsCount === 0}
        disabled={scanning || roots.length === 0}
        data-tip={scanning
          ? tr(lang, 'scanning')
          : lang === 'en'
            ? 'Rescan folders (⌘R)'
            : 'Riscansiona cartelle (⌘R)'}
        aria-label={scanning ? tr(lang, 'scanning') : tr(lang, 'rescan')}
        onclick={onRescan}
      >
        <svg class:spin={scanning} viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M21 12a9 9 0 0 0-15.5-6.36L3 8" />
          <path d="M3 3v5h5" />
          <path d="M3 12a9 9 0 0 0 15.5 6.36L21 16" />
          <path d="M21 21v-5h-5" />
        </svg>
      </button>

      {#if scanning}
        <button
          type="button"
          class="icon-btn"
          data-tip={scanPaused
            ? lang === 'en'
              ? 'Resume scan'
              : 'Riprendi scansione'
            : lang === 'en'
              ? 'Pause scan'
              : 'Metti in pausa'}
          aria-label={scanPaused
            ? lang === 'en'
              ? 'Resume scan'
              : 'Riprendi scansione'
            : lang === 'en'
              ? 'Pause scan'
              : 'Metti in pausa'}
          onclick={() => {
            onControlRescan(scanPaused ? 'resume' : 'pause');
          }}
        >
          {#if scanPaused}
            <Icon name="play" size={14} />
          {:else}
            <Icon name="pause" size={14} />
          {/if}
        </button>
        <button
          type="button"
          class="icon-btn danger-hover"
          data-tip={lang === 'en' ? 'Cancel scan' : 'Annulla scansione'}
          aria-label={lang === 'en' ? 'Cancel scan' : 'Annulla scansione'}
          onclick={() => onControlRescan('cancel')}
        >
          <Icon name="stop" size={14} />
        </button>
      {/if}

      {#if onFetchAllMetadata}
        {#if fetchingBulkMeta}
          <button
            type="button"
            class="icon-btn active-pulse"
            disabled
            data-tip={lang === 'en' ? 'Fetching metadata…' : 'Ricerca metadati in corso…'}
            aria-label={lang === 'en' ? 'Fetching metadata…' : 'Ricerca metadati in corso…'}
          >
            <svg class="spin" viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
              <path d="M12 3a9 9 0 1 0 9 9" />
            </svg>
          </button>
          {#if onCancelBulkMetadata}
            <button
              type="button"
              class="icon-btn danger-hover"
              data-tip={lang === 'en' ? 'Stop metadata scan' : 'Interrompi scansione metadati'}
              aria-label={lang === 'en' ? 'Stop metadata scan' : 'Interrompi scansione metadati'}
              onclick={onCancelBulkMetadata}
            >
              <svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true">
                <rect x="6" y="6" width="12" height="12" rx="2" />
              </svg>
            </button>
          {/if}
        {:else}
          <button
            type="button"
            class="icon-btn"
            class:primary={unresolvedMetaCount > 0}
            disabled={scanning || totalDocsCount === 0}
            data-tip={lang === 'en'
              ? `Scan metadata for all papers${unresolvedMetaCount > 0 ? ` (${unresolvedMetaCount} pending)` : ''}`
              : `Aggiorna metadati di tutti i documenti${unresolvedMetaCount > 0 ? ` (${unresolvedMetaCount} da completare)` : ''}`}
            aria-label={lang === 'en' ? 'Scan all metadata' : 'Metadati tutti'}
            onclick={onFetchAllMetadata}
          >
            <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <ellipse cx="11" cy="6" rx="7" ry="3" />
              <path d="M4 6v5c0 1.66 3.13 3 7 3 1.4 0 2.7-.18 3.8-.48" />
              <path d="M4 11v5c0 1.66 3.13 3 7 3 .85 0 1.67-.07 2.42-.19" />
              <path d="m18.5 13.5 1.1 2.4 2.4 1.1-2.4 1.1-1.1 2.4-1.1-2.4-2.4-1.1 2.4-1.1z" />
            </svg>
            {#if unresolvedMetaCount > 0}
              <span class="btn-badge">{unresolvedMetaCount}</span>
            {/if}
          </button>
        {/if}
      {/if}
    </div>

    <span class="v-divider" aria-hidden="true"></span>

    <!-- Gruppo 2: Importa / Esporta -->
    <div class="btn-group">
      <button
        type="button"
        class="icon-btn"
        data-tip={tr(lang, 'importBib')}
        aria-label={tr(lang, 'importBib')}
        onclick={onImportMetadata}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M12 3v12" />
          <path d="m8 11 4 4 4-4" />
          <path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2" />
        </svg>
      </button>

      <button
        type="button"
        class="icon-btn"
        data-tip={tr(lang, 'exportBib')}
        aria-label={tr(lang, 'exportBib')}
        onclick={onExportBibtex}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M9 5C7 5 6 6 6 8v2c0 1.2-1 2-2 2 1 0 2 .8 2 2v2c0 2 1 3 3 3" />
          <path d="M15 5c2 0 3 1 3 3v2c0 1.2 1 2 2 2-1 0-2 .8-2 2v2c0 2-1 3-3 3" />
        </svg>
      </button>

      <button
        type="button"
        class="icon-btn"
        data-tip={tr(lang, 'exportCsv')}
        aria-label={tr(lang, 'exportCsv')}
        onclick={onExportCsv}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <rect x="3" y="4" width="18" height="16" rx="2" />
          <path d="M3 10h18M3 15h18M9 4v16M15 4v16" />
        </svg>
      </button>
    </div>

    <span class="v-divider" aria-hidden="true"></span>

    <!-- Gruppo 3: Doppioni, Ispettore & Impostazioni -->
    <div class="btn-group">
      <button
        type="button"
        class="icon-btn"
        class:active-toggle={activeLeftView === 'duplicates'}
        data-tip={`${tr(lang, 'duplicates')} (${pendingDuplicatesCount})`}
        aria-label={`${tr(lang, 'duplicates')} (${pendingDuplicatesCount})`}
        onclick={() => onToggleLeftView(activeLeftView === 'duplicates' ? 'library' : 'duplicates')}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <rect x="8" y="8" width="12" height="12" rx="2" />
          <path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" />
        </svg>
        {#if pendingDuplicatesCount > 0}
          <span class="btn-badge warn">{pendingDuplicatesCount}</span>
        {/if}
      </button>

      {#if onToggleCatalog}
        <button
          type="button"
          class="icon-btn tip-end"
          class:active-toggle={!catalogCollapsed}
          data-tip={catalogCollapsed
            ? tr(lang, 'expandCatalogTip')
            : tr(lang, 'collapseCatalogTip')}
          aria-label={tr(lang, 'catalogHeader')}
          onclick={onToggleCatalog}
        >
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <path d="M9 4v16" />
            <path d="M5.5 8h2M5.5 12h2M5.5 16h2" />
          </svg>
        </button>
      {/if}

      <button
        type="button"
        class="icon-btn tip-end"
        class:active-toggle={inspectorOpen}
        data-tip={lang === 'en' ? 'Toggle Metadata Inspector' : 'Mostra/nascondi Ispettore Metadati'}
        aria-label={tr(lang, 'inspector')}
        onclick={onToggleInspector}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <rect x="3" y="4" width="18" height="16" rx="2" />
          <path d="M15 4v16" />
          <path d="M17.5 8h1.5M17.5 12h1.5M17.5 16h1.5" />
        </svg>
      </button>

      {#if onOpenCatalogGraph}
        <button
          type="button"
          class="icon-btn tip-end"
          disabled={totalDocsCount === 0}
          data-tip={lang === 'en'
            ? 'Catalog citation graph (all papers & books)'
            : 'Grafo delle citazioni di tutto il catalogo'}
          aria-label={lang === 'en' ? 'Catalog citation graph' : 'Grafo citazioni catalogo'}
          onclick={onOpenCatalogGraph}
        >
          <Icon name="graph" size={16} strokeWidth={1.8} />
        </button>
      {/if}

      {#if onOpenClassics}
        <button
          type="button"
          class="icon-btn tip-end"
          data-tip={lang === 'en'
            ? 'Suggested Classics (most-cited missing papers & books)'
            : 'Classici suggeriti (paper e libri più citati che mancano)'}
          aria-label={tr(lang, 'suggestedClassicsTitle')}
          onclick={onOpenClassics}
        >
          <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20" />
            <path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z" />
            <path d="m12 6.5 1 2.2 2.2 1-2.2 1-1 2.2-1-2.2-2.2-1 2.2-1z" />
          </svg>
        </button>
      {/if}

      <button
        type="button"
        class="icon-btn tip-end"
        data-tip={updateAvailableVersion
          ? lang === 'en'
            ? `Settings (⌘,) · Update v${updateAvailableVersion} available`
            : `Impostazioni (⌘,) · Aggiornamento v${updateAvailableVersion} disponibile`
          : lang === 'en'
            ? 'Settings (⌘,)'
            : 'Impostazioni (⌘,)'}
        aria-label={tr(lang, 'settings')}
        onclick={onOpenSettings}
      >
        <svg viewBox="0 0 24 24" width="17" height="17" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
        {#if updateAvailableVersion}
          <span class="update-dot" aria-hidden="true"></span>
        {/if}
      </button>
    </div>
  </div>
</header>

{#if searchMode === 'metadata'}
  <div class="meta-filter-bar">
    <label>
      {lang === 'en' ? 'Type:' : 'Tipo:'}
      <select
        value={effectiveWorkCat}
        onchange={(e) => {
          const val = (e.currentTarget as HTMLSelectElement).value as WorkCategory;
          if (onWorkCategoryChange) onWorkCategoryChange(val);
          else onMetaFilterChange({ ...metaFilter, work_category: val });
        }}
      >
        <option value="all">{tr(lang, 'filterAll')}</option>
        <option value="paper">{tr(lang, 'filterPapers')}</option>
        <option value="book">{tr(lang, 'filterBooks')}</option>
      </select>
    </label>
    <label>
      {lang === 'en' ? 'Review:' : 'Controllo:'}
      <select
        value={effectiveVerifiedFilter}
        onchange={(e) => {
          const val = (e.currentTarget as HTMLSelectElement).value as VerifiedFilter;
          if (onVerifiedFilterChange) onVerifiedFilterChange(val);
          else onMetaFilterChange({ ...metaFilter, verified_filter: val });
        }}
      >
        <option value="all">{tr(lang, 'filterAll')}</option>
        <option value="unverified">{tr(lang, 'filterUnverified')}</option>
        <option value="verified">✓ {tr(lang, 'filterVerified')}</option>
      </select>
    </label>
    <label>
      {lang === 'en' ? 'Format:' : 'Formato:'}
      <select
        value={metaFilter.format ?? ''}
        onchange={(e) =>
          onMetaFilterChange({ ...metaFilter, format: (e.currentTarget as HTMLSelectElement).value || null })}
      >
        <option value="">{tr(lang, 'filterAll')}</option>
        <option value="pdf">PDF</option>
        <option value="djvu">DjVu</option>
      </select>
    </label>
    <label>
      MSC:
      <input
        type="text"
        placeholder={lang === 'en' ? 'e.g. 14' : 'es. 14'}
        value={metaFilter.msc_prefix ?? ''}
        oninput={(e) =>
          scheduleMetaFilterChange({ ...metaFilter, msc_prefix: (e.currentTarget as HTMLInputElement).value || null })}
      />
    </label>
    <label>
      {lang === 'en' ? 'From:' : 'Da anno:'}
      <input
        type="number"
        placeholder="1950"
        value={metaFilter.year_from ?? ''}
        oninput={(e) => {
          const v = (e.currentTarget as HTMLInputElement).value;
          scheduleMetaFilterChange({ ...metaFilter, year_from: v ? Number(v) : null });
        }}
      />
    </label>
    <label>
      {lang === 'en' ? 'To:' : 'A anno:'}
      <input
        type="number"
        placeholder="2026"
        value={metaFilter.year_to ?? ''}
        oninput={(e) => {
          const v = (e.currentTarget as HTMLInputElement).value;
          scheduleMetaFilterChange({ ...metaFilter, year_to: v ? Number(v) : null });
        }}
      />
    </label>
    <div class="meta-sort-group">
      <label>
        {lang === 'en' ? 'Sort:' : 'Ordina:'}
        <select
          value={effectiveSortBy}
          onchange={(e) => {
            const val = (e.currentTarget as HTMLSelectElement).value as SortField;
            if (onSortByChange) onSortByChange(val);
            else {
              const defDir: SortDirection = val === 'title' || val === 'author' ? 'asc' : 'desc';
              onMetaFilterChange({ ...metaFilter, sort_by: val, sort_dir: defDir });
            }
          }}
        >
          <option value="updated">{tr(lang, 'sortUpdated')}</option>
          <option value="last_opened">{lang === 'en' ? 'Last opened' : 'Ultima lettura'}</option>
          <option value="title">{tr(lang, 'sortTitle')}</option>
          <option value="author">{tr(lang, 'sortAuthor')}</option>
          <option value="year">{tr(lang, 'sortYear')}</option>
        </select>
      </label>
      <button
        type="button"
        class="meta-sort-dir-btn"
        title={effectiveSortDir === 'asc' ? tr(lang, 'sortOrderAsc') : tr(lang, 'sortOrderDesc')}
        aria-label={effectiveSortDir === 'asc' ? tr(lang, 'sortOrderAsc') : tr(lang, 'sortOrderDesc')}
        onclick={() => {
          if (onToggleSortDir) onToggleSortDir();
          else {
            const nextDir: SortDirection = effectiveSortDir === 'asc' ? 'desc' : 'asc';
            onMetaFilterChange({ ...metaFilter, sort_dir: nextDir });
          }
        }}
      >
        {#if effectiveSortDir === 'asc'}
          <Icon name="arrow-up" size={13} />
        {:else}
          <Icon name="arrow-down" size={13} />
        {/if}
      </button>
    </div>
  </div>
{/if}

<style>
  .topbar {
    position: relative;
    z-index: 40;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 12px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    min-height: 46px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 7px;
    white-space: nowrap;
    flex-shrink: 0;
  }
  .brand :global(.brand-logo) {
    width: 24px;
    height: 24px;
    flex-shrink: 0;
  }
  .brand-name {
    font-size: 14px;
    letter-spacing: -0.01em;
  }
  .brand-version {
    font-size: 10.5px;
    font-weight: 500;
    color: var(--text-muted);
    opacity: 0.8;
    margin-left: -2px;
  }
  .roots-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    font-weight: 600;
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--bg-muted);
    color: var(--text-muted);
    border: 1px solid var(--border);
  }
  .search-form {
    flex: 1 1 240px;
    min-width: 200px;
    max-width: 680px;
    display: flex;
    align-items: center;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 2px;
    gap: 2px;
    transition: border-color 0.15s, box-shadow 0.15s;
  }
  .search-form:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }
  .search-mode-select {
    border: none;
    background: var(--bg-muted);
    border-radius: 6px;
    padding: 4px 7px;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    flex-shrink: 0;
  }
  .search-mode-select:focus {
    outline: none;
  }
  .search-scope-select {
    border: none;
    background: var(--bg-muted);
    border-radius: 6px;
    padding: 4px 6px;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    flex-shrink: 0;
  }
  .search-scope-select.filtered {
    background: var(--accent-soft);
    color: var(--accent);
    font-weight: 600;
  }
  .search-scope-select:focus {
    outline: none;
  }
  .search-input {
    flex: 1;
    min-width: 90px;
    border: none;
    background: transparent;
    padding: 4px 8px;
    font-size: 13px;
  }
  .search-input:focus {
    outline: none;
  }
  .stmt-pill-btn {
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-muted);
    border-radius: 6px;
    padding: 3px 7px;
    font-size: 11.5px;
    font-weight: 600;
    line-height: 1.2;
    cursor: pointer;
    flex-shrink: 0;
    white-space: nowrap;
    transition: background 0.12s, color 0.12s, border-color 0.12s;
  }
  .stmt-pill-btn:hover {
    background: var(--bg-muted);
    color: var(--text);
  }
  .stmt-pill-btn.active {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: var(--accent);
  }
  .stmt-kind-select {
    height: 26px;
    font-size: 11px;
    padding: 0 6px;
    border-radius: 6px;
    border: 1px solid var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
    font-weight: 600;
    flex-shrink: 0;
  }
  .search-clear-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-muted);
    flex-shrink: 0;
  }
  .search-clear-btn:hover {
    background: var(--bg-muted);
    color: var(--text);
  }
  .search-submit-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border-radius: 6px;
    flex-shrink: 0;
  }
  .actions {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
    white-space: nowrap;
  }
  .btn-group {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .v-divider {
    width: 1px;
    height: 20px;
    background: var(--border);
    margin: 0 2px;
    flex-shrink: 0;
  }
  .icon-btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    min-width: 32px;
    height: 32px;
    padding: 0 7px;
    border-radius: 7px;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    color: var(--text);
    flex-shrink: 0;
    transition: background 0.12s, border-color 0.12s, color 0.12s;
  }
  .icon-btn:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .icon-btn.primary {
    background: var(--accent-solid);
    color: var(--accent-fg);
    border-color: transparent;
  }
  .icon-btn.primary:hover:not(:disabled) {
    filter: brightness(1.07);
    background: var(--accent-solid);
  }
  .icon-btn.active-toggle {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: var(--accent);
  }
  .icon-btn.danger-hover:hover:not(:disabled) {
    border-color: var(--danger);
    color: var(--danger);
    background: var(--danger-soft);
  }
  .btn-badge {
    font-size: 10.5px;
    font-weight: 700;
    line-height: 1;
    padding: 2px 5px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.24);
    color: inherit;
  }
  .icon-btn:not(.primary) .btn-badge {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .icon-btn:not(.primary) .btn-badge.warn {
    background: var(--warn-soft);
    color: var(--warn);
  }
  .icon-btn[data-tip]::after {
    content: attr(data-tip);
    position: absolute;
    top: calc(100% + 7px);
    left: 50%;
    transform: translateX(-50%) translateY(-2px);
    padding: 4px 8px;
    border-radius: 6px;
    background: var(--tooltip-bg);
    color: var(--tooltip-text);
    font-size: 11.5px;
    font-weight: 500;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    box-shadow: var(--shadow-md);
    transition: opacity 0.14s ease, transform 0.14s ease;
    z-index: 90;
  }
  .icon-btn.tip-end[data-tip]::after {
    left: auto;
    right: 0;
    transform: translateY(-2px);
  }
  .icon-btn[data-tip]:hover::after {
    opacity: 1;
    transform: translateX(-50%) translateY(0);
  }
  .icon-btn.tip-end[data-tip]:hover::after {
    transform: translateY(0);
  }
  @keyframes spin360 {
    to {
      transform: rotate(360deg);
    }
  }
  .spin {
    animation: spin360 1s linear infinite;
  }
  .meta-filter-bar {
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 6px 12px;
    background: var(--bg-muted);
    border-bottom: 1px solid var(--border);
    font-size: 12px;
    flex-wrap: wrap;
  }
  .meta-filter-bar input[type='number'],
  .meta-filter-bar input[type='text'] {
    width: 84px;
  }
  .meta-sort-group {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .meta-sort-dir-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 12px;
    font-weight: 700;
    cursor: pointer;
  }
  .meta-sort-dir-btn:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
  }
  .update-dot {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 7px;
    height: 7px;
    border-radius: 999px;
    background: var(--success);
    box-shadow: 0 0 0 1.5px var(--bg-panel);
  }
</style>
