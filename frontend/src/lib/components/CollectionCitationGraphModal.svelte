<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../api';
  import { tr, type Lang } from '../i18n';
  import Icon from './Icon.svelte';
  import type {
    CitationGraphEdge,
    CitationGraphNode,
    CollectionCitationGraph,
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

  const PAD_X = 76;
  const PAD_TOP = 54;
  const PAD_BOT = 64;

  let canvasW = $state(960);
  let canvasH = $state(540);

  let loading = $state(true);
  let errorMsg = $state<string | null>(null);
  let includeNeighbors = $state(false);
  let includeIsolated = $state(false);
  let workFilter = $state<'all' | 'paper' | 'book'>('all');
  let graph = $state<CollectionCitationGraph | null>(null);
  let layoutNodes = $state<LayoutNode[]>([]);
  let yearTicks = $state<Array<{ year: number; x: number }>>([]);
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

  function computeLayout(
    rawNodes: CitationGraphNode[],
    rawEdges: CitationGraphEdge[]
  ): {
    nodes: LayoutNode[];
    ticks: Array<{ year: number; x: number }>;
    w: number;
    h: number;
  } {
    if (rawNodes.length === 0) return { nodes: [], ticks: [], w: 960, h: 540 };

    const extra = Math.max(0, rawNodes.length - 36);
    const w = Math.min(2000, Math.round(960 + extra * 5.2));
    const h = Math.min(1200, Math.round(540 + extra * 3.1));

    const years = rawNodes
      .map((n) => n.year)
      .filter((y): y is number => typeof y === 'number' && y >= 1600 && y <= 2100);
    const hasYears = years.length >= 2;
    const minY = hasYears ? Math.min(...years) : 2000;
    const maxY = hasYears ? Math.max(...years) : 2025;
    const spanY = Math.max(1, maxY - minY);

    const usableW = w - PAD_X * 2;
    const usableH = h - PAD_TOP - PAD_BOT;

    const nodes: LayoutNode[] = rawNodes.map((n, idx) => {
      const r = Math.min(20, 8 + Math.sqrt(Math.max(0, n.in_degree)) * 3.4);
      let x: number;
      if (hasYears && typeof n.year === 'number' && n.year >= 1600 && n.year <= 2100) {
        const frac = (n.year - minY) / spanY;
        x = PAD_X + frac * (usableW * 0.9);
      } else if (hasYears) {
        x = PAD_X + usableW * 0.96;
      } else {
        const cols = Math.max(2, Math.ceil(Math.sqrt(rawNodes.length * 1.5)));
        const col = idx % cols;
        x = PAD_X + (cols > 1 ? (col / (cols - 1)) * usableW : usableW / 2);
      }
      const fracY = ((idx * 0.6180339887) % 1 + 1) % 1;
      const y = PAD_TOP + 24 + fracY * (usableH - 48);
      return {
        ...n,
        x,
        y,
        r,
        shortLabel: shortAuthorYear(n),
      };
    });

    const byId = new Map<number, LayoutNode>();
    for (const n of nodes) byId.set(n.document_id, n);

    const targetX = new Map<number, number>();
    for (const n of nodes) targetX.set(n.document_id, n.x);

    const iterations = Math.min(110, Math.max(28, Math.floor(3800 / Math.max(1, nodes.length))));
    const padGap = nodes.length > 100 ? 26 : 34;
    for (let it = 0; it < iterations; it++) {
      for (let i = 0; i < nodes.length; i++) {
        for (let j = i + 1; j < nodes.length; j++) {
          const a = nodes[i];
          const b = nodes[j];
          const dx = b.x - a.x;
          const dy = b.y - a.y;
          const distSq = dx * dx + dy * dy + 0.01;
          const minDist = a.r + b.r + padGap;
          if (distSq < minDist * minDist) {
            const dist = Math.sqrt(distSq);
            const push = (minDist - dist) * 0.36;
            const nx = dx / dist;
            const ny = dy / dist;
            const xWeight = hasYears ? 0.28 : 0.7;
            a.x -= nx * push * xWeight;
            b.x += nx * push * xWeight;
            a.y -= ny * push;
            b.y += ny * push;
          }
        }
      }

      for (const e of rawEdges) {
        const s = byId.get(e.source_doc_id);
        const t = byId.get(e.target_doc_id);
        if (!s || !t) continue;
        const dy = t.y - s.y;
        s.y += dy * 0.035;
        t.y -= dy * 0.035;
        if (!hasYears) {
          const dx = t.x - s.x;
          const desired = 110;
          const dist = Math.abs(dx) + 0.01;
          const pull = (dist - desired) * 0.012 * Math.sign(dx || 1);
          s.x += pull;
          t.x -= pull;
        }
      }

      for (const n of nodes) {
        if (hasYears) {
          const tx = targetX.get(n.document_id) ?? n.x;
          n.x += (tx - n.x) * 0.14;
        }
        n.x = Math.max(PAD_X - 24, Math.min(w - PAD_X + 24, n.x));
        n.y = Math.max(PAD_TOP + 10, Math.min(h - PAD_BOT - 12, n.y));
      }
    }

    const ticks: Array<{ year: number; x: number }> = [];
    if (hasYears && maxY > minY) {
      const tickCount = Math.min(8, maxY - minY + 1);
      for (let i = 0; i < tickCount; i++) {
        const yVal = Math.round(minY + (spanY * i) / Math.max(1, tickCount - 1));
        if (!ticks.some((t) => t.year === yVal)) {
          const x = PAD_X + ((yVal - minY) / spanY) * (usableW * 0.9);
          ticks.push({ year: yVal, x });
        }
      }
    }

    return { nodes, ticks, w, h };
  }

  function applyWorkFilterAndLayout(g: CollectionCitationGraph, wf: 'all' | 'paper' | 'book') {
    const filteredNodes =
      wf === 'all'
        ? g.nodes
        : wf === 'book'
          ? g.nodes.filter((n) => n.work_type === 'book')
          : g.nodes.filter((n) => n.work_type !== 'book');
    const kept = new Set(filteredNodes.map((n) => n.document_id));
    const filteredEdges = g.edges.filter(
      (e) => kept.has(e.source_doc_id) && kept.has(e.target_doc_id)
    );
    const computed = computeLayout(filteredNodes, filteredEdges);
    canvasW = computed.w;
    canvasH = computed.h;
    layoutNodes = computed.nodes;
    yearTicks = computed.ticks;
    if (selectedId !== null && !kept.has(selectedId)) {
      selectedId = null;
    }
    scale = 1;
    panX = 0;
    panY = 0;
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
          : await api.getCatalogCitationGraph(includeIsolated, 300);
      if (seq !== graphReqSeq) return;
      graph = res;
      selectedId = null;
      applyWorkFilterAndLayout(res, workFilter);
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
      const hay = `${n.title} ${n.authors_summary} ${n.year ?? ''}`.toLowerCase();
      if (hay.includes(q)) set.add(n.document_id);
    }
    return set;
  });

  const selectedNode = $derived(selectedId !== null ? nodeMap.get(selectedId) ?? null : null);

  function edgePath(e: CitationGraphEdge): string | null {
    const s = nodeMap.get(e.source_doc_id);
    const t = nodeMap.get(e.target_doc_id);
    if (!s || !t) return null;
    const dx = t.x - s.x;
    const dy = t.y - s.y;
    const dist = Math.hypot(dx, dy);
    if (dist < 1) return null;
    const ux = dx / dist;
    const uy = dy / dist;
    const sx = s.x + ux * (s.r + 2);
    const sy = s.y + uy * (s.r + 2);
    const tx = t.x - ux * (t.r + 7);
    const ty = t.y - uy * (t.r + 7);
    const curve = Math.min(28, dist * 0.14);
    const mx = (sx + tx) / 2 - uy * curve;
    const my = (sy + ty) / 2 + ux * curve;
    return `M ${sx.toFixed(1)} ${sy.toFixed(1)} Q ${mx.toFixed(1)} ${my.toFixed(1)} ${tx.toFixed(1)} ${ty.toFixed(1)}`;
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
    const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
    const nextScale = Math.max(0.45, Math.min(4.0, scale * factor));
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
          placeholder={lang === 'en' ? 'Highlight author or title…' : 'Evidenzia autore o titolo…'}
          bind:value={searchFilter}
        />
        {#if hasBooksInGraph}
          <div class="gm-seg" role="group" aria-label={lang === 'en' ? 'Filter type' : 'Filtra tipo'}>
            <button
              type="button"
              class:active={workFilter === 'all'}
              onclick={() => {
                workFilter = 'all';
                if (graph) applyWorkFilterAndLayout(graph, 'all');
              }}
            >
              {tr(lang, 'filterAll')}
            </button>
            <button
              type="button"
              class:active={workFilter === 'paper'}
              onclick={() => {
                workFilter = 'paper';
                if (graph) applyWorkFilterAndLayout(graph, 'paper');
              }}
            >
              {tr(lang, 'filterPapers')}
            </button>
            <button
              type="button"
              class:active={workFilter === 'book'}
              onclick={() => {
                workFilter = 'book';
                if (graph) applyWorkFilterAndLayout(graph, 'book');
              }}
            >
              {tr(lang, 'filterBooks')}
            </button>
          </div>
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
        <button type="button" class="gm-btn" onclick={resetView} title="Reset zoom">
          1:1
        </button>
        <button type="button" class="gm-close" onclick={onClose} aria-label={tr(lang, 'close')}>
          <Icon name="x" size={14} />
        </button>
      </div>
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
          {isCatalogMode
            ? lang === 'en'
              ? 'No matching documents in your catalog yet.'
              : 'Nessun documento corrispondente presente nel catalogo.'
            : lang === 'en'
              ? 'This collection has no documents yet.'
              : 'Questa collezione non contiene ancora documenti.'}
        </div>
      {:else}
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

          <!-- Chronological year guide lines -->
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
    width: min(1140px, 95vw);
    height: min(760px, 90vh);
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
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
    flex-wrap: wrap;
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
    gap: 8px;
    flex-wrap: wrap;
  }
  .gm-search {
    width: 185px;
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
    gap: 5px;
    padding: 4px 9px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    font-size: 11.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .gm-btn:hover {
    border-color: var(--accent);
    color: var(--accent);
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
