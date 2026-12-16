<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import { tr, type Lang } from '../i18n';
  import { shouldShowRowVerifyControl } from '../viewerUtils';
  import Icon from './Icon.svelte';
  import type {
    CollectionView,
    DocumentListItem,
    ReadingStatus,
    SortDirection,
    SortField,
    VerifiedFilter,
    WorkCategory,
  } from '../types';

  interface Props {
    lang?: Lang;
    documents: DocumentListItem[];
    selectedDocId: number | null;
    selectedDocIds?: number[];
    collections?: CollectionView[];
    listFontSize?: string;
    workCategory?: WorkCategory;
    verifiedFilter?: VerifiedFilter;
    unverifiedCount?: number;
    sortBy?: SortField;
    sortDir?: SortDirection;
    onChangeWorkCategory?: (cat: WorkCategory) => void;
    onChangeVerifiedFilter?: (vf: VerifiedFilter) => void;
    onChangeSortBy?: (sortBy: SortField) => void;
    onToggleSortDir?: () => void;
    onToggleVerified?: (docId: number, verified: boolean) => void | Promise<void>;
    onToggleStarred?: (docId: number, starred: boolean) => void | Promise<void>;
    onSetReadingStatus?: (docId: number, status: ReadingStatus) => void | Promise<void>;
    onSelectDoc: (doc: DocumentListItem) => void;
    onChangeSelectedDocIds?: (ids: number[]) => void;
    onOpenDoc: (doc: DocumentListItem) => void;
    onContextMenu: (e: MouseEvent, doc: DocumentListItem) => void;
    onConfirmMsc?: (docId: number, mscCode: string | null) => Promise<void>;
    onRejectMsc?: (docId: number) => Promise<void>;
    onBatchAddTag?: (docIds: number[], tagName: string) => Promise<void>;
    onBatchRemoveTag?: (docIds: number[], tagName: string) => Promise<void>;
    onBatchSetVerified?: (docIds: number[], verified: boolean) => Promise<void>;
    onBatchAddToCollection?: (collectionId: number, docIds: number[]) => Promise<void>;
    onBatchExportBibtex?: (docIds: number[]) => Promise<void>;
    onBatchExportCsv?: (docIds: number[]) => Promise<void>;
    onBatchEnqueueOcr?: (docIds: number[]) => Promise<void>;
  }

  let {
    lang = 'it',
    documents,
    selectedDocId,
    selectedDocIds = [],
    collections = [],
    listFontSize = 'normal',
    workCategory = 'all',
    verifiedFilter = 'all',
    unverifiedCount,
    sortBy = 'updated',
    sortDir = 'desc',
    onChangeWorkCategory,
    onChangeVerifiedFilter,
    onChangeSortBy,
    onToggleSortDir,
    onToggleVerified,
    onToggleStarred,
    onSetReadingStatus,
    onSelectDoc,
    onChangeSelectedDocIds,
    onOpenDoc,
    onContextMenu,
    onConfirmMsc,
    onRejectMsc,
    onBatchAddTag,
    onBatchRemoveTag,
    onBatchSetVerified,
    onBatchAddToCollection,
    onBatchExportBibtex,
    onBatchExportCsv,
    onBatchEnqueueOcr,
  }: Props = $props();

  const selectedIdSet = $derived(new Set(selectedDocIds));
  let anchorDocId = $state<number | null>(null);
  let batchTagMode = $state<'none' | 'add' | 'remove'>('none');
  let batchTagInput = $state('');
  let batchBusy = $state(false);

  function handleRowClick(e: MouseEvent, doc: DocumentListItem) {
    // Keep keyboard focus on the list container so ↑/↓/j/k/Enter/S/V/R work smoothly even across virtualized rows
    rowsEl?.focus({ preventScroll: true });
    const mod = e.metaKey || e.ctrlKey;
    if (e.shiftKey && onChangeSelectedDocIds) {
      e.preventDefault();
      const anchor = anchorDocId ?? selectedDocId;
      const anchorIdx = anchor !== null ? documents.findIndex((d) => d.document_id === anchor) : -1;
      const targetIdx = documents.findIndex((d) => d.document_id === doc.document_id);
      if (anchorIdx >= 0 && targetIdx >= 0) {
        const lo = Math.min(anchorIdx, targetIdx);
        const hi = Math.max(anchorIdx, targetIdx);
        const rangeIds = documents.slice(lo, hi + 1).map((d) => d.document_id);
        const next = mod ? Array.from(new Set([...selectedDocIds, ...rangeIds])) : rangeIds;
        onChangeSelectedDocIds(next);
        onSelectDoc(doc);
        return;
      }
    }
    if (mod && onChangeSelectedDocIds) {
      e.preventDefault();
      const base = new Set(
        selectedDocIds.length > 0 ? selectedDocIds : selectedDocId !== null ? [selectedDocId] : []
      );
      if (base.has(doc.document_id)) {
        base.delete(doc.document_id);
      } else {
        base.add(doc.document_id);
      }
      anchorDocId = doc.document_id;
      onChangeSelectedDocIds(Array.from(base));
      if (base.size > 0) onSelectDoc(doc);
      return;
    }
    anchorDocId = doc.document_id;
    if (selectedDocIds.length > 0) {
      onChangeSelectedDocIds?.([]);
    }
    onSelectDoc(doc);
  }

  function nextReadingStatus(cur?: string | null): ReadingStatus {
    if (cur === 'reading') return 'read';
    if (cur === 'read') return 'unread';
    return 'reading';
  }

  function handleListKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) return;
    const target = e.target as HTMLElement | null;
    if (
      target &&
      (target.tagName === 'INPUT' ||
        target.tagName === 'TEXTAREA' ||
        target.tagName === 'SELECT' ||
        target.isContentEditable)
    ) {
      return;
    }
    const len = documents.length;
    if (len === 0) return;

    const key = e.key;
    const low = key.toLowerCase();
    const curIdx =
      selectedDocId !== null ? documents.findIndex((d) => d.document_id === selectedDocId) : -1;

    if (key === 'ArrowDown' || (low === 'j' && !e.shiftKey)) {
      e.preventDefault();
      const nextIdx = curIdx < 0 ? 0 : Math.min(len - 1, curIdx + 1);
      const nextDoc = documents[nextIdx];
      if (e.shiftKey && key === 'ArrowDown' && onChangeSelectedDocIds) {
        const anchor = anchorDocId ?? selectedDocId ?? nextDoc.document_id;
        anchorDocId = anchor;
        const anchorIdx = documents.findIndex((d) => d.document_id === anchor);
        if (anchorIdx >= 0) {
          const lo = Math.min(anchorIdx, nextIdx);
          const hi = Math.max(anchorIdx, nextIdx);
          onChangeSelectedDocIds(documents.slice(lo, hi + 1).map((d) => d.document_id));
        }
      } else {
        anchorDocId = nextDoc.document_id;
        if (selectedDocIds.length > 0) onChangeSelectedDocIds?.([]);
      }
      onSelectDoc(nextDoc);
      return;
    }

    if (key === 'ArrowUp' || (low === 'k' && !e.shiftKey)) {
      e.preventDefault();
      const nextIdx = curIdx < 0 ? len - 1 : Math.max(0, curIdx - 1);
      const nextDoc = documents[nextIdx];
      if (e.shiftKey && key === 'ArrowUp' && onChangeSelectedDocIds) {
        const anchor = anchorDocId ?? selectedDocId ?? nextDoc.document_id;
        anchorDocId = anchor;
        const anchorIdx = documents.findIndex((d) => d.document_id === anchor);
        if (anchorIdx >= 0) {
          const lo = Math.min(anchorIdx, nextIdx);
          const hi = Math.max(anchorIdx, nextIdx);
          onChangeSelectedDocIds(documents.slice(lo, hi + 1).map((d) => d.document_id));
        }
      } else {
        anchorDocId = nextDoc.document_id;
        if (selectedDocIds.length > 0) onChangeSelectedDocIds?.([]);
      }
      onSelectDoc(nextDoc);
      return;
    }

    if (key === 'Home') {
      e.preventDefault();
      const first = documents[0];
      anchorDocId = first.document_id;
      if (selectedDocIds.length > 0) onChangeSelectedDocIds?.([]);
      onSelectDoc(first);
      return;
    }

    if (key === 'End') {
      e.preventDefault();
      const last = documents[len - 1];
      anchorDocId = last.document_id;
      if (selectedDocIds.length > 0) onChangeSelectedDocIds?.([]);
      onSelectDoc(last);
      return;
    }

    if (curIdx < 0) return;
    const activeDoc = documents[curIdx];

    if (key === 'Enter') {
      // Do not intercept Enter if user explicitly focused an inner action button (star/verify/MSC)
      if (target && target.tagName === 'BUTTON') return;
      e.preventDefault();
      onOpenDoc(activeDoc);
      return;
    }

    if (low === 's' && !e.shiftKey && onToggleStarred) {
      e.preventDefault();
      void onToggleStarred(activeDoc.document_id, !activeDoc.is_starred);
      return;
    }

    if (low === 'v' && !e.shiftKey) {
      if (selectedDocIds.length >= 2 && onBatchSetVerified) {
        e.preventDefault();
        const selectedDocs = documents.filter((d) => selectedIdSet.has(d.document_id));
        const anyUnverified = selectedDocs.some((d) => !d.metadata_verified);
        void runBatch(() => onBatchSetVerified(selectedDocIds, anyUnverified));
        return;
      }
      if (onToggleVerified) {
        e.preventDefault();
        void onToggleVerified(activeDoc.document_id, !activeDoc.metadata_verified);
        return;
      }
    }

    if (low === 'r' && !e.shiftKey && onSetReadingStatus) {
      e.preventDefault();
      void onSetReadingStatus(activeDoc.document_id, nextReadingStatus(activeDoc.reading_status));
    }
  }

  async function runBatch(fn: () => Promise<void>) {
    batchBusy = true;
    try {
      await fn();
    } finally {
      batchBusy = false;
    }
  }

  async function submitBatchTag(e: Event) {
    e.preventDefault();
    const tag = batchTagInput.trim();
    if (!tag || selectedDocIds.length < 2) return;
    await runBatch(async () => {
      if (batchTagMode === 'add') {
        await onBatchAddTag?.(selectedDocIds, tag);
      } else if (batchTagMode === 'remove') {
        await onBatchRemoveTag?.(selectedDocIds, tag);
      }
      batchTagInput = '';
      batchTagMode = 'none';
    });
  }

  const showVerifyControl = $derived(shouldShowRowVerifyControl(verifiedFilter, unverifiedCount));

  const VIRTUALIZE_THRESHOLD = 80;
  const OVERSCAN_ROWS = 14;
  const estimatedRowHeight = $derived(
    listFontSize === 'dense' ? 32 : listFontSize === 'compact' ? 38 : 50
  );

  let rowsEl: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let viewportHeight = $state(640);
  let heightRevision = $state(0);
  const measuredHeights = new Map<number, number>();
  let prevListFontSize = '';
  $effect(() => {
    const sz = listFontSize;
    if (prevListFontSize && prevListFontSize !== sz) {
      untrack(() => {
        measuredHeights.clear();
        heightRevision++;
      });
    }
    prevListFontSize = sz;
  });
  let scrollRafId: number | null = null;
  let measureRafId: number | null = null;
  const pendingMeasureNodes = new Map<number, HTMLElement>();
  let rowsResizeObserver: ResizeObserver | null = null;

  function scheduleFlushMeasurements() {
    if (measureRafId !== null) return;
    measureRafId = requestAnimationFrame(() => {
      measureRafId = null;
      let changed = false;
      for (const [docId, el] of pendingMeasureNodes) {
        if (!el.isConnected) continue;
        const h = el.offsetHeight;
        if (h > 0 && measuredHeights.get(docId) !== h) {
          measuredHeights.set(docId, h);
          changed = true;
        }
      }
      pendingMeasureNodes.clear();
      if (changed) {
        heightRevision++;
      }
    });
  }

  function measureRow(node: HTMLElement, docId: number) {
    let currentId = docId;
    pendingMeasureNodes.set(currentId, node);
    scheduleFlushMeasurements();
    return {
      update(nextId: number) {
        if (nextId !== currentId) {
          pendingMeasureNodes.delete(currentId);
          currentId = nextId;
        }
        pendingMeasureNodes.set(currentId, node);
        scheduleFlushMeasurements();
      },
      destroy() {
        pendingMeasureNodes.delete(currentId);
      },
    };
  }

  const rowLayout = $derived.by(() => {
    const _rev = heightRevision;
    void _rev;
    const est = estimatedRowHeight;
    const len = documents.length;
    const offsets = new Float64Array(len + 1);
    for (let i = 0; i < len; i++) {
      offsets[i + 1] =
        offsets[i] + (measuredHeights.get(documents[i].document_id) ?? est);
    }
    return { offsets, totalHeight: offsets[len] };
  });

  function findRowIndexAtOffset(offsets: Float64Array, count: number, y: number): number {
    if (count <= 0) return 0;
    let lo = 0;
    let hi = count - 1;
    let ans = count - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >>> 1;
      if (offsets[mid + 1] >= y) {
        ans = mid;
        hi = mid - 1;
      } else {
        lo = mid + 1;
      }
    }
    return ans;
  }

  const virtualWindow = $derived.by(() => {
    const len = documents.length;
    if (len <= VIRTUALIZE_THRESHOLD) {
      return { items: documents, topPad: 0, bottomPad: 0, startIdx: 0, endIdx: len };
    }
    const { offsets, totalHeight } = rowLayout;
    const firstVisible = findRowIndexAtOffset(offsets, len, Math.max(0, scrollTop));
    const lastVisible = findRowIndexAtOffset(
      offsets,
      len,
      Math.max(0, scrollTop + viewportHeight)
    );
    const startIdx = Math.max(0, firstVisible - OVERSCAN_ROWS);
    const endIdx = Math.min(len, lastVisible + 1 + OVERSCAN_ROWS);
    return {
      items: documents.slice(startIdx, endIdx),
      topPad: offsets[startIdx],
      bottomPad: Math.max(0, totalHeight - offsets[endIdx]),
      startIdx,
      endIdx,
    };
  });

  function handleRowsScroll() {
    if (scrollRafId !== null) return;
    scrollRafId = requestAnimationFrame(() => {
      scrollRafId = null;
      if (rowsEl) {
        scrollTop = rowsEl.scrollTop;
      }
    });
  }

  let lastContainerWidth = 0;
  $effect(() => {
    const el = rowsEl;
    if (!el) return;
    untrack(() => {
      if (el.clientHeight > 0) {
        viewportHeight = el.clientHeight;
      }
      lastContainerWidth = el.clientWidth;
      scrollTop = el.scrollTop;
    });
    rowsResizeObserver?.disconnect();
    rowsResizeObserver = new ResizeObserver((entries) => {
      for (const ent of entries) {
        if (ent.contentRect.height > 0) {
          viewportHeight = ent.contentRect.height;
        }
        const nextW = ent.contentRect.width;
        if (nextW > 0 && Math.abs(nextW - lastContainerWidth) > 2) {
          lastContainerWidth = nextW;
          if (measuredHeights.size > 0) {
            measuredHeights.clear();
            heightRevision++;
          }
        }
      }
    });
    rowsResizeObserver.observe(el);
    return () => {
      rowsResizeObserver?.disconnect();
      rowsResizeObserver = null;
    };
  });

  // Keep keyboard/workflow-selected row visible when `selectedDocId` moves outside viewport
  let prevScrolledDocId: number | null = null;
  $effect(() => {
    const sel = selectedDocId;
    if (sel === prevScrolledDocId) return;
    prevScrolledDocId = sel;
    if (sel === null || !rowsEl) return;
    untrack(() => {
      if (!rowsEl) return;
      const idx = documents.findIndex((d) => d.document_id === sel);
      if (idx < 0) return;
      const { offsets } = rowLayout;
      const rowTop = offsets[idx];
      const rowBottom = offsets[idx + 1];
      const curTop = rowsEl.scrollTop;
      const curBottom = curTop + viewportHeight;
      if (rowTop < curTop) {
        rowsEl.scrollTop = rowTop;
        scrollTop = rowTop;
      } else if (rowBottom > curBottom) {
        const nextTop = Math.max(0, rowBottom - viewportHeight);
        rowsEl.scrollTop = nextTop;
        scrollTop = nextTop;
      }
    });
  });

  onMount(() => {
    if (rowsEl && rowsEl.clientHeight > 0) {
      viewportHeight = rowsEl.clientHeight;
    }
  });

  onDestroy(() => {
    if (scrollRafId !== null) cancelAnimationFrame(scrollRafId);
    if (measureRafId !== null) cancelAnimationFrame(measureRafId);
    rowsResizeObserver?.disconnect();
    pendingMeasureNodes.clear();
  });
