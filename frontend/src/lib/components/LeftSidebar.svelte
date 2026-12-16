<script lang="ts">
  import { tr, type Lang } from '../i18n';
  import Icon from './Icon.svelte';
  import type {
    CollectionView,
    MscTreeNode,
    ReadingStatus,
    SavedSearchView,
    SourceRoot,
    TagSummary,
    TopicClusterView,
  } from '../types';

  interface QuickViewCounts {
    all: number;
    recent: number;
    reading: number;
    starred: number;
  }

  interface Props {
    lang?: Lang;
    collapsed: boolean;
    onToggleCollapse: () => void;
    mscTree: MscTreeNode[];
    clusters: TopicClusterView[];
    tags: TagSummary[];
    roots: SourceRoot[];
    collections?: CollectionView[];
    savedSearches?: SavedSearchView[];
    activeMscPrefix: string | null;
    activeClusterId: number | null;
    activeTag: string | null;
    activeRootId: string | null;
    activeCollectionId?: number | null;
    activeReadingStatus?: ReadingStatus | string | null;
    activeStarredOnly?: boolean;
    activeRecentOnly?: boolean;
    quickViewCounts?: QuickViewCounts;
    knnBusy: boolean;
    clusteringBusy: boolean;
    onSelectMsc: (code: string | null) => void;
    onSelectCluster: (clusterId: number | null) => void;
    onSelectTag: (tagName: string | null) => void;
    onSelectRoot: (rootId: string | null) => void;
    onSelectCollection?: (collectionId: number | null) => void;
    onSelectQuickView?: (view: 'all' | 'recent' | 'reading' | 'starred') => void;
    onCreateCollection?: (name: string) => Promise<void>;
    onRenameCollection?: (collectionId: number, name: string) => Promise<void>;
    onDeleteCollection?: (collectionId: number) => Promise<void>;
    onReorderCollections?: (orderedIds: number[]) => Promise<void>;
    onConfigureCollectionBibSync?: (col: CollectionView) => Promise<void>;
    onSyncCollectionBibNow?: (col: CollectionView) => Promise<void>;
    onOpenCollectionGraph?: (col: CollectionView) => void;
    onOpenCatalogGraph?: () => void;
    onSaveCurrentView?: (name: string) => Promise<void>;
    onApplySavedSearch?: (view: SavedSearchView) => Promise<void>;
    onDeleteSavedSearch?: (id: number) => Promise<void>;
    onClearAllFilters: () => void;
    onRunKnnProposals: () => Promise<void>;
    onRunClustering: () => Promise<void>;
    onRenameCluster: (clusterId: number, label: string) => Promise<void>;
  }

  let {
    lang = 'it',
    collapsed,
    onToggleCollapse,
    mscTree,
    clusters,
    tags,
    roots,
    collections = [],
    savedSearches = [],
    activeMscPrefix,
    activeClusterId,
    activeTag,
    activeRootId,
    activeCollectionId = null,
    activeReadingStatus = null,
    activeStarredOnly = false,
    activeRecentOnly = false,
    quickViewCounts,
    knnBusy,
    clusteringBusy,
    onSelectMsc,
    onSelectCluster,
    onSelectTag,
    onSelectRoot,
    onSelectCollection,
    onSelectQuickView,
    onCreateCollection,
    onRenameCollection,
    onDeleteCollection,
    onReorderCollections,
    onConfigureCollectionBibSync,
    onSyncCollectionBibNow,
    onOpenCollectionGraph,
    onOpenCatalogGraph,
    onSaveCurrentView,
    onApplySavedSearch,
    onDeleteSavedSearch,
    onClearAllFilters,
    onRunKnnProposals,
    onRunClustering,
    onRenameCluster,
  }: Props = $props();

  const SECTIONS_STORAGE_KEY = 'papero.sidebar.sections.v1';

  interface SectionOpenState {
    collections: boolean;
    saved: boolean;
    msc: boolean;
    clusters: boolean;
    tags: boolean;
    folders: boolean;
  }

  const DEFAULT_SECTIONS: SectionOpenState = {
    collections: true,
    saved: true,
    msc: true,
    clusters: true,
    tags: true,
    folders: true,
  };

  function loadSectionState(): SectionOpenState {
    try {
      const raw = localStorage.getItem(SECTIONS_STORAGE_KEY);
      if (!raw) return { ...DEFAULT_SECTIONS };
      const parsed = JSON.parse(raw);
      if (!parsed || typeof parsed !== 'object') return { ...DEFAULT_SECTIONS };
      return {
        collections: typeof parsed.collections === 'boolean' ? parsed.collections : true,
        saved: typeof parsed.saved === 'boolean' ? parsed.saved : true,
        msc: typeof parsed.msc === 'boolean' ? parsed.msc : true,
        clusters: typeof parsed.clusters === 'boolean' ? parsed.clusters : true,
        tags: typeof parsed.tags === 'boolean' ? parsed.tags : true,
        folders: typeof parsed.folders === 'boolean' ? parsed.folders : true,
      };
    } catch {
      return { ...DEFAULT_SECTIONS };
    }
  }

  let expandedMsc = $state<Record<string, boolean>>({});
  let showAllMsc = $state(false);
  let editingClusterId = $state<number | null>(null);
  let editingClusterLabel = $state('');

  // Persisted collapsible sections
  let secOpen = $state<SectionOpenState>(loadSectionState());

  $effect(() => {
    try {
      localStorage.setItem(SECTIONS_STORAGE_KEY, JSON.stringify(secOpen));
    } catch {
      // Ignore private-mode / quota storage errors
    }
  });

  // Collection create/rename state
  let addingCollection = $state(false);
  let newCollectionName = $state('');
  let editingCollectionId = $state<number | null>(null);
  let editingCollectionName = $state('');

  // Collection floating context menu state
  let colMenu = $state<{
    col: CollectionView;
    idx: number;
    x: number;
    y: number;
  } | null>(null);

  // Saved search creation state
  let addingSavedView = $state(false);
  let newSavedViewName = $state('');

  let hasAnyFilter = $derived(
    activeMscPrefix !== null ||
      activeClusterId !== null ||
      activeTag !== null ||
      activeRootId !== null ||
      activeCollectionId !== null ||
      Boolean(activeReadingStatus) ||
      Boolean(activeStarredOnly) ||
      Boolean(activeRecentOnly)
  );

  let visibleMscNodes = $derived(
    showAllMsc ? mscTree : mscTree.filter((n) => n.total_count > 0 || n.code === activeMscPrefix)
  );

  function openCollectionMenu(e: MouseEvent, col: CollectionView, idx: number, fromButton = false) {
    e.preventDefault();
    e.stopPropagation();
    if (fromButton && colMenu?.col.id === col.id) {
      colMenu = null;
      return;
    }
    const menuW = 212;
    const menuH = 260;
    let x = e.clientX;
    let y = e.clientY;
    if (fromButton && e.currentTarget instanceof HTMLElement) {
      const rect = e.currentTarget.getBoundingClientRect();
      x = rect.right - menuW;
      y = rect.bottom + 4;
    }
    const clampedX = Math.max(8, Math.min(window.innerWidth - menuW - 8, x));
    const clampedY = Math.max(8, Math.min(window.innerHeight - menuH - 8, y));
    colMenu = { col, idx, x: clampedX, y: clampedY };
  }

  function closeCollectionMenu() {
    if (colMenu) colMenu = null;
  }

  function runCollectionMenuAction(fn: (col: CollectionView, idx: number) => void) {
    const snap = colMenu;
    colMenu = null;
    if (!snap) return;
    fn(snap.col, snap.idx);
  }

  function focusOnMount(node: HTMLInputElement) {
    queueMicrotask(() => {
      node.focus();
      node.select();
    });
  }

  function toggleMscExpand(code: string) {
    expandedMsc = { ...expandedMsc, [code]: !expandedMsc[code] };
  }

  function startRename(cluster: TopicClusterView) {
    editingClusterId = cluster.id;
    editingClusterLabel = cluster.label;
  }

  async function commitRename(clusterId: number) {
    const trimmed = editingClusterLabel.trim();
    if (!trimmed) {
      editingClusterId = null;
      return;
    }
    await onRenameCluster(clusterId, trimmed);
    editingClusterId = null;
  }

  async function submitNewCollection(e: Event) {
    e.preventDefault();
    const trimmed = newCollectionName.trim();
    if (!trimmed || !onCreateCollection) return;
    await onCreateCollection(trimmed);
    newCollectionName = '';
    addingCollection = false;
  }

  async function commitRenameCollection(collectionId: number) {
    const trimmed = editingCollectionName.trim();
    if (!trimmed || !onRenameCollection) {
      editingCollectionId = null;
      return;
    }
    await onRenameCollection(collectionId, trimmed);
    editingCollectionId = null;
  }

  async function moveCollection(idx: number, delta: number) {
    if (!onReorderCollections) return;
    const target = idx + delta;
    if (target < 0 || target >= collections.length) return;
    const ids = collections.map((c) => c.id);
    const [moved] = ids.splice(idx, 1);
    ids.splice(target, 0, moved);
    await onReorderCollections(ids);
  }

  async function submitNewSavedView(e: Event) {
    e.preventDefault();
    const trimmed = newSavedViewName.trim();
    if (!trimmed || !onSaveCurrentView) return;
    await onSaveCurrentView(trimmed);
    newSavedViewName = '';
    addingSavedView = false;
  }
