<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import { save as saveFileDialog } from '@tauri-apps/plugin-dialog';
  import { api } from '../api';
  import {
    buildStandaloneGraphSvg,
    computeCurvedEdgePath,
    renderSvgToPngBytes,
  } from '../citationGraphExport';
  import { tr, type Lang } from '../i18n';
  import Icon from './Icon.svelte';
  import type {
    CitationGraphEdge,
    CitationGraphLayoutMode,
    CitationGraphNode,
    CollectionCitationGraph,
    GraphLayoutYearTick,
  } from '../types';

  interface Props {
    lang?: Lang;
    /** `null` loads the citation graph across the entire catalog of books & papers. */
    collectionId: number | null;
    collectionName?: string;
    onClose: () => void;
    onOpenDocument: (fileId: number, documentId: number, split?: boolean) => void;
  }

  let {
    lang = 'it',
    collectionId,
    collectionName = '',
    onClose,
    onOpenDocument,
  }: Props = $props();

  const isCatalogMode = $derived(collectionId === null);

  interface LayoutNode extends CitationGraphNode {
    x: number;
    y: number;
    r: number;
    shortLabel: string;
  }

  const PAD_TOP = 68;
  const PAD_BOT = 78;

  let canvasW = $state(960);
  let canvasH = $state(540);

  let loading = $state(true);
  let layoutBusy = $state(false);
  let exportBusy = $state(false);
  let exportNotice = $state<string | null>(null);
  let errorMsg = $state<string | null>(null);

  let includeNeighbors = $state(false);
  let includeIsolated = $state(false);
  let workFilter = $state<'all' | 'paper' | 'book'>('all');
  let mscFilter = $state('');
  let tagFilter = $state('');
  let yearFrom = $state('');
  let yearTo = $state('');
  let layoutMode = $state<CitationGraphLayoutMode>('chronological');
  // Generous default spacing in full-catalog mode so large graphs stay airy & readable
  let spacing = $state<number>(untrack(() => (collectionId === null ? 1.5 : 1.2)));

  let graph = $state<CollectionCitationGraph | null>(null);
  let layoutNodes = $state<LayoutNode[]>([]);
  let yearTicks = $state<GraphLayoutYearTick[]>([]);
  let selectedId = $state<number | null>(null);
  let hoveredId = $state<number | null>(null);
  let searchFilter = $state('');

  // Pan & zoom state (SVG viewBox transform)
  let scale = $state(1);
  let panX = $state(0);
  let panY = $state(0);

  let svgEl = $state<SVGSVGElement | null>(null);
  let draggingNodeId = $state<number | null>(null);
  let dragMoved = false;
  let dragStartClient = { x: 0, y: 0 };
  let dragStartPos = { x: 0, y: 0 };
  let panning = false;
  let panStartClient = { x: 0, y: 0 };
  let panStartOffset = { x: 0, y: 0 };

  function shortAuthorYear(node: CitationGraphNode): string {
    const firstAuth = (node.authors_summary || '').split(';')[0]?.trim() || '';
    const surname = firstAuth.includes(',')
      ? firstAuth.split(',')[0].trim()
      : firstAuth.split(/\s+/).slice(-1)[0] || '';
    const base = surname || node.title.split(/\s+/).slice(0, 2).join(' ');
    const clipped = base.length > 16 ? `${base.slice(0, 15)}…` : base;
    return node.year ? `${clipped} '${String(node.year).slice(-2)}` : clipped;
  }

  // Distinct MSC 2-digit prefixes & tags present in the loaded graph (sorted by frequency)
  const mscOptions = $derived.by(() => {
    if (!graph) return [] as Array<{ code: string; count: number }>;
    const counts = new Map<string, number>();
    for (const n of graph.nodes) {
      const prefix = n.msc_primary?.trim().slice(0, 2).toUpperCase();
      if (prefix && /^\d{2}$/.test(prefix)) {
        counts.set(prefix, (counts.get(prefix) ?? 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .map(([code, count]) => ({ code, count }))
      .sort((a, b) => b.count - a.count || a.code.localeCompare(b.code));
  });

  const tagOptions = $derived.by(() => {
    if (!graph) return [] as Array<{ name: string; count: number }>;
    const counts = new Map<string, number>();
    for (const n of graph.nodes) {
      for (const tg of n.tags ?? []) {
        if (tg) counts.set(tg, (counts.get(tg) ?? 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .map(([name, count]) => ({ name, count }))
      .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
  });

  const yearBounds = $derived.by(() => {
    if (!graph) return { min: null as number | null, max: null as number | null };
    let min: number | null = null;
    let max: number | null = null;
    for (const n of graph.nodes) {
      if (typeof n.year === 'number' && n.year >= 1600 && n.year <= 2100) {
        if (min === null || n.year < min) min = n.year;
        if (max === null || n.year > max) max = n.year;
      }
    }
    return { min, max };
  });

  const hasActiveFilters = $derived(
    workFilter !== 'all' ||
      mscFilter !== '' ||
      tagFilter !== '' ||
      yearFrom.trim() !== '' ||
      yearTo.trim() !== ''
  );

  function filterNodes(g: CollectionCitationGraph): {
    nodes: CitationGraphNode[];
    edges: CitationGraphEdge[];
  } {
    const parsedFrom = yearFrom.trim() ? Number(yearFrom.trim()) : null;
    const parsedTo = yearTo.trim() ? Number(yearTo.trim()) : null;
    const minYr = parsedFrom !== null && Number.isFinite(parsedFrom) ? parsedFrom : null;
    const maxYr = parsedTo !== null && Number.isFinite(parsedTo) ? parsedTo : null;

    const filteredNodes = g.nodes.filter((n) => {
      if (workFilter === 'book' && n.work_type !== 'book') return false;
      if (workFilter === 'paper' && n.work_type === 'book') return false;
      if (mscFilter) {
        const pref = n.msc_primary?.trim().slice(0, 2).toUpperCase() ?? '';
        if (pref !== mscFilter) return false;
      }
      if (tagFilter) {
        if (!(n.tags ?? []).includes(tagFilter)) return false;
      }
      if (minYr !== null && (n.year === null || n.year < minYr)) return false;
      if (maxYr !== null && (n.year === null || n.year > maxYr)) return false;
      return true;
    });
    const kept = new Set(filteredNodes.map((n) => n.document_id));
    const filteredEdges = g.edges.filter(
      (e) => kept.has(e.source_doc_id) && kept.has(e.target_doc_id)
    );
    return { nodes: filteredNodes, edges: filteredEdges };
  }

  let layoutReqSeq = 0;
  async function recomputeLayout() {
    if (!graph) return;
    const seq = ++layoutReqSeq;
    const { nodes: filteredNodes, edges: filteredEdges } = filterNodes(graph);
    if (filteredNodes.length === 0) {
      layoutNodes = [];
      yearTicks = [];
      canvasW = 960;
      canvasH = 540;
      selectedId = null;
      layoutBusy = false;
      return;
    }

    layoutBusy = true;
    try {
      const res = await api.computeCitationGraphLayout(
        filteredNodes.map((n) => ({
          document_id: n.document_id,
          year: n.year,
          in_degree: n.in_degree,
          out_degree: n.out_degree,
        })),
        filteredEdges.map((e) => ({
          source_doc_id: e.source_doc_id,
          target_doc_id: e.target_doc_id,
        })),
        layoutMode,
        spacing
      );
      if (seq !== layoutReqSeq) return;
      const posById = new Map(res.nodes.map((p) => [p.document_id, p]));
      const nextLayout: LayoutNode[] = filteredNodes.map((n) => {
        const pos = posById.get(n.document_id);
        return {
          ...n,
          x: pos?.x ?? 480,
          y: pos?.y ?? 270,
          r: pos?.r ?? 10,
          shortLabel: shortAuthorYear(n),
        };
      });
      canvasW = res.width;
      canvasH = res.height;
      layoutNodes = nextLayout;
      yearTicks = res.year_ticks;
      if (selectedId !== null && !posById.has(selectedId)) {
        selectedId = null;
      }
      scale = 1;
      panX = 0;
      panY = 0;
    } catch (e) {
      if (seq === layoutReqSeq) {
        errorMsg = String(e);
      }
    } finally {
      if (seq === layoutReqSeq) {
        layoutBusy = false;
      }
    }
  }

  function clearFilters() {
    workFilter = 'all';
    mscFilter = '';
    tagFilter = '';
    yearFrom = '';
    yearTo = '';
    void recomputeLayout();
  }

  let graphReqSeq = 0;
  async function loadGraph() {
    const seq = ++graphReqSeq;
    loading = true;
    errorMsg = null;
    try {
      const res =
        collectionId !== null
          ? await api.getCollectionCitationGraph(collectionId, includeNeighbors)
          : await api.getCatalogCitationGraph(includeIsolated, 600);
      if (seq !== graphReqSeq) return;
      graph = res;
      selectedId = null;
      await recomputeLayout();
    } catch (e) {
      if (seq === graphReqSeq) {
        errorMsg = String(e);
      }
    } finally {
      if (seq === graphReqSeq) {
        loading = false;
      }
    }
  }

  let exportNoticeTimer: ReturnType<typeof setTimeout> | null = null;
  onDestroy(() => {
    if (exportNoticeTimer) {
      clearTimeout(exportNoticeTimer);
      exportNoticeTimer = null;
    }
  });

  onMount(() => {
    void loadGraph();
  });

  const nodeMap = $derived.by(() => {
    const m = new Map<number, LayoutNode>();
    for (const n of layoutNodes) m.set(n.document_id, n);
    return m;
  });

  const visibleEdges = $derived.by(() => {
    if (!graph) return [] as CitationGraphEdge[];
    return graph.edges.filter(
      (e) => nodeMap.has(e.source_doc_id) && nodeMap.has(e.target_doc_id)
    );
  });

  const hasBooksInGraph = $derived(
    Boolean(graph?.nodes.some((n) => n.work_type === 'book'))
  );

  const activeFocusId = $derived(hoveredId ?? selectedId);

  const neighborSets = $derived.by(() => {
    const cites = new Set<number>();
    const citedBy = new Set<number>();
    const focus = activeFocusId;
    if (focus !== null) {
      for (const e of visibleEdges) {
        if (e.source_doc_id === focus) cites.add(e.target_doc_id);
        if (e.target_doc_id === focus) citedBy.add(e.source_doc_id);
      }
    }
    return { cites, citedBy };
  });

  const matchedSearchIds = $derived.by(() => {
    const q = searchFilter.trim().toLowerCase();
    if (!q) return null;
    const set = new Set<number>();
    for (const n of layoutNodes) {
      const hay =
        `${n.title} ${n.authors_summary} ${n.year ?? ''} ${n.msc_primary ?? ''} ${(n.tags ?? []).join(' ')}`.toLowerCase();
      if (hay.includes(q)) set.add(n.document_id);
    }
    return set;
  });

  const selectedNode = $derived(selectedId !== null ? nodeMap.get(selectedId) ?? null : null);

  function edgePath(e: CitationGraphEdge): string | null {
    const s = nodeMap.get(e.source_doc_id);
    const t = nodeMap.get(e.target_doc_id);
    if (!s || !t) return null;
    return computeCurvedEdgePath(s, t);
  }

  function clientToSvg(clientX: number, clientY: number): { x: number; y: number } {
    if (!svgEl) return { x: 0, y: 0 };
    const rect = svgEl.getBoundingClientRect();
    const vbW = canvasW / scale;
    const vbH = canvasH / scale;
    const rx = (clientX - rect.left) / Math.max(1, rect.width);
    const ry = (clientY - rect.top) / Math.max(1, rect.height);
    return { x: panX + rx * vbW, y: panY + ry * vbH };
  }

  function startNodeDrag(e: PointerEvent, node: LayoutNode) {
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    draggingNodeId = node.document_id;
    dragMoved = false;
    dragStartClient = { x: e.clientX, y: e.clientY };
    dragStartPos = { x: node.x, y: node.y };
  }

  function onSvgPointerDown(e: PointerEvent) {
    if (draggingNodeId !== null) return;
    panning = true;
    panStartClient = { x: e.clientX, y: e.clientY };
    panStartOffset = { x: panX, y: panY };
  }

  function onSvgPointerMove(e: PointerEvent) {
    if (draggingNodeId !== null) {
      const dist = Math.hypot(e.clientX - dragStartClient.x, e.clientY - dragStartClient.y);
      if (dist > 4) dragMoved = true;
      if (dragMoved) {
        const startSvg = clientToSvg(dragStartClient.x, dragStartClient.y);
        const curSvg = clientToSvg(e.clientX, e.clientY);
        const nx = dragStartPos.x + (curSvg.x - startSvg.x);
        const ny = dragStartPos.y + (curSvg.y - startSvg.y);
        layoutNodes = layoutNodes.map((n) =>
          n.document_id === draggingNodeId ? { ...n, x: nx, y: ny } : n
        );
      }
      return;
    }
    if (panning && svgEl) {
      const rect = svgEl.getBoundingClientRect();
      const dxPx = e.clientX - panStartClient.x;
      const dyPx = e.clientY - panStartClient.y;
      panX = panStartOffset.x - (dxPx / Math.max(1, rect.width)) * (canvasW / scale);
      panY = panStartOffset.y - (dyPx / Math.max(1, rect.height)) * (canvasH / scale);
    }
  }

  function onSvgPointerUp() {
    draggingNodeId = null;
    panning = false;
  }

  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.14 : 1 / 1.14;
    const nextScale = Math.max(0.18, Math.min(5.0, scale * factor));
    const cursorBefore = clientToSvg(e.clientX, e.clientY);
    scale = nextScale;
    const cursorAfter = clientToSvg(e.clientX, e.clientY);
    panX += cursorBefore.x - cursorAfter.x;
    panY += cursorBefore.y - cursorAfter.y;
  }

  function resetView() {
    scale = 1;
    panX = 0;
    panY = 0;
  }

  function slugFilename(raw: string): string {
    return (
      raw
        .trim()
        .toLowerCase()
        .replace(/[^a-z0-9_-]+/g, '_')
        .replace(/^_+|_+$/g, '') || 'citation-graph'
    );
  }

  async function handleExport(format: 'svg' | 'png') {
    if (layoutNodes.length === 0 || exportBusy) return;
    exportBusy = true;
    exportNotice = null;
    try {
      const scopeLabel = isCatalogMode
        ? lang === 'en'
          ? 'Entire Catalog'
          : 'Intero Catalogo'
        : graph?.collection_name || collectionName || 'Collection';
      const defaultName = `papero-${slugFilename(scopeLabel)}.${format}`;
      const chosen = await saveFileDialog({
        defaultPath: defaultName,
        filters: [
          format === 'svg'
            ? { name: 'SVG Vector Image', extensions: ['svg'] }
            : { name: 'PNG Image', extensions: ['png'] },
        ],
      });
      if (!chosen) return;

      const svgText = buildStandaloneGraphSvg({
        title: `${lang === 'en' ? 'Citation Graph' : 'Grafo Citazioni'} · ${scopeLabel}`,
        width: canvasW,
        height: canvasH,
        nodes: layoutNodes,
        edges: visibleEdges,
        yearTicks,
      });

      const bytes =
        format === 'svg'
          ? new TextEncoder().encode(svgText)
          : await renderSvgToPngBytes(svgText, canvasW, canvasH);

      await api.exportCitationGraphFile(chosen, bytes);
      exportNotice =
        lang === 'en'
          ? `Exported ${format.toUpperCase()} (${Math.max(1, Math.round(bytes.byteLength / 1024))} KB)`
          : `Esportato ${format.toUpperCase()} (${Math.max(1, Math.round(bytes.byteLength / 1024))} KB)`;
      if (exportNoticeTimer) clearTimeout(exportNoticeTimer);
      exportNoticeTimer = setTimeout(() => {
        exportNoticeTimer = null;
        exportNotice = null;
      }, 3600);
    } catch (e) {
      errorMsg = String(e);
    } finally {
      exportBusy = false;
    }
  }

  function handleWindowKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    }
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div
  class="graph-backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={isCatalogMode
    ? lang === 'en'
      ? 'Full catalog citation graph'
      : 'Grafo citazioni intero catalogo'
    : lang === 'en'
      ? 'Collection citation graph'
      : 'Grafo citazioni collezione'}
>
  <div class="graph-modal">
    <div class="gm-header">
      <div class="gm-title-wrap">
        <h3>
          {lang === 'en' ? 'Citation Graph' : 'Grafo Citazioni'} ·
          <span>
            {#if isCatalogMode}
              {lang === 'en' ? 'Entire Catalog' : 'Intero Catalogo'}
            {:else}
              {graph?.collection_name || collectionName}
            {/if}
          </span>
        </h3>
        {#if graph && !loading}
          <span class="gm-stats">
            {layoutNodes.length}
            {#if isCatalogMode && graph.total_documents && graph.total_documents > layoutNodes.length}
              / {graph.total_documents}
            {/if}
            {lang === 'en' ? 'docs' : 'documenti'} · {visibleEdges.length}
            {lang === 'en' ? 'local citations' : 'citazioni locali'}
            {#if (graph.truncated_nodes ?? 0) > 0}
              · {lang === 'en'
                ? `+${graph.truncated_nodes} omitted`
                : `+${graph.truncated_nodes} omessi`}
            {/if}
          </span>
        {/if}
      </div>
      <div class="gm-controls">
        <input
          type="search"
          class="gm-search"
          placeholder={lang === 'en' ? 'Highlight author, title, MSC…' : 'Evidenzia autore, titolo, MSC…'}
          bind:value={searchFilter}
        />

        <!-- Layout mode: Chronological vs Abstract Spaced -->
        <div
          class="gm-seg"
          role="group"
          aria-label={lang === 'en' ? 'Graph layout mode' : 'Modalità disposizione grafo'}
        >
          <button
            type="button"
            class:active={layoutMode === 'chronological'}
            title={lang === 'en'
              ? 'Arrange horizontally by publication year'
              : 'Disponi orizzontalmente per anno di pubblicazione'}
            onclick={() => {
              if (layoutMode !== 'chronological') {
                layoutMode = 'chronological';
                void recomputeLayout();
              }
            }}
          >
            {lang === 'en' ? 'Timeline' : 'Per anno'}
          </button>
          <button
            type="button"
            class:active={layoutMode === 'abstract'}
            title={lang === 'en'
              ? 'Abstract force-directed graph ignoring year columns for generous spacing'
              : 'Grafo astratto ben spaziato senza vincolo per anno'}
            onclick={() => {
              if (layoutMode !== 'abstract') {
                layoutMode = 'abstract';
                void recomputeLayout();
              }
            }}
          >
            {lang === 'en' ? 'Abstract (Spaced)' : 'Astratto (spaziato)'}
          </button>
        </div>

        <!-- Spacing multiplier -->
        <div
          class="gm-seg"
          role="group"
          aria-label={lang === 'en' ? 'Node spacing' : 'Spaziatura nodi'}
        >
          {#each [
            { val: 1.0, label: '1×' },
            { val: 1.5, label: '1.5×' },
            { val: 2.0, label: '2×' },
          ] as opt (opt.val)}
            <button
              type="button"
              class:active={Math.abs(spacing - opt.val) < 0.05}
              title={lang === 'en'
                ? `Spacing multiplier ${opt.label}`
                : `Moltiplicatore spaziatura ${opt.label}`}
              onclick={() => {
                if (Math.abs(spacing - opt.val) >= 0.05) {
                  spacing = opt.val;
                  void recomputeLayout();
                }
              }}
            >
              {opt.label}
            </button>
          {/each}
        </div>

        <button
          type="button"
          class="gm-btn"
          disabled={layoutNodes.length === 0 || exportBusy}
          title={lang === 'en' ? 'Export vector SVG for slides or papers' : 'Esporta SVG vettoriale per slide o survey'}
          onclick={() => void handleExport('svg')}
        >
          <Icon name="download" size={12} />
          <span>SVG</span>
        </button>
        <button
          type="button"
          class="gm-btn"
          disabled={layoutNodes.length === 0 || exportBusy}
          title={lang === 'en' ? 'Export high-resolution PNG image' : 'Esporta immagine PNG ad alta risoluzione'}
          onclick={() => void handleExport('png')}
        >
          <Icon name="download" size={12} />
          <span>PNG</span>
        </button>
        <button type="button" class="gm-btn" onclick={resetView} title={lang === 'en' ? 'Fit entire graph' : 'Adatta tutto il grafo'}>
          {lang === 'en' ? 'Fit' : 'Adatta'}
        </button>
        <button type="button" class="gm-close" onclick={onClose} aria-label={tr(lang, 'close')}>
          <Icon name="x" size={14} />
        </button>
      </div>
    </div>

    <!-- Secondary filters bar: Work type, MSC, Tag, Year range, Scope toggles -->
    <div class="gm-filterbar">
      {#if hasBooksInGraph}
        <div class="gm-seg" role="group" aria-label={lang === 'en' ? 'Filter type' : 'Filtra tipo'}>
          <button
            type="button"
            class:active={workFilter === 'all'}
            onclick={() => {
              workFilter = 'all';
              void recomputeLayout();
            }}
          >
            {tr(lang, 'filterAll')}
          </button>
          <button
            type="button"
            class:active={workFilter === 'paper'}
            onclick={() => {
              workFilter = 'paper';
              void recomputeLayout();
            }}
          >
            {tr(lang, 'filterPapers')}
          </button>
          <button
            type="button"
            class:active={workFilter === 'book'}
            onclick={() => {
              workFilter = 'book';
              void recomputeLayout();
            }}
          >
            {tr(lang, 'filterBooks')}
          </button>
        </div>
      {/if}

      {#if mscOptions.length > 0}
        <select
          class="gm-select"
          aria-label={lang === 'en' ? 'Filter by MSC class' : 'Filtra per classe MSC'}
          value={mscFilter}
          onchange={(e) => {
            mscFilter = (e.currentTarget as HTMLSelectElement).value;
            void recomputeLayout();
          }}
        >
          <option value="">{lang === 'en' ? 'All MSC' : 'Tutte MSC'}</option>
          {#each mscOptions as opt (opt.code)}
            <option value={opt.code}>MSC {opt.code} ({opt.count})</option>
          {/each}
        </select>
      {/if}

      {#if tagOptions.length > 0}
        <select
          class="gm-select"
          aria-label={lang === 'en' ? 'Filter by tag' : 'Filtra per tag'}
          value={tagFilter}
          onchange={(e) => {
            tagFilter = (e.currentTarget as HTMLSelectElement).value;
            void recomputeLayout();
          }}
        >
          <option value="">{lang === 'en' ? 'All tags' : 'Tutti i tag'}</option>
          {#each tagOptions as opt (opt.name)}
            <option value={opt.name}>#{opt.name} ({opt.count})</option>
          {/each}
        </select>
      {/if}

      <div class="gm-year-range">
        <span class="gm-yr-lbl">{lang === 'en' ? 'Years' : 'Anni'}:</span>
        <input
          type="number"
          class="gm-yr-input"
          min="1600"
          max="2100"
          placeholder={yearBounds.min ? String(yearBounds.min) : '1950'}
          aria-label={lang === 'en' ? 'From year' : 'Anno iniziale'}
          bind:value={yearFrom}
          onchange={() => void recomputeLayout()}
        />
        <span class="gm-yr-sep">–</span>
        <input
          type="number"
          class="gm-yr-input"
          min="1600"
          max="2100"
          placeholder={yearBounds.max ? String(yearBounds.max) : '2026'}
          aria-label={lang === 'en' ? 'To year' : 'Anno finale'}
          bind:value={yearTo}
          onchange={() => void recomputeLayout()}
        />
      </div>

      {#if hasActiveFilters}
        <button type="button" class="gm-clear-btn" onclick={clearFilters}>
          <Icon name="x" size={11} />
          <span>{tr(lang, 'btnClear')}</span>
        </button>
      {/if}

      <div class="gm-filterbar-spacer"></div>

      {#if exportNotice}
        <span class="gm-export-ok">{exportNotice}</span>
      {/if}

      {#if isCatalogMode}
        <label class="gm-toggle">
          <input
            type="checkbox"
            checked={includeIsolated}
            onchange={(e) => {
              includeIsolated = (e.currentTarget as HTMLInputElement).checked;
              void loadGraph();
            }}
          />
          <span>
            {lang === 'en' ? 'Show isolated docs' : 'Mostra documenti isolati'}
          </span>
        </label>
      {:else}
        <label class="gm-toggle">
          <input
            type="checkbox"
            checked={includeNeighbors}
            onchange={(e) => {
              includeNeighbors = (e.currentTarget as HTMLInputElement).checked;
              void loadGraph();
            }}
          />
          <span>
            {lang === 'en'
              ? 'Include linked library neighbors'
              : 'Includi paper collegati fuori collezione'}
          </span>
        </label>
      {/if}
    </div>

    <div class="gm-stage">
      {#if loading}
        <div class="gm-center-msg">
          {isCatalogMode
            ? lang === 'en'
              ? 'Building full-catalog citation graph…'
              : 'Generazione del grafo delle citazioni dell’intero catalogo…'
            : lang === 'en'
              ? 'Building local citation graph…'
              : 'Generazione del grafo locale delle citazioni…'}
        </div>
      {:else if errorMsg}
        <div class="gm-center-msg err">{errorMsg}</div>
      {:else if !graph || layoutNodes.length === 0}
        <div class="gm-center-msg">
          {hasActiveFilters
            ? lang === 'en'
              ? 'No documents match the active graph filters.'
              : 'Nessun documento corrisponde ai filtri attivi sul grafo.'
            : isCatalogMode
              ? lang === 'en'
                ? 'No matching documents in your catalog yet.'
                : 'Nessun documento corrispondente presente nel catalogo.'
              : lang === 'en'
                ? 'This collection has no documents yet.'
                : 'Questa collezione non contiene ancora documenti.'}
        </div>
      {:else}
        {#if layoutBusy}
          <div class="gm-layout-pill">
            {lang === 'en' ? 'Computing layout…' : 'Calcolo disposizione…'}
          </div>
        {/if}

        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <svg
          bind:this={svgEl}
          class="gm-svg"
          role="application"
          aria-label={lang === 'en' ? 'Interactive citation graph' : 'Grafo interattivo citazioni'}
          viewBox={`${panX.toFixed(1)} ${panY.toFixed(1)} ${(canvasW / scale).toFixed(1)} ${(canvasH / scale).toFixed(1)}`}
          onpointerdown={onSvgPointerDown}
          onpointermove={onSvgPointerMove}
          onpointerup={onSvgPointerUp}
          onpointercancel={onSvgPointerUp}
          onwheel={onWheel}
          onclick={() => (selectedId = null)}
        >
          <defs>
            <marker
              id="arrow-muted"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="6"
              markerHeight="6"
              orient="auto-start-reverse"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="currentColor" opacity="0.55" />
            </marker>
            <marker
              id="arrow-out"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto-start-reverse"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" class="marker-out" />
            </marker>
            <marker
              id="arrow-in"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto-start-reverse"
            >
              <path d="M 0 1.5 L 9 5 L 0 8.5 z" class="marker-in" />
            </marker>
          </defs>

          <!-- Chronological year guide lines (only in timeline mode) -->
          {#each yearTicks as tick (tick.year)}
            <line
              x1={tick.x}
              y1={PAD_TOP - 16}
              x2={tick.x}
              y2={canvasH - PAD_BOT + 12}
              class="year-guide"
            />
            <text x={tick.x} y={canvasH - PAD_BOT + 30} class="year-label" text-anchor="middle">
              {tick.year}
            </text>
          {/each}

          <!-- Directed citation edges (citing -> cited) -->
          {#each visibleEdges as edge (`${edge.source_doc_id}-${edge.target_doc_id}`)}
            {@const d = edgePath(edge)}
            {#if d}
              {@const isOut = activeFocusId !== null && edge.source_doc_id === activeFocusId}
              {@const isIn = activeFocusId !== null && edge.target_doc_id === activeFocusId}
              {@const dimmed = activeFocusId !== null && !isOut && !isIn}
              <path
                {d}
                class="edge-path"
                class:edge-out={isOut}
                class:edge-in={isIn}
                class:dimmed
                marker-end={isOut
                  ? 'url(#arrow-out)'
                  : isIn
                    ? 'url(#arrow-in)'
                    : 'url(#arrow-muted)'}
              />
            {/if}
          {/each}

          <!-- Paper & Book nodes -->
          {#each layoutNodes as node (node.document_id)}
            {@const isSelected = selectedId === node.document_id}
            {@const isFocus = activeFocusId === node.document_id}
            {@const isBook = node.work_type === 'book'}
            {@const isRelated =
              neighborSets.cites.has(node.document_id) ||
              neighborSets.citedBy.has(node.document_id)}
            {@const searchDim =
              matchedSearchIds !== null && !matchedSearchIds.has(node.document_id)}
            {@const focusDim = activeFocusId !== null && !isFocus && !isRelated}
            <g
              class="node-g"
              class:external={!node.in_collection}
              class:is-book={isBook}
              class:selected={isSelected}
              class:dimmed={focusDim || searchDim}
              transform={`translate(${node.x.toFixed(1)}, ${node.y.toFixed(1)})`}
              role="button"
              tabindex="0"
              onpointerdown={(e) => startNodeDrag(e, node)}
              onpointerenter={() => (hoveredId = node.document_id)}
              onpointerleave={() => {
                if (hoveredId === node.document_id) hoveredId = null;
              }}
              onclick={(e) => {
                e.stopPropagation();
                if (!dragMoved) selectedId = node.document_id;
              }}
              ondblclick={(e) => {
                e.stopPropagation();
                onOpenDocument(node.file_id, node.document_id, false);
                onClose();
              }}
              onkeydown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault();
                  selectedId = node.document_id;
                }
              }}
            >
              {#if isBook}
                <rect
                  x={-node.r * 0.92}
                  y={-node.r * 0.92}
                  width={node.r * 1.84}
                  height={node.r * 1.84}
                  rx="4"
                  class="node-circle book-shape"
                />
              {:else}
                <circle r={node.r} class="node-circle" />
              {/if}
              {#if node.in_degree > 0}
                <text y="3.5" class="node-deg" text-anchor="middle">{node.in_degree}</text>
              {/if}
              <text y={node.r + 13} class="node-label" text-anchor="middle">
                {node.shortLabel}
              </text>
            </g>
          {/each}
        </svg>

        {#if visibleEdges.length === 0}
          <div class="gm-empty-banner">
            {lang === 'en'
              ? 'No local citation links detected between these documents yet. Fetch bibliographic metadata (Crossref / OpenAlex / S2) or index references to reveal citation edges.'
              : 'Nessun collegamento citazionale locale rilevato ancora tra questi documenti. Scarica i metadati bibliografici (Crossref / OpenAlex / S2) o indicizza le bibliografie per far emergere gli archi.'}
          </div>
        {/if}

        {#if selectedNode}
          <div class="gm-card">
            <div class="gm-card-top">
              <strong>{selectedNode.title}</strong>
              <div class="gm-card-badges">
                {#if selectedNode.msc_primary}
                  <span class="gm-msc-badge">{selectedNode.msc_primary}</span>
                {/if}
                {#if selectedNode.work_type === 'book'}
                  <span class="gm-book-badge">{tr(lang, 'bookBadge')}</span>
                {/if}
                {#if !selectedNode.in_collection}
                  <span class="gm-ext-badge">
                    {lang === 'en' ? 'Outside collection' : 'Fuori collezione'}
                  </span>
                {/if}
              </div>
            </div>
            <div class="gm-card-meta">
              {#if selectedNode.authors_summary}
                <span>{selectedNode.authors_summary}</span>
              {/if}
              {#if selectedNode.year}
                <span>({selectedNode.year})</span>
              {/if}
            </div>
            {#if (selectedNode.tags?.length ?? 0) > 0}
              <div class="gm-card-tags">
                {#each selectedNode.tags ?? [] as tg (tg)}
                  <span class="gm-tag-pill">#{tg}</span>
                {/each}
              </div>
            {/if}
            <div class="gm-card-deg">
              <span class="deg-out">
                → {lang === 'en' ? 'Cites' : 'Cita'}: {selectedNode.out_degree}
              </span>
              <span class="deg-in">
                ← {lang === 'en' ? 'Cited by' : 'Citato da'}: {selectedNode.in_degree}
              </span>
            </div>
            <div class="gm-card-actions">
              <button
                type="button"
                class="gm-btn primary"
                onclick={() => {
                  onOpenDocument(selectedNode.file_id, selectedNode.document_id, false);
                  onClose();
                }}
              >
                {tr(lang, 'openInPaperoBtn')}
              </button>
              <button
                type="button"
                class="gm-btn"
                onclick={() => {
                  onOpenDocument(selectedNode.file_id, selectedNode.document_id, true);
                  onClose();
                }}
              >
                <Icon name="columns" size={13} />
                <span>{lang === 'en' ? 'Split' : 'Affianca'}</span>
              </button>
            </div>
          </div>
        {/if}
      {/if}
    </div>

    <div class="gm-footer">
      <div class="gm-legend">
        <span class="leg-item">
          <span class="leg-dot in-col"></span>
          {isCatalogMode
            ? lang === 'en'
              ? 'Paper'
              : 'Paper'
            : lang === 'en'
              ? 'In collection'
              : 'Nella collezione'}
        </span>
        {#if hasBooksInGraph}
          <span class="leg-item">
            <span class="leg-dot book-dot"></span>
            {lang === 'en' ? 'Book' : 'Libro'}
          </span>
        {/if}
        {#if !isCatalogMode && includeNeighbors}
          <span class="leg-item">
            <span class="leg-dot ext-col"></span>
            {lang === 'en' ? 'Linked library paper' : 'Paper collegato in libreria'}
          </span>
        {/if}
        <span class="leg-item">
          <span class="leg-line out"></span>
          {lang === 'en' ? 'Cites (A → B)' : 'Cita (A → B)'}
        </span>
        <span class="leg-item">
          <span class="leg-line in"></span>
          {lang === 'en' ? 'Cited by' : 'Citato da'}
        </span>
      </div>
      <span class="gm-tip">
        {lang === 'en'
          ? 'Drag nodes · Scroll to zoom · Click for details · Double-click to open'
          : 'Trascina i nodi · Scorri per zoomare · Clic per dettagli · Doppio clic per aprire'}
      </span>
    </div>
  </div>
</div>

<style>
  .graph-backdrop {
    position: fixed;
    inset: 0;
    z-index: 95;
    background: rgba(12, 18, 34, 0.56);
    backdrop-filter: blur(3px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }
  .graph-modal {
    width: min(1220px, 96vw);
    height: min(820px, 92vh);
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 12px;
    box-shadow: var(--shadow-lg);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    color: var(--text);
  }
  .gm-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
    flex-wrap: wrap;
  }
  .gm-filterbar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-panel);
    flex-wrap: wrap;
    font-size: 11.5px;
  }
  .gm-filterbar-spacer {
    flex: 1;
  }
  .gm-select {
    padding: 3px 7px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 11.5px;
    max-width: 155px;
  }
  .gm-year-range {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .gm-yr-lbl,
  .gm-yr-sep {
    color: var(--text-muted);
    font-size: 11px;
  }
  .gm-yr-input {
    width: 62px;
    padding: 2px 5px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .gm-clear-btn {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 2px 7px;
    border-radius: 5px;
    border: 1px solid var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
  }
  .gm-export-ok {
    font-size: 11px;
    font-weight: 600;
    color: var(--success);
  }
  .gm-layout-pill {
    position: absolute;
    top: 10px;
    right: 12px;
    z-index: 4;
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--surface-elevated);
    border: 1px solid var(--border);
    font-size: 11px;
    color: var(--text-muted);
    box-shadow: var(--shadow-md);
  }
  .gm-title-wrap {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-width: 0;
  }
  .gm-title-wrap h3 {
    margin: 0;
    font-size: 14px;
    font-weight: 700;
  }
  .gm-title-wrap h3 span {
    color: var(--accent);
  }
  .gm-stats {
    font-size: 11.5px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .gm-controls {
    display: flex;
    align-items: center;
    gap: 7px;
    flex-wrap: wrap;
  }
  .gm-search {
    width: 175px;
    padding: 4px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-panel);
    color: var(--text);
    font-size: 12px;
  }
  .gm-seg {
    display: inline-flex;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 1px;
    gap: 1px;
  }
  .gm-seg button {
    border: none;
    background: transparent;
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 600;
    padding: 2px 7px;
    border-radius: 4px;
    cursor: pointer;
  }
  .gm-seg button.active {
    background: var(--accent-solid);
    color: var(--accent-fg);
  }
  .gm-toggle {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    color: var(--text-muted);
    cursor: pointer;
    user-select: none;
  }
  .gm-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 4px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    font-size: 11.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .gm-btn:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent);
  }
  .gm-btn:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .gm-btn.primary {
    background: var(--accent-solid);
    border-color: transparent;
    color: var(--accent-fg);
  }
  .gm-btn.primary:hover {
    filter: brightness(1.08);
    color: var(--accent-fg);
  }
  .gm-close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text-muted);
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: 6px;
    cursor: pointer;
  }
  .gm-close:hover {
    color: var(--text);
    border-color: var(--accent);
  }
  .gm-stage {
    position: relative;
    flex: 1;
    min-height: 0;
    background: radial-gradient(circle at 50% 45%, var(--bg) 0%, var(--bg-muted) 100%);
    overflow: hidden;
  }
  .gm-svg {
    width: 100%;
    height: 100%;
    display: block;
    cursor: grab;
    user-select: none;
  }
  .gm-svg:active {
    cursor: grabbing;
  }
  .gm-center-msg {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
    font-size: 13px;
    padding: 24px;
    text-align: center;
  }
  .gm-center-msg.err {
    color: var(--danger);
  }
  .year-guide {
    stroke: var(--border);
    stroke-width: 1;
    stroke-dasharray: 4 4;
    opacity: 0.65;
  }
  .year-label {
    fill: var(--text-muted);
    font-size: 11px;
    font-weight: 600;
  }
  .edge-path {
    fill: none;
    stroke: var(--text-muted);
    stroke-width: 1.35;
    opacity: 0.35;
    transition: opacity 0.14s ease, stroke-width 0.14s ease;
  }
  .edge-path.edge-out {
    stroke: var(--accent);
    stroke-width: 2.2;
    opacity: 0.94;
  }
  .marker-out {
    fill: var(--accent);
  }
  .marker-in {
    fill: var(--success);
  }
  .edge-path.edge-in {
    stroke: var(--success);
    stroke-width: 2.2;
    opacity: 0.94;
  }
  .edge-path.dimmed {
    opacity: 0.08;
  }
  .node-g {
    cursor: pointer;
    transition: opacity 0.14s ease;
  }
  .node-g.dimmed {
    opacity: 0.22;
  }
  .node-circle {
    fill: var(--accent-solid);
    stroke: var(--bg);
    stroke-width: 2;
    transition: transform 0.12s ease, stroke-width 0.12s ease;
  }
  .node-circle.book-shape {
    fill: var(--book);
  }
  .node-g.external .node-circle {
    fill: var(--bg-panel);
    stroke: var(--text-muted);
    stroke-width: 1.8;
    stroke-dasharray: 3 2;
  }
  .node-g.selected .node-circle,
  .node-g:hover .node-circle {
    stroke: var(--text);
    stroke-width: 2.8;
  }
  .node-deg {
    fill: #ffffff;
    font-size: 9.5px;
    font-weight: 700;
    pointer-events: none;
  }
  .node-g.external .node-deg {
    fill: var(--text);
  }
  .node-label {
    fill: var(--text);
    font-size: 10.5px;
    font-weight: 600;
    paint-order: stroke;
    stroke: var(--bg);
    stroke-width: 3px;
    stroke-linejoin: round;
    pointer-events: none;
  }
  .gm-empty-banner {
    position: absolute;
    top: 12px;
    left: 50%;
    transform: translateX(-50%);
    max-width: 620px;
    padding: 7px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface-elevated);
    color: var(--text-muted);
    font-size: 11.5px;
    text-align: center;
    box-shadow: var(--shadow-md);
    pointer-events: none;
  }
  .gm-card {
    position: absolute;
    left: 14px;
    bottom: 14px;
    width: min(370px, calc(100% - 28px));
    background: var(--surface-elevated);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 10px 12px;
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .gm-card-top {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
    font-size: 12.5px;
    line-height: 1.35;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .gm-card-badges {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .gm-msc-badge {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 9.5px;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--accent-soft);
    color: var(--accent);
    border: 1px solid var(--accent-border);
  }
  .gm-book-badge {
    font-size: 9.5px;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--book-soft);
    color: var(--book);
    border: 1px solid var(--book-border);
  }
  .gm-ext-badge {
    flex-shrink: 0;
    font-size: 10px;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--text-muted);
  }
  .gm-card-meta {
    font-size: 11px;
    color: var(--text-muted);
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .gm-card-tags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .gm-tag-pill {
    font-size: 10px;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--bg-muted);
    color: var(--text-muted);
    border: 1px solid var(--border);
  }
  .gm-card-deg {
    display: flex;
    gap: 12px;
    font-size: 11px;
    font-weight: 600;
  }
  .deg-out {
    color: var(--accent);
  }
  .deg-in {
    color: var(--success);
  }
  .gm-card-actions {
    display: flex;
    gap: 6px;
    margin-top: 3px;
  }
  .gm-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 14px;
    border-top: 1px solid var(--border);
    background: var(--bg);
    font-size: 11px;
    color: var(--text-muted);
    flex-wrap: wrap;
  }
  .gm-legend {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .leg-item {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .leg-dot {
    width: 9px;
    height: 9px;
    border-radius: 999px;
    display: inline-block;
  }
  .leg-dot.in-col {
    background: var(--accent-solid);
  }
  .leg-dot.book-dot {
    background: var(--book);
    border-radius: 2.5px;
  }
  .leg-dot.ext-col {
    background: var(--bg-panel);
    border: 1.5px dashed var(--text-muted);
  }
  .leg-line {
    width: 14px;
    height: 2px;
    display: inline-block;
  }
  .leg-line.out {
    background: var(--accent);
  }
  .leg-line.in {
    background: var(--success);
  }
</style>