</script>

<div class="doc-list">
  <div class="list-header">
    <div class="list-header-top">
      <strong>{tr(lang, 'catalogHeader')} ({documents.length})</strong>
      <span
        class="hint"
        title={lang === 'en'
          ? 'Keyboard when focused: ↑/↓ or j/k navigate · Enter open · S star · V verify · R reading status'
          : 'Tastiera con focus: ↑/↓ o j/k scorri · Invio apri · S preferito · V verificato · R stato lettura'}
      >
        {tr(lang, 'catalogHint')}
      </span>
    </div>
    <div class="list-controls">
      <div class="seg-group" role="group" aria-label={lang === 'en' ? 'Filter document type' : 'Filtra tipo documento'}>
        <button
          type="button"
          class="seg-btn"
          class:active={workCategory === 'all'}
          onclick={() => onChangeWorkCategory?.('all')}
        >
          {tr(lang, 'filterAll')}
        </button>
        <button
          type="button"
          class="seg-btn"
          class:active={workCategory === 'paper'}
          onclick={() => onChangeWorkCategory?.('paper')}
        >
          {tr(lang, 'filterPapers')}
        </button>
        <button
          type="button"
          class="seg-btn"
          class:active={workCategory === 'book'}
          onclick={() => onChangeWorkCategory?.('book')}
        >
          {tr(lang, 'filterBooks')}
        </button>
      </div>

      <div
        class="seg-group check-filter-group"
        role="group"
        aria-label={lang === 'en' ? 'Filter by metadata check status' : 'Filtra per stato controllo metadati'}
      >
        <button
          type="button"
          class="seg-btn"
          class:active={verifiedFilter === 'all'}
          title={lang === 'en' ? 'Show checked and unchecked' : 'Mostra sia controllati sia da controllare'}
          onclick={() => onChangeVerifiedFilter?.('all')}
        >
          {tr(lang, 'filterAll')}
        </button>
        <button
          type="button"
          class="seg-btn"
          class:active={verifiedFilter === 'unverified'}
          title={lang === 'en'
            ? 'Show only documents whose metadata have not been checked yet'
            : 'Mostra solo i documenti con metadati non ancora checkati'}
          onclick={() =>
            onChangeVerifiedFilter?.(verifiedFilter === 'unverified' ? 'all' : 'unverified')}
        >
          {tr(lang, 'filterUnverified')}{#if unverifiedCount !== undefined && unverifiedCount > 0} ({unverifiedCount}){/if}
        </button>
        <button
          type="button"
          class="seg-btn verified-seg"
          class:active={verifiedFilter === 'verified'}
          title={lang === 'en'
            ? 'Show only checked & verified documents'
            : 'Mostra solo i documenti già controllati (✓)'}
          onclick={() =>
            onChangeVerifiedFilter?.(verifiedFilter === 'verified' ? 'all' : 'verified')}
        >
          <Icon name="check" size={11} />
          <span>{tr(lang, 'filterVerified')}</span>
        </button>
      </div>

      <div class="sort-controls">
        <select
          class="sort-select"
          aria-label={lang === 'en' ? 'Sort by' : 'Ordina per'}
          value={sortBy}
          onchange={(e) => onChangeSortBy?.((e.currentTarget as HTMLSelectElement).value as SortField)}
        >
          <option value="updated">{tr(lang, 'sortUpdated')}</option>
          <option value="last_opened">{lang === 'en' ? 'Last read' : 'Ultima lettura'}</option>
          <option value="title">{tr(lang, 'sortTitle')}</option>
          <option value="author">{tr(lang, 'sortAuthor')}</option>
          <option value="year">{tr(lang, 'sortYear')}</option>
        </select>
        <button
          type="button"
          class="sort-dir-btn"
          title={sortDir === 'asc' ? tr(lang, 'sortOrderAsc') : tr(lang, 'sortOrderDesc')}
          aria-label={sortDir === 'asc' ? tr(lang, 'sortOrderAsc') : tr(lang, 'sortOrderDesc')}
          onclick={() => onToggleSortDir?.()}
        >
          {#if sortDir === 'asc'}
            <Icon name="arrow-up" size={13} />
          {:else}
            <Icon name="arrow-down" size={13} />
          {/if}
        </button>
      </div>
    </div>
    {#if selectedDocIds.length >= 2}
      <div
        class="batch-bar"
        role="toolbar"
        aria-label={lang === 'en' ? 'Batch actions' : 'Azioni multiple'}
      >
        <span class="batch-count">{selectedDocIds.length} {tr(lang, 'batchSelectedCount')}</span>
        {#if onBatchAddTag}
          <button
            type="button"
            class="batch-btn"
            class:active={batchTagMode === 'add'}
            disabled={batchBusy}
            onclick={() => (batchTagMode = batchTagMode === 'add' ? 'none' : 'add')}
          >
            + Tag
          </button>
        {/if}
        {#if onBatchRemoveTag}
          <button
            type="button"
            class="batch-btn"
            class:active={batchTagMode === 'remove'}
            disabled={batchBusy}
            onclick={() => (batchTagMode = batchTagMode === 'remove' ? 'none' : 'remove')}
          >
            − Tag
          </button>
        {/if}
        {#if onBatchSetVerified}
          <button
            type="button"
            class="batch-btn ok"
            disabled={batchBusy}
            title={lang === 'en' ? 'Mark selected as verified' : 'Segna selezionati come verificati'}
            aria-label={lang === 'en' ? 'Mark selected as verified' : 'Segna selezionati come verificati'}
            onclick={() => runBatch(() => onBatchSetVerified(selectedDocIds, true))}
          >
            <Icon name="check" size={12} />
          </button>
          <button
            type="button"
            class="batch-btn"
            disabled={batchBusy}
            title={lang === 'en' ? 'Remove verified check from selected' : 'Rimuovi spunta verificato dai selezionati'}
            aria-label={lang === 'en' ? 'Remove verified check' : 'Rimuovi spunta verificato'}
            onclick={() => runBatch(() => onBatchSetVerified(selectedDocIds, false))}
          >
            <Icon name="x" size={12} />
          </button>
        {/if}
        {#if onBatchAddToCollection && collections.length > 0}
          <select
            class="batch-select"
            disabled={batchBusy}
            value=""
            onchange={(e) => {
              const cid = Number((e.currentTarget as HTMLSelectElement).value);
              (e.currentTarget as HTMLSelectElement).value = '';
              if (cid > 0) {
                void runBatch(() => onBatchAddToCollection(cid, selectedDocIds));
              }
            }}
          >
            <option value="">{lang === 'en' ? '+ Collection…' : '+ Collezione…'}</option>
            {#each collections as col (col.id)}
              <option value={String(col.id)}>{col.name}</option>
            {/each}
          </select>
        {/if}
        {#if onBatchExportBibtex}
          <button
            type="button"
            class="batch-btn"
            disabled={batchBusy}
            onclick={() => runBatch(() => onBatchExportBibtex(selectedDocIds))}
          >
            .bib
          </button>
        {/if}
        {#if onBatchExportCsv}
          <button
            type="button"
            class="batch-btn"
            disabled={batchBusy}
            onclick={() => runBatch(() => onBatchExportCsv(selectedDocIds))}
          >
            .csv
          </button>
        {/if}
        {#if onBatchEnqueueOcr}
          <button
            type="button"
            class="batch-btn"
            disabled={batchBusy}
            onclick={() => runBatch(() => onBatchEnqueueOcr(selectedDocIds))}
          >
            OCR
          </button>
        {/if}
        <button
          type="button"
          class="batch-clear"
          title={lang === 'en' ? 'Clear selection' : 'Deseleziona'}
          aria-label={lang === 'en' ? 'Clear selection' : 'Deseleziona'}
          onclick={() => {
            batchTagMode = 'none';
            onChangeSelectedDocIds?.([]);
          }}
        >
          <Icon name="x" size={13} />
        </button>
      </div>
      {#if batchTagMode !== 'none'}
        <form class="batch-tag-form" onsubmit={submitBatchTag}>
          <input
            type="text"
            placeholder={batchTagMode === 'add'
              ? lang === 'en'
                ? 'Tag to add…'
                : 'Tag da aggiungere…'
              : lang === 'en'
                ? 'Tag to remove…'
                : 'Tag da rimuovere…'}
            bind:value={batchTagInput}
          />
          <button type="submit" class="batch-btn primary" disabled={batchBusy || !batchTagInput.trim()}>
            {lang === 'en' ? 'Apply' : 'Applica'}
          </button>
        </form>
      {/if}
    {/if}
  </div>
  {#if documents.length === 0}
    <div class="empty">
      {tr(lang, 'emptyCatalog')}
    </div>
  {:else}
    <div
      class="rows"
      bind:this={rowsEl}
      role="listbox"
      tabindex="0"
      aria-label={tr(lang, 'catalogHeader')}
      aria-activedescendant={selectedDocId !== null ? `doc-row-${selectedDocId}` : undefined}
      onscroll={handleRowsScroll}
      onkeydown={handleListKeydown}
    >
      <div style="padding-top: {virtualWindow.topPad}px; padding-bottom: {virtualWindow.bottomPad}px;">
      {#each virtualWindow.items as doc (`${doc.document_id}-${doc.file_id}`)}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          id={`doc-row-${doc.document_id}`}
          use:measureRow={doc.document_id}
          class="doc-row"
          class:selected={doc.document_id === selectedDocId || selectedIdSet.has(doc.document_id)}
          class:multi-selected={selectedIdSet.size >= 2 && selectedIdSet.has(doc.document_id)}
          class:unavailable={!doc.is_available}
          role="option"
          aria-selected={doc.document_id === selectedDocId || selectedIdSet.has(doc.document_id)}
          tabindex="-1"
          onclick={(e) => handleRowClick(e, doc)}
          ondblclick={() => onOpenDoc(doc)}
          oncontextmenu={(e) => {
            e.preventDefault();
            onSelectDoc(doc);
            onContextMenu(e, doc);
          }}
        >
          <div class="doc-title">
            {#if onToggleStarred}
              <button
                type="button"
                class="star-btn"
                class:starred={Boolean(doc.is_starred)}
                title={doc.is_starred
                  ? lang === 'en'
                    ? 'Remove from starred'
                    : 'Rimuovi dai preferiti'
                  : lang === 'en'
                    ? 'Add to starred'
                    : 'Aggiungi ai preferiti'}
                aria-label={doc.is_starred
                  ? lang === 'en'
                    ? 'Remove from starred'
                    : 'Rimuovi dai preferiti'
                  : lang === 'en'
                    ? 'Add to starred'
                    : 'Aggiungi ai preferiti'}
                ondblclick={(e) => e.stopPropagation()}
                onclick={(e) => {
                  e.stopPropagation();
                  onToggleStarred(doc.document_id, !doc.is_starred);
                }}
              >
                <Icon name={doc.is_starred ? 'star-filled' : 'star'} size={13} />
              </button>
            {/if}
            {#if showVerifyControl}
              {#if onToggleVerified}
                <button
                  type="button"
                  class="verify-btn"
                  class:checked={Boolean(doc.metadata_verified)}
                  title={doc.metadata_verified
                    ? tr(lang, 'unmarkVerifiedTip')
                    : tr(lang, 'markVerifiedTip')}
                  aria-label={doc.metadata_verified
                    ? tr(lang, 'unmarkVerifiedTip')
                    : tr(lang, 'markVerifiedTip')}
                  ondblclick={(e) => e.stopPropagation()}
                  onclick={(e) => {
                    e.stopPropagation();
                    onToggleVerified(doc.document_id, !doc.metadata_verified);
                  }}
                >
                  <Icon name="check" size={11} strokeWidth={2.4} />
                </button>
              {:else if doc.metadata_verified}
                <span class="verified-dot" title={tr(lang, 'unmarkVerifiedTip')}>
                  <Icon name="check" size={10} strokeWidth={2.5} />
                </span>
              {/if}
            {/if}
            <span class="fmt-badge">{doc.format.toUpperCase()}</span>
            {#if doc.work_type === 'book'}
              <span class="book-badge">{tr(lang, 'bookBadge')}</span>
            {/if}
            {#if doc.reading_status === 'reading'}
              <span class="read-dot reading" title={tr(lang, 'statusReading')}></span>
            {:else if doc.reading_status === 'read'}
              <span class="read-badge read" title={tr(lang, 'statusRead')}>
                <Icon name="check" size={11} strokeWidth={2.4} />
              </span>
            {/if}
            <span class="title-text">{doc.title}</span>
            {#if doc.msc_primary}
              {#if doc.msc_primary_status === 'proposed'}
                <span
                  class="msc-badge proposed"
                  title={lang === 'en'
                    ? 'Proposed MSC2020 classification via k-NN (pending confirmation)'
                    : 'Classificazione MSC2020 proposta tramite k-NN (da confermare)'}
                >
                  MSC {doc.msc_primary}?
                </span>
                {#if onConfirmMsc}
                  <button
                    class="msc-act ok"
                    title={lang === 'en' ? `Confirm MSC ${doc.msc_primary}` : `Conferma MSC ${doc.msc_primary}`}
                    aria-label={lang === 'en' ? `Confirm MSC ${doc.msc_primary}` : `Conferma MSC ${doc.msc_primary}`}
                    onclick={(e) => {
                      e.stopPropagation();
                      onConfirmMsc(doc.document_id, doc.msc_primary);
                    }}
                  >
                    <Icon name="check" size={11} strokeWidth={2.2} />
                  </button>
                {/if}
                {#if onRejectMsc}
                  <button
                    class="msc-act no"
                    title={lang === 'en' ? 'Reject MSC proposal' : 'Rifiuta proposta MSC'}
                    aria-label={lang === 'en' ? 'Reject MSC proposal' : 'Rifiuta proposta MSC'}
                    onclick={(e) => {
                      e.stopPropagation();
                      onRejectMsc(doc.document_id);
                    }}
                  >
                    <Icon name="x" size={11} strokeWidth={2.2} />
                  </button>
                {/if}
              {:else}
                <span class="msc-badge" title={lang === 'en' ? 'Primary MSC2020' : 'MSC2020 primaria'}>
                  {doc.msc_primary}
                </span>
              {/if}
            {/if}
            {#if !doc.is_available}
              <span class="offline-badge">{lang === 'en' ? 'Unavailable' : 'Non disponibile'}</span>
            {:else if doc.index_state === 'encrypted' || doc.index_state === 'corrupt'}
              <span class="err-badge">{doc.index_state}</span>
            {:else if !doc.has_text_layer && (doc.index_state === 'bm25_done' || doc.index_state === 'ready')}
              <span
                class="scan-badge"
                title={lang === 'en'
                  ? 'Scanned file without text layer (right-click → Run OCR)'
                  : 'File scansionato senza livello di testo (tasto destro → Esegui OCR)'}
              >
                {lang === 'en' ? 'Scanned' : 'Scansione'}
              </span>
            {:else if doc.ocr_status === 'done'}
              <span
                class="ocr-badge"
                title={lang === 'en' ? 'Text indexed via Tesseract OCR' : 'Testo indicizzato via Tesseract OCR'}
              >
                OCR
              </span>
            {/if}
            {#if doc.is_available}
              <button
                type="button"
                class="open-row-btn"
                title={lang === 'en' ? 'Open in internal viewer' : 'Apri nel visualizzatore interno'}
                onclick={(e) => {
                  e.stopPropagation();
                  onOpenDoc(doc);
                }}
              >
                {lang === 'en' ? 'Open' : 'Apri'}
              </button>
            {/if}
          </div>
          {#if doc.authors_summary || doc.year || doc.page_count}
            <div class="doc-bib">
              {#if doc.authors_summary || doc.year}
                <span>
                  {doc.authors_summary || (lang === 'en' ? 'Unknown author' : 'Autore sconosciuto')}
                </span>
                {#if doc.year}
                  <span> · {doc.year}</span>
                {/if}
              {/if}
              {#if doc.page_count}
                <span class="doc-pages">{#if doc.authors_summary || doc.year} · {/if}{doc.page_count} pp.</span>
              {/if}
            </div>
          {/if}
        </div>
      {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .doc-list {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
  }
  .list-header {
    padding: 7px 10px;
    border-bottom: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .list-header-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .list-controls {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    flex-wrap: wrap;
  }
  .seg-group {
    display: inline-flex;
    align-items: center;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 1px;
    gap: 1px;
  }
  .seg-btn {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border: none;
    background: transparent;
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 5px;
    cursor: pointer;
    line-height: 1.35;
  }
  .seg-btn:hover {
    color: var(--text);
  }
  .seg-btn.active {
    background: var(--accent-solid);
    color: var(--accent-fg);
  }
  .seg-btn.verified-seg.active {
    background: var(--success);
    color: #ffffff;
  }
  .verify-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 17px;
    height: 17px;
    padding: 0;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: transparent;
    line-height: 1;
    cursor: pointer;
    flex-shrink: 0;
    transition: border-color 0.12s, background 0.12s, color 0.12s;
  }
  .doc-row:hover .verify-btn:not(.checked) {
    color: var(--text-muted);
    border-color: var(--success-border);
  }
  .verify-btn:hover:not(.checked) {
    color: var(--success) !important;
    border-color: var(--success) !important;
    background: var(--success-soft);
  }
  .verify-btn.checked {
    background: var(--success);
    border-color: var(--success);
    color: #ffffff;
  }
  .verify-btn.checked:hover {
    filter: brightness(0.92);
  }
  .verified-dot {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    border-radius: 4px;
    background: var(--success);
    color: #ffffff;
    flex-shrink: 0;
  }
  .sort-controls {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
  }
  .sort-select {
    font-size: 11px;
    padding: 2px 6px;
    height: 24px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }
  .sort-dir-btn {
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
    cursor: pointer;
    flex-shrink: 0;
  }
  .sort-dir-btn:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
  }
  .book-badge {
    font-size: var(--list-badge-size);
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--book-soft);
    color: var(--book);
    border: 1px solid var(--book-border);
    flex-shrink: 0;
  }
  .hint {
    font-size: 11px;
    color: var(--text-muted);
  }
  .rows {
    overflow-y: auto;
    flex: 1;
    contain: content;
  }
  .rows:focus {
    outline: none;
  }
  .rows:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .doc-row {
    padding: var(--list-item-pad-y) var(--list-item-pad-x);
    border-bottom: 1px solid var(--border-subtle);
    cursor: pointer;
  }
  .doc-row:hover {
    background: var(--bg-muted);
  }
  .doc-row.selected {
    background: var(--accent-soft);
  }
  .doc-bib {
    margin-top: var(--list-item-gap);
    font-size: var(--list-meta-size);
    line-height: 1.25;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .doc-pages {
    color: var(--text-muted);
  }
  .doc-row.unavailable {
    opacity: 0.65;
  }
  .doc-title {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: var(--list-title-size);
    line-height: var(--list-title-lh);
    font-weight: 500;
  }
  .title-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .open-row-btn {
    margin-left: auto;
    font-size: var(--list-badge-size);
    padding: 1px 6px;
    border-radius: 4px;
    flex-shrink: 0;
    opacity: 0.78;
  }
  .doc-row:hover .open-row-btn,
  .doc-row.selected .open-row-btn {
    opacity: 1;
    border-color: var(--accent);
  }
  .fmt-badge {
    font-size: var(--list-badge-size);
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--accent-soft);
    color: var(--accent);
    flex-shrink: 0;
  }
  .msc-badge {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: var(--list-badge-size);
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--indigo-soft);
    color: var(--indigo);
    border: 1px solid var(--indigo-border);
    flex-shrink: 0;
  }
  .msc-badge.proposed {
    background: var(--warn-soft);
    color: var(--warn-text);
    border: 1px dashed var(--warn-border);
  }
  .msc-act {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    border-radius: 4px;
    cursor: pointer;
    flex-shrink: 0;
  }
  .msc-act.ok {
    color: var(--success);
    border-color: var(--success-border);
    background: var(--success-soft);
  }
  .msc-act.no {
    color: var(--danger);
    border-color: var(--danger-border);
    background: var(--danger-soft);
  }
  .offline-badge {
    font-size: var(--list-badge-size);
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--warn-soft);
    color: var(--warn-text);
    flex-shrink: 0;
  }
  .err-badge {
    font-size: var(--list-badge-size);
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--danger-soft);
    color: var(--danger-text);
    flex-shrink: 0;
  }
  .scan-badge {
    font-size: var(--list-badge-size);
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--warn-soft);
    color: var(--warn-text);
    flex-shrink: 0;
  }
  .ocr-badge {
    font-size: var(--list-badge-size);
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--success-soft);
    color: var(--success-text);
    flex-shrink: 0;
  }
  .empty {
    padding: 20px;
    color: var(--text-muted);
  }
  .batch-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    padding: 5px 7px;
    border-radius: 6px;
    background: var(--accent-soft);
    border: 1px solid var(--accent-border);
  }
  .batch-count {
    font-size: 11px;
    font-weight: 700;
    color: var(--accent);
    margin-right: 4px;
  }
  .batch-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 11px;
    padding: 2px 7px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    cursor: pointer;
  }
  .batch-btn.ok {
    color: var(--success);
    border-color: var(--success-border);
    background: var(--success-soft);
  }
  .batch-btn.active {
    border-color: var(--accent);
    color: var(--accent);
  }
  .batch-select {
    font-size: 11px;
    height: 23px;
    padding: 1px 4px;
    border-radius: 5px;
  }
  .batch-clear {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    margin-left: auto;
    border: none;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    padding: 2px 4px;
  }
  .batch-tag-form {
    display: flex;
    gap: 4px;
  }
  .batch-tag-form input {
    flex: 1;
    height: 24px;
    font-size: 11.5px;
    padding: 2px 6px;
  }
  .doc-row.multi-selected {
    box-shadow: inset 3px 0 0 var(--accent);
  }
  .star-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    background: transparent;
    padding: 1px;
    color: var(--text-muted);
    opacity: 0.28;
    cursor: pointer;
    flex-shrink: 0;
  }
  .doc-row:hover .star-btn,
  .star-btn.starred {
    opacity: 1;
  }
  .star-btn.starred {
    color: var(--amber);
  }
  .read-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .read-dot.reading {
    background: var(--accent);
  }
  .read-badge {
    display: inline-flex;
    align-items: center;
    flex-shrink: 0;
  }
  .read-badge.read {
    color: var(--success);
  }
</style>