</script>

<svelte:window
  onclick={closeCollectionMenu}
  onkeydown={(e) => {
    if (e.key === 'Escape') closeCollectionMenu();
  }}
/>

{#if collapsed}
  <aside
    class="sidebar-rail"
    aria-label={lang === 'en' ? 'Collapsed navigation sidebar' : 'Barra laterale navigazione chiusa'}
  >
    <button
      class="rail-btn"
      onclick={onToggleCollapse}
      title={lang === 'en'
        ? 'Expand MSC classifications, topic clusters & tags sidebar'
        : 'Espandi barra classificazioni MSC, gruppi e tag'}
      aria-label={lang === 'en' ? 'Expand sidebar' : 'Espandi barra'}
    >
      <Icon name="chevron-right" size={14} />
    </button>
    {#if hasAnyFilter}
      <button
        class="rail-clear"
        onclick={onClearAllFilters}
        title={lang === 'en' ? 'Clear active filters' : 'Rimuovi filtri attivi'}
        aria-label={lang === 'en' ? 'Clear active filters' : 'Rimuovi filtri attivi'}
      >
        <Icon name="x" size={13} />
      </button>
    {/if}
  </aside>
{:else}
  <aside class="sidebar" aria-label={tr(lang, 'taxonomy')}>
    <div class="sb-header">
      <span class="sb-title">{tr(lang, 'taxonomy')}</span>
      <div class="sb-header-actions">
        {#if hasAnyFilter}
          <button class="mini-btn clear" onclick={onClearAllFilters} title={tr(lang, 'btnClear')}>
            {tr(lang, 'btnClear')}
          </button>
        {/if}
        <button
          class="icon-btn"
          onclick={onToggleCollapse}
          title={lang === 'en' ? 'Collapse sidebar' : 'Comprimi barra'}
          aria-label={lang === 'en' ? 'Collapse sidebar' : 'Comprimi barra'}
        >
          <Icon name="chevron-left" size={14} />
        </button>
      </div>
    </div>

    <div class="sb-scroll" onscroll={closeCollectionMenu}>
      <!-- Viste rapide (Tutti / Recenti / In lettura / Preferiti) -->
      {#if onSelectQuickView}
        <section class="sb-section">
          <div class="sec-head">
            <span class="sec-title">{tr(lang, 'quickViewsSection')}</span>
            <div class="sec-actions">
              {#if onOpenCatalogGraph && (quickViewCounts?.all ?? 0) > 0}
                <button
                  type="button"
                  class="sb-icon-btn"
                  title={lang === 'en'
                    ? 'Generate full-catalog citation graph'
                    : 'Genera grafo citazioni di tutto il catalogo'}
                  aria-label={lang === 'en' ? 'Catalog citation graph' : 'Grafo citazioni catalogo'}
                  onclick={onOpenCatalogGraph}
                >
                  <Icon name="graph" size={13} />
                </button>
              {/if}
              {#if onSaveCurrentView}
                <button
                  type="button"
                  class="sb-icon-btn"
                  title={tr(lang, 'saveCurrentViewTip')}
                  aria-label={tr(lang, 'saveCurrentViewTip')}
                  onclick={() => (addingSavedView = !addingSavedView)}
                >
                  <Icon name="plus" size={13} />
                </button>
              {/if}
            </div>
          </div>
          <div class="quick-grid">
            <button
              type="button"
              class="qv-pill"
              class:selected={!activeRecentOnly && !activeReadingStatus && !activeStarredOnly && !activeCollectionId}
              onclick={() => onSelectQuickView('all')}
            >
              <span class="qv-label">{tr(lang, 'viewAll')}</span>
              {#if quickViewCounts !== undefined}
                <span class="qv-cnt">{quickViewCounts.all}</span>
              {/if}
            </button>
            <button
              type="button"
              class="qv-pill"
              class:selected={Boolean(activeRecentOnly)}
              onclick={() => onSelectQuickView('recent')}
            >
              <span class="qv-label">{tr(lang, 'viewRecent')}</span>
              {#if quickViewCounts !== undefined && quickViewCounts.recent > 0}
                <span class="qv-cnt">{quickViewCounts.recent}</span>
              {/if}
            </button>
            <button
              type="button"
              class="qv-pill"
              class:selected={activeReadingStatus === 'reading'}
              onclick={() => onSelectQuickView('reading')}
            >
              <span class="qv-label">{tr(lang, 'viewReading')}</span>
              {#if quickViewCounts !== undefined && quickViewCounts.reading > 0}
                <span class="qv-cnt">{quickViewCounts.reading}</span>
              {/if}
            </button>
            <button
              type="button"
              class="qv-pill"
              class:selected={Boolean(activeStarredOnly)}
              onclick={() => onSelectQuickView('starred')}
            >
              <span class="qv-label">
                <span class="qv-star"><Icon name="star-filled" size={11} /></span>
                {tr(lang, 'viewStarred')}
              </span>
              {#if quickViewCounts !== undefined && quickViewCounts.starred > 0}
                <span class="qv-cnt">{quickViewCounts.starred}</span>
              {/if}
            </button>
          </div>
          {#if addingSavedView}
            <form class="rename-row" onsubmit={submitNewSavedView}>
              <input
                type="text"
                placeholder={lang === 'en' ? 'View name…' : 'Nome vista rapida…'}
                bind:value={newSavedViewName}
                onkeydown={(e) => e.key === 'Escape' && (addingSavedView = false)}
              />
              <button type="submit" class="mini-btn accent">OK</button>
            </form>
          {/if}
          {#if savedSearches.length > 0}
            <ul class="tree-list">
              {#each savedSearches as sv (sv.id)}
                <li>
                  <div class="tree-row">
                    <button
                      type="button"
                      class="row-label-btn"
                      title={sv.query_text || sv.name}
                      onclick={() => onApplySavedSearch?.(sv)}
                    >
                      <span class="sv-badge">
                        <Icon name={sv.search_mode === 'content' ? 'search' : 'database'} size={12} />
                      </span>
                      <span class="row-text">{sv.name}</span>
                    </button>
                    {#if onDeleteSavedSearch}
                      <button
                        type="button"
                        class="edit-btn"
                        title={lang === 'en' ? 'Delete saved view' : 'Elimina vista salvata'}
                        aria-label={lang === 'en' ? 'Delete saved view' : 'Elimina vista salvata'}
                        onclick={() => onDeleteSavedSearch(sv.id)}
                      >
                        <Icon name="x" size={12} />
                      </button>
                    {/if}
                  </div>
                </li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}

      <!-- Collezioni (Progetti / Liste di lettura) -->
      {#if onSelectCollection}
        <section class="sb-section">
          <div class="sec-head">
            <button
              type="button"
              class="sec-toggle"
              onclick={() => (secOpen.collections = !secOpen.collections)}
            >
              <Icon name={secOpen.collections ? 'chevron-down' : 'chevron-right'} size={12} />
              <span class="sec-title">{tr(lang, 'collectionsSection')}</span>
            </button>
            {#if onCreateCollection}
              <button
                type="button"
                class="sb-icon-btn"
                title={tr(lang, 'newCollectionPlaceholder')}
                aria-label={tr(lang, 'newCollectionPlaceholder')}
                onclick={() => {
                  secOpen.collections = true;
                  addingCollection = !addingCollection;
                }}
              >
                <Icon name="plus" size={13} />
              </button>
            {/if}
          </div>
          {#if secOpen.collections}
            {#if addingCollection}
              <form class="rename-row" onsubmit={submitNewCollection}>
                <input
                  type="text"
                  placeholder={tr(lang, 'newCollectionPlaceholder')}
                  bind:value={newCollectionName}
                  onkeydown={(e) => e.key === 'Escape' && (addingCollection = false)}
                />
                <button type="submit" class="mini-btn accent">OK</button>
              </form>
            {/if}
            {#if collections.length === 0}
              <p class="empty-note">
                {lang === 'en' ? 'No collections yet.' : 'Nessuna collezione. Premi + per crearne una.'}
              </p>
            {:else}
              <ul class="tree-list">
                {#each collections as col, idx (col.id)}
                  {@const colSelected = activeCollectionId === col.id}
                  {@const menuOpenHere = colMenu?.col.id === col.id}
                  <li>
                    {#if editingCollectionId === col.id}
                      <form
                        class="rename-row"
                        onsubmit={(e) => {
                          e.preventDefault();
                          void commitRenameCollection(col.id);
                        }}
                      >
                        <input
                          type="text"
                          use:focusOnMount
                          bind:value={editingCollectionName}
                          onkeydown={(e) => e.key === 'Escape' && (editingCollectionId = null)}
                        />
                        <button type="submit" class="mini-btn accent">OK</button>
                      </form>
                    {:else}
                      <div class="tree-row col-row" class:selected={colSelected} class:menu-open={menuOpenHere}>
                        <button
                          type="button"
                          class="row-label-btn"
                          onclick={() => onSelectCollection(colSelected ? null : col.id)}
                          oncontextmenu={(e) => openCollectionMenu(e, col, idx, false)}
                          title={col.bib_sync_enabled && col.bib_sync_path
                            ? `${col.name} · Auto-Sync .bib: ${col.bib_sync_path}`
                            : col.name}
                        >
                          <span class="row-text">{col.name}</span>
                        </button>
                        {#if col.bib_sync_enabled && col.bib_sync_path}
                          <button
                            type="button"
                            class="col-bib-badge"
                            title={lang === 'en'
                              ? `Auto-synced .bib: ${col.bib_sync_path} (click to sync now)`
                              : `.bib sincronizzato: ${col.bib_sync_path} (clic per sincronizzare ora)`}
                            onclick={(e) => {
                              e.stopPropagation();
                              void onSyncCollectionBibNow?.(col);
                            }}
                          >
                            .bib
                          </button>
                        {/if}
                        <span class="cnt confirmed">{col.document_count}</span>
                        <button
                          type="button"
                          class="col-more-btn"
                          class:active={menuOpenHere}
                          aria-haspopup="menu"
                          aria-expanded={menuOpenHere}
                          aria-label={lang === 'en'
                            ? `Collection actions for ${col.name}`
                            : `Azioni per collezione ${col.name}`}
                          title={lang === 'en' ? 'Collection options' : 'Opzioni collezione'}
                          onclick={(e) => openCollectionMenu(e, col, idx, true)}
                        >
                          <Icon name="more-horizontal" size={14} />
                        </button>
                      </div>
                    {/if}
                  </li>
                {/each}
              </ul>
            {/if}
          {/if}
        </section>
      {/if}

      <!-- MSC2020 -->
      <section class="sb-section">
        <div class="sec-head">
          <button type="button" class="sec-toggle" onclick={() => (secOpen.msc = !secOpen.msc)}>
            <Icon name={secOpen.msc ? 'chevron-down' : 'chevron-right'} size={12} />
            <span class="sec-title" title={tr(lang, 'mscSection')}>{tr(lang, 'mscSection')}</span>
          </button>
          <div class="sec-actions">
            <button
              class="sb-icon-btn"
              class:active={showAllMsc}
              onclick={() => (showAllMsc = !showAllMsc)}
              title={showAllMsc
                ? lang === 'en'
                  ? 'Show only populated MSC classes'
                  : 'Mostra solo classi MSC popolate'
                : lang === 'en'
                  ? 'Show all 63 MSC2020 top-level classes'
                  : 'Mostra tutte le 63 sezioni MSC2020'}
              aria-label={showAllMsc ? tr(lang, 'showPopulatedMsc') : tr(lang, 'showAllMsc')}
            >
              <Icon name="eye" size={13} />
            </button>
            <button
              class="sb-icon-btn accent"
              disabled={knnBusy}
              onclick={() => onRunKnnProposals()}
              title={lang === 'en'
                ? 'Propose MSC codes via k-NN on local embeddings'
                : 'Proponi codici MSC tramite k-NN sugli embeddings locali'}
              aria-label={tr(lang, 'proposeKnn')}
            >
              <Icon name="sparkles" size={13} />
            </button>
          </div>
        </div>

        {#if secOpen.msc}
          {#if visibleMscNodes.length === 0}
            <p class="empty-note">
              {lang === 'en'
                ? 'No MSC classes assigned yet. Click the eye icon to browse all 63 classes or edit metadata.'
                : 'Nessuna classe MSC assegnata. Clicca sull’occhio per sfogliarle tutte o modifica i metadati.'}
            </p>
          {:else}
            <ul class="tree-list">
              {#each visibleMscNodes as node (node.code)}
                {@const isSelected = activeMscPrefix === node.code}
                {@const hasKids = node.children.length > 0}
                {@const isOpen = !!expandedMsc[node.code]}
                <li>
                  <div class="tree-row" class:selected={isSelected}>
                    {#if hasKids}
                      <button
                        class="twist-btn"
                        onclick={() => toggleMscExpand(node.code)}
                        aria-label={isOpen
                          ? lang === 'en'
                            ? 'Collapse subclasses'
                            : 'Comprimi sottoclassi'
                          : lang === 'en'
                            ? 'Expand subclasses'
                            : 'Espandi sottoclassi'}
                      >
                        <Icon name={isOpen ? 'chevron-down' : 'chevron-right'} size={11} />
                      </button>
                    {:else}
                      <span class="twist-spacer"></span>
                    {/if}
                    <button
                      class="row-label-btn"
                      onclick={() => onSelectMsc(isSelected ? null : node.code)}
                      title="{node.code} — {node.title}"
                    >
                      <span class="msc-code">{node.code}</span>
                      <span class="row-text">{node.title}</span>
                    </button>
                    <span class="counts">
                      {#if node.confirmed_count > 0}
                        <span class="cnt confirmed" title={lang === 'en' ? 'Confirmed' : 'Confermati'}>
                          {node.confirmed_count}
                        </span>
                      {/if}
                      {#if node.proposed_count > 0}
                        <span
                          class="cnt proposed"
                          title={lang === 'en' ? 'Proposed (pending review)' : 'Proposti da confermare'}
                        >
                          +{node.proposed_count}
                        </span>
                      {/if}
                    </span>
                  </div>

                  {#if hasKids && isOpen}
                    <ul class="tree-sublist">
                      {#each node.children as child (child.code)}
                        {@const childSelected = activeMscPrefix === child.code}
                        <li>
                          <div class="tree-row child" class:selected={childSelected}>
                            <button
                              class="row-label-btn"
                              onclick={() => onSelectMsc(childSelected ? null : child.code)}
                              title={child.code}
                            >
                              <span class="msc-code leaf">{child.code}</span>
                            </button>
                            <span class="counts">
                              {#if child.confirmed_count > 0}
                                <span class="cnt confirmed">{child.confirmed_count}</span>
                              {/if}
                              {#if child.proposed_count > 0}
                                <span class="cnt proposed">+{child.proposed_count}</span>
                              {/if}
                            </span>
                          </div>
                        </li>
                      {/each}
                    </ul>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
        {/if}
      </section>

      <!-- Gruppi Tematici (Clustering) -->
      <section class="sb-section">
        <div class="sec-head">
          <button type="button" class="sec-toggle" onclick={() => (secOpen.clusters = !secOpen.clusters)}>
            <Icon name={secOpen.clusters ? 'chevron-down' : 'chevron-right'} size={12} />
            <span class="sec-title" title={tr(lang, 'clustersSection')}>{tr(lang, 'clustersSection')}</span>
          </button>
          <button
            class="sb-icon-btn accent"
            disabled={clusteringBusy}
            onclick={() => onRunClustering()}
            title={lang === 'en'
              ? 'Compute topic clusters (spherical k-means + c-TF-IDF) on local embeddings'
              : 'Calcola cluster tematici (k-means sferico + c-TF-IDF) sugli embeddings locali'}
            aria-label={tr(lang, 'clusterize')}
          >
            <Icon name="cluster" size={13} />
          </button>
        </div>

        {#if secOpen.clusters}
          {#if clusters.length === 0}
            <p class="empty-note">
              {lang === 'en'
                ? 'No topic clusters yet. Index semantic embeddings and click Cluster.'
                : 'Nessun gruppo generato. Indicizza gli embeddings e premi Clusterizza.'}
            </p>
          {:else}
            <ul class="cluster-list">
              {#each clusters as cl (cl.id)}
                {@const clSelected = activeClusterId === cl.id}
                <li class="cluster-item" class:selected={clSelected}>
                  {#if editingClusterId === cl.id}
                    <form
                      class="rename-row"
                      onsubmit={(e) => {
                        e.preventDefault();
                        commitRename(cl.id);
                      }}
                    >
                      <input
                        type="text"
                        use:focusOnMount
                        bind:value={editingClusterLabel}
                        onkeydown={(e) => {
                          if (e.key === 'Escape') editingClusterId = null;
                        }}
                      />
                      <button type="submit" class="mini-btn accent">OK</button>
                    </form>
                  {:else}
                    <div class="cluster-top">
                      <button
                        class="cluster-btn"
                        onclick={() => onSelectCluster(clSelected ? null : cl.id)}
                        title={cl.keywords.join(', ')}
                      >
                        <span class="cl-label">
                          {#if cl.is_label_locked}
                            <span class="cl-lock"><Icon name="lock" size={11} /></span>
                          {/if}
                          {cl.label}
                        </span>
                        <span class="cnt confirmed">{cl.document_count}</span>
                      </button>
                      <button
                        class="edit-btn cluster-edit"
                        onclick={() => startRename(cl)}
                        title={lang === 'en' ? 'Rename & lock cluster label' : 'Rinomina e blocca etichetta'}
                        aria-label={lang === 'en' ? 'Rename & lock cluster label' : 'Rinomina e blocca etichetta'}
                      >
                        <Icon name="edit" size={12} />
                      </button>
                    </div>
                    {#if cl.keywords.length > 0}
                      <div class="kw-row">{cl.keywords.slice(0, 4).join(' · ')}</div>
                    {/if}
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
        {/if}
      </section>

      <!-- Tag liberi -->
      <section class="sb-section">
        <div class="sec-head">
          <button type="button" class="sec-toggle" onclick={() => (secOpen.tags = !secOpen.tags)}>
            <Icon name={secOpen.tags ? 'chevron-down' : 'chevron-right'} size={12} />
            <span class="sec-title">{tr(lang, 'tagsSection')}</span>
          </button>
        </div>
        {#if secOpen.tags}
          {#if tags.length === 0}
            <p class="empty-note">{lang === 'en' ? 'No tags assigned yet.' : 'Nessun tag assegnato.'}</p>
          {:else}
            <div class="tag-cloud">
              {#each tags as tg (tg.id)}
                {@const tgSelected = activeTag === tg.name}
                <button
                  class="tag-pill"
                  class:selected={tgSelected}
                  onclick={() => onSelectTag(tgSelected ? null : tg.name)}
                >
                  <span>#{tg.name}</span>
                  <span class="tag-cnt">{tg.document_count}</span>
                </button>
              {/each}
            </div>
          {/if}
        {/if}
      </section>

      <!-- Cartelle sorgente -->
      <section class="sb-section">
        <div class="sec-head">
          <button type="button" class="sec-toggle" onclick={() => (secOpen.folders = !secOpen.folders)}>
            <Icon name={secOpen.folders ? 'chevron-down' : 'chevron-right'} size={12} />
            <span class="sec-title">{tr(lang, 'foldersSection')}</span>
          </button>
        </div>
        {#if secOpen.folders}
          <ul class="tree-list">
            {#each roots as root (root.id)}
              {@const rtSelected = activeRootId === root.id}
              <li>
                <div class="tree-row" class:selected={rtSelected}>
                  <span class="dot" class:online={root.is_reachable}></span>
                  <button
                    class="row-label-btn"
                    onclick={() => onSelectRoot(rtSelected ? null : root.id)}
                    title={root.is_reachable
                      ? root.root_path
                      : `${root.root_path} — ${tr(lang, 'rootUnreachableBadge')}`}
                  >
                    <span class="row-text">{root.label}</span>
                  </button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    </div>
  </aside>
{/if}

{#if colMenu}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="col-ctx-menu"
    role="menu"
    tabindex="-1"
    style={`left:${colMenu.x}px; top:${colMenu.y}px;`}
    onclick={(e) => e.stopPropagation()}
  >
    {#if onOpenCollectionGraph && colMenu.col.document_count > 0}
      <button
        type="button"
        class="col-ctx-item"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((col) => {
            onOpenCollectionGraph(col);
          })}
      >
        <Icon name="graph" size={14} />
        <span>{lang === 'en' ? 'Citation graph' : 'Grafo citazioni'}</span>
      </button>
    {/if}
    {#if onSyncCollectionBibNow && colMenu.col.bib_sync_enabled && colMenu.col.bib_sync_path}
      <button
        type="button"
        class="col-ctx-item"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((col) => {
            void onSyncCollectionBibNow(col);
          })}
      >
        <Icon name="refresh" size={14} />
        <span>{lang === 'en' ? 'Sync .bib now' : 'Sincronizza .bib ora'}</span>
      </button>
    {/if}
    {#if onConfigureCollectionBibSync}
      <button
        type="button"
        class="col-ctx-item"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((col) => {
            void onConfigureCollectionBibSync(col);
          })}
      >
        <Icon name="braces" size={14} />
        <span>
          {colMenu.col.bib_sync_enabled
            ? lang === 'en'
              ? 'Edit / unlink .bib file…'
              : 'Gestisci file .bib…'
            : lang === 'en'
              ? 'Link .bib Auto-Sync…'
              : 'Collega file .bib…'}
        </span>
      </button>
    {/if}
    {#if (onReorderCollections && collections.length > 1) || onRenameCollection}
      <div class="col-ctx-sep" role="separator"></div>
    {/if}
    {#if onReorderCollections && colMenu.idx > 0}
      <button
        type="button"
        class="col-ctx-item"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((_col, idx) => {
            void moveCollection(idx, -1);
          })}
      >
        <Icon name="arrow-up" size={14} />
        <span>{lang === 'en' ? 'Move up' : 'Sposta su'}</span>
      </button>
    {/if}
    {#if onReorderCollections && colMenu.idx < collections.length - 1}
      <button
        type="button"
        class="col-ctx-item"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((_col, idx) => {
            void moveCollection(idx, 1);
          })}
      >
        <Icon name="arrow-down" size={14} />
        <span>{lang === 'en' ? 'Move down' : 'Sposta giù'}</span>
      </button>
    {/if}
    {#if onRenameCollection}
      <button
        type="button"
        class="col-ctx-item"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((col) => {
            editingCollectionId = col.id;
            editingCollectionName = col.name;
          })}
      >
        <Icon name="edit" size={14} />
        <span>{lang === 'en' ? 'Rename' : 'Rinomina'}</span>
      </button>
    {/if}
    {#if onDeleteCollection}
      <div class="col-ctx-sep" role="separator"></div>
      <button
        type="button"
        class="col-ctx-item danger"
        role="menuitem"
        onclick={() =>
          runCollectionMenuAction((col) => {
            void onDeleteCollection(col.id);
          })}
      >
        <Icon name="trash" size={14} />
        <span>{lang === 'en' ? 'Delete collection' : 'Elimina collezione'}</span>
      </button>
    {/if}
  </div>
{/if}

<style>
  .sidebar-rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 8px 3px;
    background: var(--bg-muted);
    border-right: 1px solid var(--border);
    width: 28px;
    height: 100%;
  }

  .rail-btn,
  .rail-clear {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 24px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    cursor: pointer;
    padding: 0;
  }

  .rail-clear {
    color: var(--danger);
    border-color: var(--danger-border);
    background: var(--danger-soft);
  }

  .sidebar {
    display: flex;
    flex-direction: column;
    background: var(--bg-panel);
    color: var(--text);
    border-right: 1px solid var(--border);
    height: 100%;
    overflow: hidden;
  }

  .sb-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 10px;
    background: var(--bg-muted);
    border-bottom: 1px solid var(--border);
  }

  .sb-title {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-muted);
  }

  .sb-header-actions {
    display: flex;
    align-items: center;
    gap: 5px;
  }

  .sb-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 6px 8px 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    contain: content;
  }

  .sb-section {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .sec-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
  }

  .sec-title {
    font-size: 11px;
    font-weight: 700;
    color: var(--text-muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sec-actions {
    display: flex;
    gap: 4px;
    flex-shrink: 0;
  }

  .sb-icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .sb-icon-btn:hover:not(:disabled) {
    color: var(--text);
    border-color: var(--accent);
  }

  .sb-icon-btn.active,
  .sb-icon-btn.accent {
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent);
  }

  .mini-btn {
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    border-radius: 5px;
    padding: 2px 6px;
    font-size: 10.5px;
    font-weight: 600;
    cursor: pointer;
  }

  .mini-btn:hover:not(:disabled) {
    background: var(--bg-muted);
  }

  .mini-btn.accent {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
  }

  .mini-btn.clear {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger);
  }

  .mini-btn:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text-muted);
    border-radius: 5px;
    width: 22px;
    height: 22px;
    padding: 0;
    cursor: pointer;
  }

  .icon-btn:hover {
    color: var(--text);
    border-color: var(--accent);
  }

  .empty-note {
    margin: 2px 0;
    font-size: 11px;
    color: var(--text-muted);
    line-height: 1.35;
  }

  .tree-list,
  .tree-sublist,
  .cluster-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .tree-sublist {
    padding-left: 16px;
    margin-top: 2px;
  }

  .tree-row {
    display: flex;
    align-items: center;
    gap: 4px;
    border-radius: 6px;
    padding: 3px 5px;
    font-size: 12px;
  }

  .tree-row:hover,
  .tree-row.menu-open {
    background: var(--bg-muted);
  }

  .tree-row.selected {
    background: var(--accent-soft);
  }

  .twist-btn,
  .twist-spacer {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    height: 16px;
    flex-shrink: 0;
    border: none;
    background: transparent;
    padding: 0;
    cursor: pointer;
    color: var(--text-muted);
  }

  .row-label-btn {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    padding: 0;
    display: flex;
    align-items: center;
    gap: 5px;
    text-align: left;
    cursor: pointer;
    color: var(--text);
  }

  .msc-code {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 11px;
    font-weight: 700;
    color: var(--accent);
    flex-shrink: 0;
  }

  .msc-code.leaf {
    color: var(--accent);
    opacity: 0.88;
  }

  .row-text {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 11.5px;
  }

  .counts {
    display: flex;
    gap: 3px;
    flex-shrink: 0;
  }

  .cnt {
    font-size: 10px;
    font-weight: 700;
    padding: 0 5px;
    border-radius: 999px;
    font-variant-numeric: tabular-nums;
  }

  .cnt.confirmed {
    background: var(--bg-muted);
    color: var(--text-muted);
  }

  .tree-row.selected .cnt.confirmed,
  .cluster-item.selected .cnt.confirmed {
    background: var(--bg-panel);
    color: var(--accent);
  }

  .cnt.proposed {
    background: var(--warn-soft);
    color: var(--warn-text);
    border: 1px dashed var(--warn-border);
  }

  /* Lighter, refined Thematic Cluster rows (no heavy boxes) */
  .cluster-item {
    border: 1px solid transparent;
    border-left: 2px solid var(--border-subtle);
    border-radius: 6px;
    background: transparent;
    padding: 4px 6px 4px 7px;
    transition: background 0.12s, border-color 0.12s;
  }

  .cluster-item:hover {
    background: var(--bg-muted);
    border-left-color: var(--border);
  }

  .cluster-item.selected {
    background: var(--accent-soft);
    border-color: var(--accent-border);
    border-left: 2px solid var(--accent);
  }

  .cluster-top {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .cluster-btn {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    padding: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    text-align: left;
    cursor: pointer;
  }

  .cl-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .cl-lock {
    display: inline-flex;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .edit-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    background: transparent;
    cursor: pointer;
    color: var(--text-muted);
    padding: 2px;
    border-radius: 4px;
    flex-shrink: 0;
  }

  .edit-btn:hover {
    color: var(--text);
    background: var(--bg-muted);
  }

  .cluster-edit {
    opacity: 0;
    transition: opacity 0.12s;
  }

  .cluster-item:hover .cluster-edit,
  .cluster-item.selected .cluster-edit,
  .cluster-edit:focus-visible {
    opacity: 1;
  }

  .kw-row {
    font-size: 10px;
    color: var(--text-muted);
    margin-top: 2px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .rename-row {
    display: flex;
    gap: 4px;
  }

  .rename-row input {
    flex: 1;
    min-width: 0;
    border: 1px solid var(--accent);
    background: var(--bg-panel);
    color: var(--text);
    border-radius: 4px;
    padding: 2px 5px;
    font-size: 11.5px;
  }

  .tag-cloud {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .tag-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 11px;
    cursor: pointer;
  }

  .tag-pill:hover {
    border-color: var(--accent);
  }

  .tag-pill.selected {
    background: var(--accent-solid);
    color: var(--accent-fg);
    border-color: transparent;
  }

  .tag-cnt {
    opacity: 0.75;
    font-size: 10px;
    font-variant-numeric: tabular-nums;
  }

  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-muted);
    flex-shrink: 0;
  }

  .dot.online {
    background: var(--success);
  }

  .sec-toggle {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: none;
    background: transparent;
    padding: 0;
    cursor: pointer;
    color: var(--text-muted);
    min-width: 0;
  }

  .sec-toggle:hover {
    color: var(--text);
  }

  .quick-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
  }

  .qv-pill {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    border: 1px solid var(--border-subtle);
    background: var(--bg);
    color: var(--text);
    border-radius: 6px;
    padding: 4px 7px;
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
    text-align: left;
    min-width: 0;
  }

  .qv-pill:hover {
    background: var(--bg-muted);
    border-color: var(--border);
  }

  .qv-pill.selected {
    background: var(--accent-soft);
    border-color: var(--accent-border);
    color: var(--accent);
    font-weight: 600;
  }

  .qv-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .qv-star {
    display: inline-flex;
    color: var(--amber);
    flex-shrink: 0;
  }

  .qv-cnt {
    font-size: 10px;
    font-weight: 600;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
  }

  .qv-pill.selected .qv-cnt {
    color: var(--accent);
  }

  .sv-badge {
    display: inline-flex;
    align-items: center;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .col-more-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
    opacity: 0;
    flex-shrink: 0;
    transition: opacity 0.12s, background 0.12s, color 0.12s;
  }

  .col-row:hover .col-more-btn,
  .col-row.selected .col-more-btn,
  .col-row.menu-open .col-more-btn,
  .col-more-btn:focus-visible {
    opacity: 1;
  }

  .col-more-btn:hover,
  .col-more-btn.active {
    background: var(--bg-panel);
    color: var(--text);
  }

  .col-bib-badge {
    border: 1px solid var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent);
    border-radius: 4px;
    padding: 0 4px;
    font-size: 9.5px;
    font-weight: 700;
    line-height: 1.4;
    cursor: pointer;
    flex-shrink: 0;
  }

  /* Floating context menu for collection options */
  .col-ctx-menu {
    position: fixed;
    z-index: 1000;
    min-width: 196px;
    padding: 4px;
    border-radius: 8px;
    background: var(--surface-elevated);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .col-ctx-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 9px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text);
    font-size: 12px;
    font-weight: 500;
    text-align: left;
    cursor: pointer;
  }

  .col-ctx-item:hover {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .col-ctx-item.danger {
    color: var(--danger);
  }

  .col-ctx-item.danger:hover {
    background: var(--danger-soft);
    color: var(--danger);
  }

  .col-ctx-sep {
    height: 1px;
    background: var(--border-subtle);
    margin: 3px 4px;
  }
</style>
