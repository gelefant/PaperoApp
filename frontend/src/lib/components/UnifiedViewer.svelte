<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from 'svelte';
  import type { PDFDocumentProxy, PDFPageProxy, RenderTask } from 'pdfjs-dist';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { save as saveFileDialog } from '@tauri-apps/plugin-dialog';
  import { api } from '../api';
  import { tr, type Lang } from '../i18n';
  import Icon from './Icon.svelte';
  import { createPdfRangeTransport, loadPdfJs, type PdfJsModule } from '../pdfjsLoader';
  import {
    djvuSpansToPositionedItems,
    findMatchesInPositionedItems,
    pdfTextContentToPositionedItems,
    type InDocSearchMatch,
    type PositionedTextItem,
  } from '../inDocSearch';
  import type {
    CitationLinkItem,
    DocLlmScope,
    ExtractedSpan,
    FileAnnotation,
    FilePageInfo,
    FileStatementItem,
    FileViewerInfo,
    InkColor,
    InkStroke,
    LlmProvider,
    NormalizedRect,
    OutlineItem,
    TextNoteFontFamily,
    TextNoteStyle,
    ViewerTargetPassage,
  } from '../types';
  import {
    computeCenteredScrollTop,
    computePassageCenterFraction,
    resolveGoToPage,
  } from '../viewerUtils';
  import {
    cropSourceElementToPngDataUrl,
    extractBibEntryNearViewportY,
    normalizeDragRect,
    type PositionedLineToken,
  } from '../viewerSnipUtils';
  import {
    DEFAULT_TEXT_BOX_H,
    DEFAULT_TEXT_BOX_W,
    INK_COLORS,
    MIN_TEXT_BOX_H,
    MIN_TEXT_BOX_W,
    type TextBoxCorner,
    canonicalRectToViewportRect,
    computeCornerResizedRect,
    computeMovedRect,
    computeStrokesBoundingRect,
    extractExactTextUnderStrokes,
    findInkAnnotationsToMerge,
    hitTestStrokesForErase,
    nextInkStrokeId,
    renderInkPreviewDataUrl,
    resolveVisualNoteRect,
    simplifyStrokePoints,
    strokeToViewportSvgPath,
    unionRects,
    viewportRectToCanonicalRect,
    viewportToCanonicalPoint,
  } from '../viewerInkUtils';
  import {
    mergeCollinearClientRects,
    onTextSelectionDragEnd,
    wasTextSelectionDragJustEnded,
  } from '../textLayerSelection';
  import ViewerAnnotationsPane from './ViewerAnnotationsPane.svelte';
  import ViewerAskPanel from './ViewerAskPanel.svelte';
  import ViewerInkToolbar from './ViewerInkToolbar.svelte';
  import ViewerSnipPopover from './ViewerSnipPopover.svelte';
  import ViewerStatementsPane from './ViewerStatementsPane.svelte';
  import DjvuPageSurface from './viewer/DjvuPageSurface.svelte';
  import PdfPageSurface from './viewer/PdfPageSurface.svelte';
  import ViewerInkLayer from './viewer/ViewerInkLayer.svelte';
  import ViewerLinkPreview from './viewer/ViewerLinkPreview.svelte';
  import ViewerSelectionPopover from './viewer/ViewerSelectionPopover.svelte';
  import ViewerToolbar from './viewer/ViewerToolbar.svelte';
  import type {
    ActiveTextBoxState,
    InkSize,
    InkTool,
    LinkPreviewState,
    PageColorMode,
    SelectionPopoverState,
    TextBoxTransformState,
    TextCreateDragState,
    ViewerSidebarMode,
    ViewerZoomMode,
  } from './viewer/viewerTypes';

  const THUMB_ROW_HEIGHT = 176;
  const DJVU_IMG_CACHE_LIMIT = 28;
  const DJVU_SPANS_CACHE_LIMIT = 64;
  const COLOR_MODE_STORAGE_KEY = 'papero_viewer_color_mode';

  function loadSavedColorMode(): PageColorMode {
    try {
      const v = localStorage.getItem(COLOR_MODE_STORAGE_KEY);
      if (v === 'sepia' || v === 'night') return v;
    } catch {
      // Ignore storage restrictions
    }
    return 'normal';
  }

  function toUint8Array(raw: unknown): Uint8Array<ArrayBuffer> {
    if (raw instanceof ArrayBuffer) {
      return new Uint8Array(raw);
    }
    if (raw instanceof Uint8Array) {
      if (
        raw.buffer instanceof ArrayBuffer &&
        raw.byteOffset === 0 &&
        raw.byteLength === raw.buffer.byteLength
      ) {
        return raw as Uint8Array<ArrayBuffer>;
      }
      const copy = new ArrayBuffer(raw.byteLength);
      const out = new Uint8Array(copy);
      out.set(raw);
      return out;
    }
    if (ArrayBuffer.isView(raw)) {
      const copy = new ArrayBuffer(raw.byteLength);
      const out = new Uint8Array(copy);
      out.set(new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength));
      return out;
    }
    if (Array.isArray(raw)) {
      const buf = new ArrayBuffer(raw.length);
      const out = new Uint8Array(buf);
      out.set(raw);
      return out;
    }
    throw new Error('Invalid IPC binary payload');
  }


  interface Props {
    lang?: Lang;
    fileId: number;
    targetPage?: number;
    explicitPageJump?: boolean;
    highlightRects?: NormalizedRect[];
    matches?: ViewerTargetPassage[];
    activeMatchIndex?: number;
    isKeyboardActive?: boolean;
    llmProvider?: LlmProvider;
    onSelectMatchIndex?: (idx: number) => void;
    onOpenExternal?: (fileId: number, pageOrd: number) => void;
    onOpenLibraryDoc?: (doc: CitationLinkItem, inSplit: boolean) => void;
    onConsentAccepted?: (provider: LlmProvider) => void;
    onAnnotationsChanged?: () => void;
    onStatusMessage?: (msg: string) => void;
    onPageChange?: (pageOrd: number) => void;
  }

  let {
    lang = 'it',
    fileId,
    targetPage = 1,
    explicitPageJump = false,
    highlightRects = [],
    matches = [],
    activeMatchIndex = 0,
    isKeyboardActive = true,
    llmProvider = 'disabled',
    onSelectMatchIndex,
    onOpenExternal,
    onOpenLibraryDoc,
    onConsentAccepted,
    onAnnotationsChanged,
    onStatusMessage,
    onPageChange,
  }: Props = $props();

  let info = $state.raw<FileViewerInfo | null>(null);
  let pdfjsMod = $state.raw<PdfJsModule | null>(null);
  let pdfDoc = $state.raw<PDFDocumentProxy | null>(null);
  let loadError = $state<string | null>(null);
  let loading = $state(true);

  let zoomMode = $state<ViewerZoomMode>('fit-width');
  let customZoom = $state(1.0);
  let rotationDeg = $state(0);
  let spreadMode = $state(false);
  let colorMode = $state<PageColorMode>(loadSavedColorMode());
  let showViewPopover = $state(false);

  let sidebarMode = $state<ViewerSidebarMode>('none');
  let goToInput = $state('1');
  let currentPage = $state(1);

  // Per-tab jump history (Alt+Left / Alt+Right)
  let jumpBackStack = $state<number[]>([]);
  let jumpForwardStack = $state<number[]>([]);

  // Find in document (Cmd/Ctrl+F) with visual highlight boxes
  let findBarOpen = $state(false);
  let docSearchQuery = $state('');
  let docSearchMatches = $state.raw<InDocSearchMatch[]>([]);
  let docSearchIdx = $state(0);
  let searchingDoc = $state(false);
  let findInputEl: HTMLInputElement | undefined = $state();

  // Annotations (non-destructive highlights, bookmarks, notes) & detected statements
  let annotations = $state.raw<FileAnnotation[]>([]);
  let statements = $state.raw<FileStatementItem[]>([]);
  let statementsLoading = $state(false);
  let hideAnnotations = $state(false);
  let selectionPopover = $state<SelectionPopoverState | null>(null);

  // Area Snip tool (⇧⌘S): visual formula/diagram/region capture + optional Vision LaTeX
  let snipMode = $state(false);
  let snipDrag = $state<{
    pageOrd: number;
    startX: number;
    startY: number;
    curX: number;
    curY: number;
    slotW: number;
    slotH: number;
  } | null>(null);
  let snipPopover = $state<{
    pageOrd: number;
    rect: NormalizedRect;
    imageDataUrl: string;
    x: number;
    y: number;
  } | null>(null);

  type InkHistoryAction = {
    kind: 'draw';
    pageOrd: number;
    stroke: InkStroke;
  };
  const INK_FLUSH_DELAY_MS = 900;

  let inkMode = $state(false);
  let inkTool = $state<InkTool>('pen');
  let inkColor = $state<InkColor>('ink');
  let inkSize = $state<InkSize>('medium');
  let textFontFamily = $state<TextNoteFontFamily>('sans');
  let textFontSizePt = $state<number>(12);
  let inkTouchScrolls = $state(true);

  let selectedTextBoxId = $state<number | null>(null);
  let activeTextBox = $state<ActiveTextBoxState | null>(null);
  let textCreateDrag = $state<TextCreateDragState | null>(null);
  let boxTransform = $state<TextBoxTransformState | null>(null);
  let pendingInkByPage = $state<Record<number, InkStroke[]>>({});
  let activeInkStroke = $state<{
    pageOrd: number;
    pointerId: number;
    stroke: InkStroke;
  } | null>(null);
  let activeEraser = $state<{
    pageOrd: number;
    pointerId: number;
    lastCanonical: [number, number];
    erasedIds: Set<string>;
    touchedAnnIds: Set<number>;
  } | null>(null);
  let erasedPreviewIds = $state<Set<string>>(new Set());
  let inkUndoStack = $state<InkHistoryAction[]>([]);
  let inkRedoStack = $state<InkHistoryAction[]>([]);
  const inkFlushTimers = new Map<number, ReturnType<typeof setTimeout>>();
  let inkSavingPromise: Promise<void> = Promise.resolve();
  let unlistenAnnotationUpdated: UnlistenFn | null = null;

  // Hover micro-preview for internal PDF links (\ref, \cite, equations, TOC) + inter-document library bridge
  let linkPreview = $state<LinkPreviewState | null>(null);
  let linkHoverShowTimer: ReturnType<typeof setTimeout> | null = null;
  let linkHoverHideTimer: ReturnType<typeof setTimeout> | null = null;
  let linkPreviewSeq = 0;
  const linkPreviewCache = new Map<
    string,
    { url: string; w: number; h: number; matchedDoc: CitationLinkItem | null }
  >();

  // Ask this document slide-over (visible ONLY when llmProvider !== 'disabled')
  let askOpen = $state(false);
  let askInitialScope = $state<DocLlmScope>('document');
  let askSelectionText = $state('');

  let shellEl: HTMLDivElement | undefined = $state();
  let scrollEl: HTMLDivElement | undefined = $state();
  let pageInputEl: HTMLInputElement | undefined = $state();
  let thumbSidebarEl: HTMLElement | undefined = $state();
  let containerWidth = $state(760);
  let containerHeight = $state(640);
  let scrollTop = $state(0);
  let thumbScrollTop = $state(0);
  let thumbViewportHeight = $state(600);

  let djvuSpansCache = $state.raw<Record<number, ExtractedSpan[]>>({});
  let djvuImgUrls = $state.raw<Record<string, string>>({});
  const djvuImgOrder: string[] = [];
  const djvuSpansOrder: number[] = [];
  const djvuInFlight = new Set<string>();
  const djvuSpansInFlight = new Set<number>();
  const pdfSearchItemsCache = new Map<string, PositionedTextItem[]>();
  const pdfOcrSpansCache = new Map<number, ExtractedSpan[]>();
  let textBoxPatchPromise: Promise<void> = Promise.resolve();

  let destroyed = false;
  let loadSeq = 0;
  let docSearchSeq = 0;
  let scrollRafId: number | null = null;
  let readingStateSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let readingStateInitialized = false;
  let activeLoadingTask: { destroy?: () => Promise<void> | void } | null = null;

  let pdfDefaultSize = $state<{ w: number; h: number }>({ w: 612, h: 792 });

  const pageCount = $derived(info?.page_count || pdfDoc?.numPages || 0);

  const pageDimsByOrd = $derived.by(() => {
    const map = new Map<number, { w: number; h: number }>();
    if (info?.pages) {
      for (const p of info.pages) {
        if (p.width_pts > 0 && p.height_pts > 0) {
          map.set(p.page_ord, { w: p.width_pts, h: p.height_pts });
        }
      }
    }
    return map;
  });

  const isCurrentPageBookmarked = $derived(
    annotations.some((a) => a.kind === 'bookmark' && a.page_ord === currentPage)
  );

  const annotationsByPage = $derived.by(() => {
    const map = new Map<number, FileAnnotation[]>();
    for (const a of annotations) {
      if (a.rects.length === 0) continue;
      let list = map.get(a.page_ord);
      if (!list) {
        list = [];
        map.set(a.page_ord, list);
      }
      list.push(a);
    }
    return map;
  });

  // Memoize saved & pending ink SVG paths so 120-240Hz live stylus pointermove never recomputes them
  const savedInkPathsByPage = $derived.by(() => {
    const rot = rotationDeg;
    const map = new Map<
      number,
      Array<{ id: string; d: string; color: string; widthNorm: number; isHighlighter: boolean }>
    >();
    for (const a of annotations) {
      if (a.kind !== 'ink' || !a.strokes?.length) continue;
      let list = map.get(a.page_ord);
      if (!list) {
        list = [];
        map.set(a.page_ord, list);
      }
      for (const st of a.strokes) {
        list.push({
          id: st.id,
          d: strokeToViewportSvgPath(st, rot),
          color: st.color,
          widthNorm: st.width_norm,
          isHighlighter: st.tool === 'highlighter',
        });
      }
    }
    return map;
  });

  const pendingInkPathsByPage = $derived.by(() => {
    const rot = rotationDeg;
    const map = new Map<
      number,
      Array<{ id: string; d: string; color: string; widthNorm: number; isHighlighter: boolean }>
    >();
    for (const [pgKey, strokes] of Object.entries(pendingInkByPage)) {
      const pg = Number(pgKey);
      if (!strokes?.length) continue;
      map.set(
        pg,
        strokes.map((st) => ({
          id: st.id,
          d: strokeToViewportSvgPath(st, rot),
          color: st.color,
          widthNorm: st.width_norm,
          isHighlighter: st.tool === 'highlighter',
        }))
      );
    }
    return map;
  });

  const searchMatchesByPage = $derived.by(() => {
    const map = new Map<number, Array<{ rect: NormalizedRect; active: boolean }>>();
    for (let i = 0; i < docSearchMatches.length; i++) {
      const m = docSearchMatches[i];
      const active = i === docSearchIdx;
      let list = map.get(m.pageOrd);
      if (!list) {
        list = [];
        map.set(m.pageOrd, list);
      }
      for (const r of m.rects) {
        list.push({ rect: r, active });
      }
    }
    return map;
  });

  function setColorMode(mode: PageColorMode) {
    colorMode = mode;
    try {
      localStorage.setItem(COLOR_MODE_STORAGE_KEY, mode);
    } catch {
      // Ignore storage error
    }
  }

  function revokeAllDjvuUrls() {
    for (const u of Object.values(djvuImgUrls)) {
      URL.revokeObjectURL(u);
    }
    djvuImgUrls = {};
    djvuImgOrder.length = 0;
    djvuInFlight.clear();
  }

  function rotatedDims(dims: { w: number; h: number }, rot: number): { w: number; h: number } {
    return rot % 180 !== 0 ? { w: dims.h, h: dims.w } : dims;
  }

  function pageBaseDims(pageOrd: number): { w: number; h: number } {
    return rotatedDims(pageDimsByOrd.get(pageOrd) ?? pdfDefaultSize, rotationDeg);
  }

  function effectiveScaleForPage(pageOrd: number): number {
    const { w, h } = pageBaseDims(pageOrd);
    const spreadDiv = spreadMode ? 2 : 1;
    const availW = Math.max(180, (containerWidth - (spreadMode ? 64 : 48)) / spreadDiv);
    const availH = Math.max(240, containerHeight - 36);
    if (zoomMode === 'fit-width') return availW / w;
    if (zoomMode === 'fit-page') return Math.min(availW / w, availH / h);
    return customZoom;
  }

  interface PageSlot {
    pageOrd: number;
    top: number;
    leftPx: number;
    width: number;
    height: number;
    scale: number;
  }

  const pageSlots = $derived.by(() => {
    const count = pageCount;
    const dimsMap = pageDimsByOrd;
    const defSize = pdfDefaultSize;
    const rot = rotationDeg;
    const twoUp = spreadMode;
    const stageW = Math.max(320, containerWidth);
    const gapX = 14;
    const availW = twoUp
      ? Math.max(180, (stageW - 48 - gapX) / 2)
      : Math.max(240, stageW - 48);
    const availH = Math.max(240, containerHeight - 36);
    const mode = zoomMode;
    const cZoom = customZoom;

    const slots: PageSlot[] = new Array(count);
    let y = 12;

    if (!twoUp) {
      for (let p = 1; p <= count; p++) {
        const dims = rotatedDims(dimsMap.get(p) ?? defSize, rot);
        const scale =
          mode === 'fit-width'
            ? availW / dims.w
            : mode === 'fit-page'
              ? Math.min(availW / dims.w, availH / dims.h)
              : cZoom;
        const pxW = Math.round(dims.w * scale);
        const pxH = Math.round(dims.h * scale);
        const leftPx = Math.max(16, Math.round((stageW - pxW) / 2));
        slots[p - 1] = { pageOrd: p, top: y, leftPx, width: pxW, height: pxH, scale };
        y += pxH + 16;
      }
    } else {
      for (let p = 1; p <= count; p += 2) {
        const d1 = rotatedDims(dimsMap.get(p) ?? defSize, rot);
        const s1 =
          mode === 'fit-width'
            ? availW / d1.w
            : mode === 'fit-page'
              ? Math.min(availW / d1.w, availH / d1.h)
              : cZoom;
        const w1 = Math.round(d1.w * s1);
        const h1 = Math.round(d1.h * s1);

        if (p + 1 <= count) {
          const d2 = rotatedDims(dimsMap.get(p + 1) ?? defSize, rot);
          const s2 =
            mode === 'fit-width'
              ? availW / d2.w
              : mode === 'fit-page'
                ? Math.min(availW / d2.w, availH / d2.h)
                : cZoom;
          const w2 = Math.round(d2.w * s2);
          const h2 = Math.round(d2.h * s2);
          const rowW = w1 + gapX + w2;
          const startX = Math.max(16, Math.round((stageW - rowW) / 2));
          slots[p - 1] = { pageOrd: p, top: y, leftPx: startX, width: w1, height: h1, scale: s1 };
          slots[p] = {
            pageOrd: p + 1,
            top: y,
            leftPx: startX + w1 + gapX,
            width: w2,
            height: h2,
            scale: s2,
          };
          y += Math.max(h1, h2) + 16;
        } else {
          const leftPx = Math.max(16, Math.round((stageW - w1) / 2));
          slots[p - 1] = { pageOrd: p, top: y, leftPx, width: w1, height: h1, scale: s1 };
          y += h1 + 16;
        }
      }
    }
    return { slots, totalHeight: y };
  });

  function findFirstSlotAtOrBelow(slots: PageSlot[], targetY: number): number {
    let lo = 0;
    let hi = slots.length - 1;
    let ans = slots.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >>> 1;
      if (slots[mid].top + slots[mid].height >= targetY) {
        ans = mid;
        hi = mid - 1;
      } else {
        lo = mid + 1;
      }
    }
    return ans;
  }

  const visibleRange = $derived.by(() => {
    const slots = pageSlots.slots;
    if (!slots.length) return { start: 1, end: 0 };
    const viewTop = scrollTop;
    const viewBottom = scrollTop + containerHeight;
    const firstIdx = findFirstSlotAtOrBelow(slots, viewTop);
    const first = slots[firstIdx].pageOrd;
    let last = slots.length;
    for (let i = firstIdx; i < slots.length; i++) {
      if (slots[i].top > viewBottom) {
        last = Math.max(first, slots[i].pageOrd - 1);
        break;
      }
    }
    const pad = spreadMode ? 4 : 2;
    return {
      start: Math.max(1, first - pad),
      end: Math.min(slots.length, last + pad),
    };
  });

  const visibleSlots = $derived.by(() => {
    const { start, end } = visibleRange;
    if (end < start) return [];
    return pageSlots.slots.slice(start - 1, end);
  });

  const thumbWindow = $derived.by(() => {
    const total = pageCount;
    if (sidebarMode !== 'thumbnails' || total <= 0) {
      return { pages: [] as number[], topPad: 0, bottomPad: 0, start: 1, end: 0 };
    }
    const firstIdx = Math.max(0, Math.floor(thumbScrollTop / THUMB_ROW_HEIGHT) - 6);
    const visibleCount = Math.ceil(thumbViewportHeight / THUMB_ROW_HEIGHT) + 12;
    const endIdx = Math.min(total, firstIdx + visibleCount);
    const pages: number[] = [];
    for (let p = firstIdx + 1; p <= endIdx; p++) {
      pages.push(p);
    }
    return {
      pages,
      topPad: firstIdx * THUMB_ROW_HEIGHT,
      bottomPad: Math.max(0, (total - endIdx) * THUMB_ROW_HEIGHT),
      start: firstIdx + 1,
      end: endIdx,
    };
  });

  function scheduleReadingStateSave(touchOpened = false) {
    if (!readingStateInitialized || destroyed || !info) return;
    if (readingStateSaveTimer) clearTimeout(readingStateSaveTimer);
    const fid = fileId;
    const patch = {
      last_page_ord: currentPage,
      zoom_mode: zoomMode,
      custom_zoom: customZoom,
      rotation_deg: rotationDeg,
      touch_opened: touchOpened,
    };
    readingStateSaveTimer = setTimeout(() => {
      readingStateSaveTimer = null;
      if (!destroyed) {
        void api.upsertReadingState(fid, patch).catch(() => {});
      }
    }, 650);
  }

  function flushReadingStateNow() {
    if (!readingStateInitialized || !info) return;
    if (readingStateSaveTimer) {
      clearTimeout(readingStateSaveTimer);
      readingStateSaveTimer = null;
    }
    void api
      .upsertReadingState(fileId, {
        last_page_ord: currentPage,
        zoom_mode: zoomMode,
        custom_zoom: customZoom,
        rotation_deg: rotationDeg,
        touch_opened: false,
      })
      .catch(() => {});
  }

  function handleViewportScroll() {
    selectionPopover = null;
    snipPopover = null;
    clearLinkPreviewTimers();
    linkPreview = null;
    if (scrollRafId !== null) return;
    scrollRafId = requestAnimationFrame(() => {
      scrollRafId = null;
      if (!scrollEl || destroyed) return;
      scrollTop = scrollEl.scrollTop;
      const slots = pageSlots.slots;
      if (!slots.length) return;
      const mid = scrollTop + containerHeight * 0.35;
      const idx = findFirstSlotAtOrBelow(slots, mid);
      const pg = slots[idx]?.pageOrd ?? 1;
      if (currentPage !== pg) {
        currentPage = pg;
        onPageChange?.(pg);
        scheduleReadingStateSave(false);
      }
      if (document.activeElement !== pageInputEl) {
        const nextStr = String(pg);
        if (goToInput !== nextStr) {
          goToInput = nextStr;
        }
      }
    });
  }

  function handleThumbSidebarScroll() {
    if (!thumbSidebarEl) return;
    thumbScrollTop = thumbSidebarEl.scrollTop;
    if (thumbSidebarEl.clientHeight > 0) {
      thumbViewportHeight = thumbSidebarEl.clientHeight;
    }
  }

  export async function scrollToPage(pageOrd: number, rects: NormalizedRect[] = []) {
    await tick();
    if (!scrollEl || destroyed) return;
    const clamped = Math.max(1, Math.min(pageCount || 1, pageOrd));
    const slot = pageSlots.slots[clamped - 1];
    if (!slot) return;
    const centerFrac = rects.length > 0 ? computePassageCenterFraction(rects) : 0.08;
    const targetTop =
      rects.length > 0
        ? computeCenteredScrollTop(slot.top, slot.height, centerFrac, containerHeight)
        : Math.max(0, slot.top - 12);
    scrollEl.scrollTo({ top: targetTop, behavior: 'auto' });
    scrollTop = targetTop;
    currentPage = clamped;
    onPageChange?.(clamped);
    goToInput = String(clamped);
    scheduleReadingStateSave(false);
  }

  function jumpToPage(destPage: number, rects: NormalizedRect[] = [], recordHistory = true) {
    const clamped = Math.max(1, Math.min(pageCount || 1, destPage));
    if (recordHistory && currentPage !== clamped) {
      jumpBackStack = [...jumpBackStack.slice(-49), currentPage];
      jumpForwardStack = [];
    }
    void scrollToPage(clamped, rects);
  }

  function navigateJumpBack() {
    if (jumpBackStack.length === 0) return;
    const target = jumpBackStack[jumpBackStack.length - 1];
    jumpBackStack = jumpBackStack.slice(0, -1);
    jumpForwardStack = [...jumpForwardStack.slice(-49), currentPage];
    void scrollToPage(target);
  }

  function navigateJumpForward() {
    if (jumpForwardStack.length === 0) return;
    const target = jumpForwardStack[jumpForwardStack.length - 1];
    jumpForwardStack = jumpForwardStack.slice(0, -1);
    jumpBackStack = [...jumpBackStack.slice(-49), currentPage];
    void scrollToPage(target);
  }

  function clearLinkPreviewTimers() {
    if (linkHoverShowTimer) {
      clearTimeout(linkHoverShowTimer);
      linkHoverShowTimer = null;
    }
    if (linkHoverHideTimer) {
      clearTimeout(linkHoverHideTimer);
      linkHoverHideTimer = null;
    }
  }

  async function resolvePdfDestination(
    dest: unknown
  ): Promise<{ pageOrd: number; pdfTopY: number | null } | null> {
    if (!pdfDoc) return null;
    try {
      const resolved = typeof dest === 'string' ? await pdfDoc.getDestination(dest) : dest;
      if (!Array.isArray(resolved) || resolved.length === 0) return null;
      const ref = resolved[0];
      let pageIndex: number | null = null;
      if (typeof ref === 'number') {
        pageIndex = ref;
      } else if (ref && typeof ref === 'object') {
        pageIndex = await pdfDoc.getPageIndex(ref as Parameters<PDFDocumentProxy['getPageIndex']>[0]);
      }
      if (pageIndex === null || pageIndex < 0) return null;
      const fitObj = resolved[1] as { name?: string } | string | undefined;
      const fitName = typeof fitObj === 'string' ? fitObj : fitObj?.name ?? '';
      let pdfTopY: number | null = null;
      if (fitName === 'XYZ' && typeof resolved[3] === 'number' && Number.isFinite(resolved[3])) {
        pdfTopY = resolved[3];
      } else if (
        (fitName === 'FitH' || fitName === 'FitBH') &&
        typeof resolved[2] === 'number' &&
        Number.isFinite(resolved[2])
      ) {
        pdfTopY = resolved[2];
      } else if (
        fitName === 'FitR' &&
        typeof resolved[5] === 'number' &&
        Number.isFinite(resolved[5])
      ) {
        pdfTopY = resolved[5];
      }
      return { pageOrd: pageIndex + 1, pdfTopY };
    } catch {
      return null;
    }
  }

  async function handleInternalPdfLink(dest: unknown) {
    const resolved = await resolvePdfDestination(dest);
    if (!resolved) return;
    let targetRects: NormalizedRect[] = [];
    if (resolved.pdfTopY !== null && pdfDoc) {
      try {
        const page = await pdfDoc.getPage(resolved.pageOrd);
        try {
          const vp = page.getViewport({ scale: 1, rotation: (page.rotate + rotationDeg) % 360 });
          const [, vy] = vp.convertToViewportPoint(0, resolved.pdfTopY);
          const fracY = Math.max(0, Math.min(0.95, vy / Math.max(1, vp.height)));
          targetRects = [{ x: 0.05, y: fracY, w: 0.9, h: 0.05 }];
        } finally {
          if (resolved.pageOrd < visibleRange.start || resolved.pageOrd > visibleRange.end) {
            page.cleanup();
          }
        }
      } catch {
        // Fallback to top of destination page
      }
    }
    jumpToPage(resolved.pageOrd, targetRects, true);
  }

  async function handleExternalPdfLink(url: string) {
    try {
      await api.openExternalUrl(url);
    } catch (e) {
      onStatusMessage?.(
        lang === 'en'
          ? `Could not open external link: ${String(e)}`
          : `Impossibile aprire il link esterno: ${String(e)}`
      );
    }
  }

  function handleInternalLinkLeave() {
    if (linkHoverShowTimer) {
      clearTimeout(linkHoverShowTimer);
      linkHoverShowTimer = null;
    }
    if (linkHoverHideTimer) clearTimeout(linkHoverHideTimer);
    linkHoverHideTimer = setTimeout(() => {
      linkHoverHideTimer = null;
      linkPreview = null;
      linkPreviewSeq++;
    }, 180);
  }

  function cancelLinkPreviewHide() {
    if (linkHoverHideTimer) {
      clearTimeout(linkHoverHideTimer);
      linkHoverHideTimer = null;
    }
  }

  function handleInternalLinkHover(dest: unknown, anchorRect: DOMRect) {
    if (!pdfDoc || !shellEl || destroyed) return;
    cancelLinkPreviewHide();
    if (linkHoverShowTimer) clearTimeout(linkHoverShowTimer);
    const activeDoc = pdfDoc;
    const activeFid = fileId;
    const activeRot = rotationDeg;
    linkHoverShowTimer = setTimeout(() => {
      linkHoverShowTimer = null;
      void showInternalLinkPreview(activeDoc, activeFid, activeRot, dest, anchorRect);
    }, 220);
  }

  async function showInternalLinkPreview(
    doc: PDFDocumentProxy,
    activeFid: number,
    activeRot: number,
    dest: unknown,
    anchorRect: DOMRect
  ) {
    const seq = ++linkPreviewSeq;
    const resolved = await resolvePdfDestination(dest);
    if (!resolved || destroyed || seq !== linkPreviewSeq || pdfDoc !== doc || !shellEl) return;

    const shellRect = shellEl.getBoundingClientRect();
    const previewW = Math.min(460, Math.max(220, Math.floor(shellRect.width - 36)));
    const previewH = 205;
    const x = Math.max(
      12,
      Math.min(shellRect.width - previewW - 14, anchorRect.left - shellRect.left - 24)
    );
    const spaceBelow = shellRect.bottom - anchorRect.bottom;
    const y =
      spaceBelow >= previewH + 46
        ? anchorRect.bottom - shellRect.top + 8
        : Math.max(44, anchorRect.top - shellRect.top - previewH - 36);

    const printedLabel =
      info?.pages.find((p) => p.page_ord === resolved.pageOrd)?.printed_label ?? null;
    const yBucket = resolved.pdfTopY !== null ? Math.round(resolved.pdfTopY / 4) * 4 : 'top';
    const cacheKey = `${activeFid}:${resolved.pageOrd}:${yBucket}:${activeRot}`;
    const cached = linkPreviewCache.get(cacheKey);
    if (cached) {
      linkPreview = {
        pageOrd: resolved.pageOrd,
        printedLabel,
        dest,
        imageUrl: cached.url,
        matchedLibraryDoc: cached.matchedDoc,
        loading: false,
        x,
        y,
        width: cached.w,
        height: cached.h,
      };
      return;
    }

    linkPreview = {
      pageOrd: resolved.pageOrd,
      printedLabel,
      dest,
      imageUrl: null,
      matchedLibraryDoc: null,
      loading: true,
      x,
      y,
      width: previewW,
      height: previewH,
    };

    let page: PDFPageProxy | null = null;
    let renderTask: RenderTask | null = null;
    let off: HTMLCanvasElement | null = null;
    try {
      page = await doc.getPage(resolved.pageOrd);
      if (destroyed || seq !== linkPreviewSeq || pdfDoc !== doc) return;
      const effRot = (page.rotate + activeRot) % 360;
      const baseVp = page.getViewport({ scale: 1, rotation: effRot });
      const targetScale = Math.max(0.7, Math.min(1.6, previewW / Math.max(1, baseVp.width)));
      const vp = page.getViewport({ scale: targetScale, rotation: effRot });

      let destVy: number | null = null;
      let cropTopCss = 0;
      if (resolved.pdfTopY !== null) {
        const [, vy] = vp.convertToViewportPoint(0, resolved.pdfTopY);
        destVy = vy;
        cropTopCss = Math.max(0, Math.min(Math.max(0, vp.height - previewH), vy - 24));
      }
      const cssW = Math.min(previewW, Math.round(vp.width));
      const cssH = Math.min(previewH, Math.max(80, Math.round(vp.height - cropTopCss)));
      const dpr = Math.min(2, window.devicePixelRatio || 1);

      off = document.createElement('canvas');
      off.width = Math.max(1, Math.floor(cssW * dpr));
      off.height = Math.max(1, Math.floor(cssH * dpr));
      const ctx = off.getContext('2d');
      if (!ctx) return;
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(0, 0, off.width, off.height);

      renderTask = page.render({
        canvasContext: ctx,
        viewport: vp,
        transform: [dpr, 0, 0, dpr, 0, -cropTopCss * dpr],
      });

      const activePage = page;
      const citeMatchPromise = (async (): Promise<CitationLinkItem | null> => {
        if (!onOpenLibraryDoc) return null;
        try {
          const tc = await activePage.getTextContent();
          const tokens: PositionedLineToken[] = [];
          for (const raw of tc.items) {
            if (!raw || typeof (raw as { str?: unknown }).str !== 'string') continue;
            const it = raw as { str: string; transform?: number[] };
            if (!it.str.trim() || !Array.isArray(it.transform) || it.transform.length < 6) continue;
            const [vx, vy] = vp.convertToViewportPoint(it.transform[4], it.transform[5]);
            tokens.push({ str: it.str, x: vx, y: vy });
          }
          const snippet = extractBibEntryNearViewportY(tokens, destVy, vp.height);
          if (snippet.length < 12) return null;
          return await api.matchCitationInLibrary(snippet, info?.document_id ?? null);
        } catch {
          return null;
        }
      })();

      const [, matchedDoc] = await Promise.all([renderTask.promise, citeMatchPromise]);
      renderTask = null;
      if (destroyed || seq !== linkPreviewSeq || pdfDoc !== doc) return;

      const url = off.toDataURL('image/png');
      if (linkPreviewCache.size >= 12) {
        const oldest = linkPreviewCache.keys().next().value;
        if (oldest) linkPreviewCache.delete(oldest);
      }
      linkPreviewCache.set(cacheKey, { url, w: cssW, h: cssH, matchedDoc });
      linkPreview = {
        pageOrd: resolved.pageOrd,
        printedLabel,
        dest,
        imageUrl: url,
        matchedLibraryDoc: matchedDoc,
        loading: false,
        x,
        y,
        width: cssW,
        height: cssH,
      };
    } catch {
      if (!destroyed && seq === linkPreviewSeq) {
        linkPreview = null;
      }
    } finally {
      if (renderTask) {
        try {
          renderTask.cancel();
        } catch {
          // Ignore cancellation
        }
      }
      if (off) {
        off.width = 0;
        off.height = 0;
      }
      if (page && (resolved.pageOrd < visibleRange.start || resolved.pageOrd > visibleRange.end)) {
        try {
          page.cleanup();
        } catch {
          // Ignore cleanup
        }
      }
    }
  }

  function rotateBy(delta: number) {
    rotationDeg = (((rotationDeg + delta) % 360) + 360) % 360;
    pdfSearchItemsCache.clear();
    scheduleReadingStateSave(false);
  }

  async function refreshAnnotations(activeFid = fileId) {
    try {
      const list = await api.listFileAnnotations(activeFid);
      if (!destroyed && activeFid === fileId) {
        annotations = list;
      }
    } catch {
      // Ignore transient load errors
    }
  }

  async function handleToggleBookmark() {
    if (!info) return;
    try {
      await api.togglePageBookmark(fileId, currentPage, null);
      await refreshAnnotations(fileId);
      onAnnotationsChanged?.();
    } catch (e) {
      onStatusMessage?.(
        lang === 'en' ? `Bookmark error: ${String(e)}` : `Errore segnalibro: ${String(e)}`
      );
    }
  }

  function handleViewportMouseUp(fromDragEnd = false) {
    if (snipMode || inkMode || !scrollEl || !info) return;
    if (!fromDragEnd && wasTextSelectionDragJustEnded()) return;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) {
      selectionPopover = null;
      return;
    }
    const text = sel.toString().trim();
    if (text.length < 2) {
      selectionPopover = null;
      return;
    }
    const range = sel.getRangeAt(0);
    const commonEl =
      range.commonAncestorContainer instanceof HTMLElement
        ? range.commonAncestorContainer
        : range.commonAncestorContainer.parentElement;
    const startEl =
      range.startContainer instanceof HTMLElement
        ? range.startContainer
        : range.startContainer.parentElement;
    const slotEl =
      commonEl?.closest<HTMLElement>('.page-slot') ??
      startEl?.closest<HTMLElement>('.page-slot');
    if (!slotEl || !scrollEl.contains(slotEl)) {
      selectionPopover = null;
      return;
    }
    const pageOrd = Number(slotEl.dataset.pageOrd ?? '0');
    if (!pageOrd) return;

    const slotRect = slotEl.getBoundingClientRect();
    if (slotRect.width <= 0 || slotRect.height <= 0) return;

    const rawRects = Array.from(range.getClientRects())
      .filter(
        (r) =>
          r.width > 1 &&
          r.height > 1 &&
          !(r.width > slotRect.width * 0.95 && r.height > slotRect.height * 0.55) &&
          r.bottom > slotRect.top + 1 &&
          r.top < slotRect.bottom - 1 &&
          r.right > slotRect.left + 1 &&
          r.left < slotRect.right - 1
      )
      .map((r) => {
        const left = Math.max(slotRect.left, r.left);
        const top = Math.max(slotRect.top, r.top);
        const right = Math.min(slotRect.right, r.right);
        const bottom = Math.min(slotRect.bottom, r.bottom);
        return {
          left,
          top,
          right,
          bottom,
          width: right - left,
          height: bottom - top,
        };
      });
    const clientRects = mergeCollinearClientRects(rawRects, rotationDeg);
    if (clientRects.length === 0) return;

    const rects: NormalizedRect[] = clientRects.map((r) => {
      const vpRect: NormalizedRect = {
        x: Math.max(0, Math.min(1, (r.left - slotRect.left) / slotRect.width)),
        y: Math.max(0, Math.min(1, (r.top - slotRect.top) / slotRect.height)),
        w: Math.max(0.004, Math.min(1, r.width / slotRect.width)),
        h: Math.max(0.006, Math.min(1, r.height / slotRect.height)),
      };
      return rotationDeg === 0 ? vpRect : viewportRectToCanonicalRect(vpRect, rotationDeg);
    });

    const firstRect = clientRects[0];
    const shellRect = shellEl?.getBoundingClientRect();
    const x = shellRect
      ? Math.max(12, Math.min(shellRect.width - 230, firstRect.left - shellRect.left))
      : 24;
    const y = shellRect ? Math.max(46, firstRect.top - shellRect.top - 42) : 64;

    selectionPopover = {
      pageOrd,
      text,
      rects,
      x,
      y,
      addingNote: false,
      noteDraft: '',
      noteColor: 'yellow',
    };
  }

  async function saveSelectionAnnotation(
    kind: 'highlight' | 'note',
    color: 'yellow' | 'green' | 'blue' | 'pink',
    noteMarkdown = ''
  ) {
    const pop = selectionPopover;
    if (!pop) return;
    try {
      await api.createFileAnnotation(fileId, {
        page_ord: pop.pageOrd,
        kind,
        color,
        rects: pop.rects,
        quoted_text: pop.text,
        note_markdown: noteMarkdown,
      });
      selectionPopover = null;
      window.getSelection()?.removeAllRanges();
      await refreshAnnotations(fileId);
      onAnnotationsChanged?.();
      if (kind === 'note') {
        sidebarMode = 'annotations';
      }
    } catch (e) {
      onStatusMessage?.(
        lang === 'en'
          ? `Failed saving annotation: ${String(e)}`
          : `Errore salvataggio annotazione: ${String(e)}`
      );
    }
  }

  function openAskWithSelection() {
    const pop = selectionPopover;
    if (!pop) return;
    askSelectionText = pop.text;
    askInitialScope = 'selection';
    askOpen = true;
    selectionPopover = null;
  }

  function handleSnipPointerDown(pageOrd: number, e: PointerEvent) {
    if (!snipMode || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const overlay = e.currentTarget as HTMLElement;
    const rect = overlay.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    try {
      overlay.setPointerCapture(e.pointerId);
    } catch {
      // Ignore synthetic pointer
    }
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    snipDrag = {
      pageOrd,
      startX: sx,
      startY: sy,
      curX: sx,
      curY: sy,
      slotW: rect.width,
      slotH: rect.height,
    };
  }

  function handleSnipPointerMove(pageOrd: number, e: PointerEvent) {
    if (!snipDrag || snipDrag.pageOrd !== pageOrd) return;
    const overlay = e.currentTarget as HTMLElement;
    const rect = overlay.getBoundingClientRect();
    snipDrag = {
      ...snipDrag,
      curX: Math.max(0, Math.min(rect.width, e.clientX - rect.left)),
      curY: Math.max(0, Math.min(rect.height, e.clientY - rect.top)),
    };
  }

  function handleSnipPointerUp(pageOrd: number, e: PointerEvent) {
    if (!snipDrag || snipDrag.pageOrd !== pageOrd) return;
    const drag = snipDrag;
    snipDrag = null;
    const overlay = e.currentTarget as HTMLElement;
    try {
      overlay.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore
    }
    const normRect = normalizeDragRect(
      drag.startX,
      drag.startY,
      drag.curX,
      drag.curY,
      drag.slotW,
      drag.slotH,
      10
    );
    if (!normRect) return;

    const slotEl = overlay.closest<HTMLElement>('.page-slot');
    const mediaEl = slotEl?.querySelector<HTMLCanvasElement | HTMLImageElement>('.page-media');
    if (!slotEl || !mediaEl) return;

    const canonicalSnipRect =
      rotationDeg === 0 ? normRect : viewportRectToCanonicalRect(normRect, rotationDeg);
    const cropRect =
      mediaEl instanceof HTMLImageElement && rotationDeg !== 0 ? canonicalSnipRect : normRect;
    const dataUrl = cropSourceElementToPngDataUrl(mediaEl, cropRect);
    if (!dataUrl) return;

    snipMode = false;
    const slotBounds = slotEl.getBoundingClientRect();
    const shellRect = shellEl?.getBoundingClientRect();
    const anchorRight = slotBounds.left + (normRect.x + normRect.w) * slotBounds.width;
    const anchorTop = slotBounds.top + normRect.y * slotBounds.height;
    const popX = shellRect
      ? Math.max(12, Math.min(shellRect.width - 344, anchorRight - shellRect.left - 180))
      : 24;
    const popY = shellRect
      ? Math.max(46, Math.min(shellRect.height - 340, anchorTop - shellRect.top + 12))
      : 64;

    snipPopover = {
      pageOrd,
      rect: canonicalSnipRect,
      imageDataUrl: dataUrl,
      x: popX,
      y: popY,
    };
  }

  async function handleSaveSnipAnnotation(opts: {
    pageOrd: number;
    rect: NormalizedRect;
    imageDataUrl: string;
    noteMarkdown: string;
    color: 'yellow' | 'green' | 'blue' | 'pink';
  }) {
    await api.createFileAnnotation(fileId, {
      page_ord: opts.pageOrd,
      kind: 'snip',
      color: opts.color,
      rects: [opts.rect],
      quoted_text: '',
      note_markdown: opts.noteMarkdown,
      image_data_url: opts.imageDataUrl,
    });
    await refreshAnnotations(fileId);
    onAnnotationsChanged?.();
    sidebarMode = 'annotations';
  }

  function inkStrokeWidthNorm(tool: InkTool, size: InkSize): number {
    if (tool === 'highlighter') {
      return size === 'thin' ? 0.016 : size === 'thick' ? 0.032 : 0.023;
    }
    return size === 'thin' ? 0.0022 : size === 'thick' ? 0.0056 : 0.0036;
  }

  function pageAspectRatio(pageOrd: number): number {
    const p = info?.pages.find((pg) => pg.page_ord === pageOrd);
    if (p && p.width_pts > 1 && p.height_pts > 1) {
      return p.width_pts / p.height_pts;
    }
    return 0.707;
  }

  function toggleInkMode(next?: boolean) {
    const target = next ?? !inkMode;
    if (!target) {
      void flushAllPendingInk();
      void commitActiveTextBox();
      textCreateDrag = null;
    } else {
      hideAnnotations = false;
      snipMode = false;
      snipDrag = null;
      snipPopover = null;
      selectionPopover = null;
    }
    inkMode = target;
  }

  function selectInkTool(tool: InkTool) {
    if (tool === 'eraser' || tool === 'text') {
      void flushAllPendingInk();
    }
    if (tool !== 'text') {
      void commitActiveTextBox();
      textCreateDrag = null;
    }
    if (tool === 'highlighter' && inkTool !== 'highlighter' && inkColor === 'ink') {
      inkColor = 'yellow';
    } else if (tool === 'pen' && inkTool !== 'pen' && inkColor === 'yellow') {
      inkColor = 'ink';
    } else if (tool === 'text' && inkTool !== 'text' && inkColor === 'ink') {
      inkColor = 'blue';
    }
    inkTool = tool;
  }

  function isVisualTextBoxNote(ann: FileAnnotation): boolean {
    return ann.kind === 'note' && !ann.quoted_text.trim() && ann.rects.length === 1;
  }

  function getNoteFontFamily(ann: FileAnnotation): TextNoteFontFamily {
    const raw = ann.text_style?.font_family;
    if (raw === 'serif' || raw === 'mono' || raw === 'hand') return raw;
    return 'sans';
  }

  function getNoteFontSizePt(ann: FileAnnotation): number {
    const raw = ann.text_style?.font_size_pt;
    if (typeof raw === 'number' && Number.isFinite(raw)) {
      return Math.max(6, Math.min(48, raw));
    }
    return 12;
  }

  async function commitActiveTextBox(): Promise<void> {
    const box = activeTextBox;
    if (!box || box.saving) return;
    activeTextBox = null;

    const trimmed = box.draft.trim();
    const activeFid = fileId;
    if (!trimmed) {
      if (box.annotationId !== null) {
        if (selectedTextBoxId === box.annotationId) selectedTextBoxId = null;
        await handleDeleteAnnotation(box.annotationId);
      }
      return;
    }

    const style: TextNoteStyle = {
      font_family: box.fontFamily,
      font_size_pt: box.fontSizePt,
    };

    try {
      if (box.annotationId === null) {
        const created = await api.createFileAnnotation(activeFid, {
          page_ord: box.pageOrd,
          kind: 'note',
          color: box.color,
          rects: [box.canonicalRect],
          quoted_text: '',
          note_markdown: trimmed,
          text_style: style,
        });
        if (!destroyed && activeFid === fileId) {
          await refreshAnnotations(activeFid);
          selectedTextBoxId = created.id;
          onAnnotationsChanged?.();
        }
      } else {
        const targetId = box.annotationId;
        annotations = annotations.map((a) =>
          a.id === targetId
            ? {
                ...a,
                color: box.color,
                rects: [box.canonicalRect],
                note_markdown: trimmed,
                text_style: style,
              }
            : a
        );
        await api.updateFileAnnotation(targetId, {
          note_markdown: trimmed,
          color: box.color,
          rects: [box.canonicalRect],
          text_style: style,
        });
        if (!destroyed && activeFid === fileId) {
          await refreshAnnotations(activeFid);
          onAnnotationsChanged?.();
        }
      }
    } catch (e) {
      onStatusMessage?.(
        lang === 'en' ? `Failed saving note: ${String(e)}` : `Errore salvataggio nota: ${String(e)}`
      );
    }
  }

  function selectTextBox(ann: FileAnnotation) {
    if (activeTextBox && activeTextBox.annotationId !== ann.id) {
      void commitActiveTextBox();
    }
    selectedTextBoxId = ann.id;
    textFontFamily = getNoteFontFamily(ann);
    textFontSizePt = getNoteFontSizePt(ann);
    if (inkTool === 'text') {
      inkColor = ((ann.color as InkColor) || 'blue');
    }
  }

  function enterEditTextBox(ann: FileAnnotation) {
    if (activeTextBox && activeTextBox.annotationId === ann.id) return;
    if (activeTextBox) {
      void commitActiveTextBox();
    }
    const fam = getNoteFontFamily(ann);
    const sz = getNoteFontSizePt(ann);
    const col = ((ann.color as InkColor) || 'blue');
    selectedTextBoxId = ann.id;
    textFontFamily = fam;
    textFontSizePt = sz;
    if (inkTool === 'text') {
      inkColor = col;
    }
    activeTextBox = {
      annotationId: ann.id,
      pageOrd: ann.page_ord,
      canonicalRect: resolveVisualNoteRect(ann.rects[0]),
      draft: ann.note_markdown,
      color: col,
      fontFamily: fam,
      fontSizePt: sz,
    };
  }

  async function persistSelectedTextBoxPatch(
    annId: number,
    patch: { color?: InkColor; fontFamily?: TextNoteFontFamily; fontSizePt?: number }
  ) {
    const existing = annotations.find((a) => a.id === annId);
    if (!existing) return;
    const activeFid = fileId;
    const nextColor = patch.color ?? (existing.color as InkColor);
    const nextStyle: TextNoteStyle = {
      font_family: patch.fontFamily ?? getNoteFontFamily(existing),
      font_size_pt: patch.fontSizePt ?? getNoteFontSizePt(existing),
    };
    annotations = annotations.map((a) =>
      a.id === annId ? { ...a, color: nextColor, text_style: nextStyle } : a
    );
    textBoxPatchPromise = textBoxPatchPromise
      .then(async () => {
        await api.updateFileAnnotation(annId, {
          color: nextColor,
          text_style: nextStyle,
        });
        if (!destroyed && activeFid === fileId) {
          await refreshAnnotations(activeFid);
          onAnnotationsChanged?.();
        }
      })
      .catch((e) => {
        if (!destroyed) {
          onStatusMessage?.(
            lang === 'en' ? `Failed updating note: ${String(e)}` : `Errore modifica nota: ${String(e)}`
          );
        }
      });
    return textBoxPatchPromise;
  }

  function handleSelectToolbarColor(nextColor: InkColor) {
    inkColor = nextColor;
    if (activeTextBox) {
      activeTextBox = { ...activeTextBox, color: nextColor };
    } else if (selectedTextBoxId !== null) {
      void persistSelectedTextBoxPatch(selectedTextBoxId, { color: nextColor });
    }
  }

  function handleSelectTextFontFamily(nextFamily: TextNoteFontFamily) {
    textFontFamily = nextFamily;
    if (activeTextBox) {
      activeTextBox = { ...activeTextBox, fontFamily: nextFamily };
    } else if (selectedTextBoxId !== null) {
      void persistSelectedTextBoxPatch(selectedTextBoxId, { fontFamily: nextFamily });
    }
  }

  function handleChangeTextFontSizePt(nextSize: number) {
    const clamped = Math.max(8, Math.min(36, Math.round(nextSize * 2) / 2));
    textFontSizePt = clamped;
    if (activeTextBox) {
      activeTextBox = { ...activeTextBox, fontSizePt: clamped };
    } else if (selectedTextBoxId !== null) {
      void persistSelectedTextBoxPatch(selectedTextBoxId, { fontSizePt: clamped });
    }
  }

  function startVisualTextNoteFromSidebar() {
    void commitActiveTextBox();
    hideAnnotations = false;
    const pg = currentPage || 1;
    const existingOnPage = annotations.filter(
      (a) => a.page_ord === pg && isVisualTextBoxNote(a)
    ).length;
    const vpY = Math.min(0.84, 0.12 + (existingOnPage % 6) * 0.08);
    const vpRect: NormalizedRect = {
      x: 0.56,
      y: vpY,
      w: 0.34,
      h: 0.11,
    };
    const canonicalRect =
      rotationDeg === 0 ? vpRect : viewportRectToCanonicalRect(vpRect, rotationDeg);
    selectedTextBoxId = null;
    const col: InkColor = inkColor === 'ink' ? 'blue' : inkColor;
    activeTextBox = {
      annotationId: null,
      pageOrd: pg,
      canonicalRect,
      draft: '',
      color: col,
      fontFamily: textFontFamily,
      fontSizePt: textFontSizePt,
    };
  }

  function handleEditVisualTextNoteFromSidebar(ann: FileAnnotation) {
    hideAnnotations = false;
    const canon = resolveVisualNoteRect(ann.rects[0]);
    const vp = rotationDeg === 0 ? canon : canonicalRectToViewportRect(canon, rotationDeg);
    jumpToPage(ann.page_ord, [vp], true);
    enterEditTextBox(ann);
  }

  function startTextBoxTransform(
    mode: 'move' | 'resize',
    pageOrd: number,
    annotationId: number | null,
    vpRect: NormalizedRect,
    e: PointerEvent,
    opts?: { corner?: TextBoxCorner; fromBody?: boolean }
  ) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    if (activeTextBox && activeTextBox.annotationId !== annotationId) {
      void commitActiveTextBox();
    }
    const handleEl = e.currentTarget as HTMLElement;
    const slotEl = handleEl.closest<HTMLElement>('.page-slot');
    if (!slotEl) return;
    const slotBounds = slotEl.getBoundingClientRect();
    if (slotBounds.width <= 1 || slotBounds.height <= 1) return;
    try {
      handleEl.setPointerCapture(e.pointerId);
    } catch {
      // Ignore synthetic pointer
    }
    boxTransform = {
      mode,
      fromBody: opts?.fromBody,
      corner: opts?.corner,
      annotationId,
      pageOrd,
      pointerId: e.pointerId,
      startClientX: e.clientX,
      startClientY: e.clientY,
      slotWidth: slotBounds.width,
      slotHeight: slotBounds.height,
      startVpRect: { ...vpRect },
      currentVpRect: { ...vpRect },
      moved: false,
    };
  }

  function handleTextBoxTransformMove(e: PointerEvent) {
    if (!boxTransform || boxTransform.pointerId !== e.pointerId) return;
    const dxPx = e.clientX - boxTransform.startClientX;
    const dyPx = e.clientY - boxTransform.startClientY;
    if (!boxTransform.moved && Math.hypot(dxPx, dyPx) < 4) return;

    const dxNorm = dxPx / Math.max(1, boxTransform.slotWidth);
    const dyNorm = dyPx / Math.max(1, boxTransform.slotHeight);
    const nextVp =
      boxTransform.mode === 'resize' && boxTransform.corner
        ? computeCornerResizedRect(boxTransform.startVpRect, boxTransform.corner, dxNorm, dyNorm)
        : computeMovedRect(boxTransform.startVpRect, dxNorm, dyNorm);

    boxTransform = {
      ...boxTransform,
      currentVpRect: nextVp,
      moved: true,
    };
  }

  async function handleTextBoxTransformUp(e: PointerEvent, ann?: FileAnnotation) {
    if (!boxTransform || boxTransform.pointerId !== e.pointerId) return;
    const state = boxTransform;
    boxTransform = null;
    const handleEl = e.currentTarget as HTMLElement;
    try {
      handleEl.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore
    }

    if (!state.moved) {
      if (state.fromBody && ann) {
        if (selectedTextBoxId === ann.id) {
          enterEditTextBox(ann);
        } else {
          selectTextBox(ann);
        }
      }
      return;
    }

    const nextCanon =
      rotationDeg === 0
        ? state.currentVpRect
        : viewportRectToCanonicalRect(state.currentVpRect, rotationDeg);

    if (activeTextBox && activeTextBox.annotationId === state.annotationId && activeTextBox.pageOrd === state.pageOrd) {
      activeTextBox = {
        ...activeTextBox,
        canonicalRect: nextCanon,
      };
      return;
    }

    if (state.annotationId !== null) {
      const targetId = state.annotationId;
      selectedTextBoxId = targetId;
      annotations = annotations.map((a) =>
        a.id === targetId ? { ...a, rects: [nextCanon] } : a
      );
      try {
        await api.updateFileAnnotation(targetId, { rects: [nextCanon] });
        await refreshAnnotations(fileId);
        onAnnotationsChanged?.();
      } catch (err) {
        await refreshAnnotations(fileId);
        onStatusMessage?.(
          lang === 'en'
            ? `Failed resizing/moving note: ${String(err)}`
            : `Errore spostamento/ridimensionamento nota: ${String(err)}`
        );
      }
    }
  }

  function scheduleInkFlush(pageOrd: number) {
    const prev = inkFlushTimers.get(pageOrd);
    if (prev) clearTimeout(prev);
    const timer = setTimeout(() => {
      inkFlushTimers.delete(pageOrd);
      void flushPendingInkPage(pageOrd);
    }, INK_FLUSH_DELAY_MS);
    inkFlushTimers.set(pageOrd, timer);
  }

  function flushAllPendingInk(): Promise<void> {
    for (const timer of inkFlushTimers.values()) {
      clearTimeout(timer);
    }
    inkFlushTimers.clear();
    const pages = Object.keys(pendingInkByPage)
      .map(Number)
      .filter((p) => (pendingInkByPage[p]?.length ?? 0) > 0);
    if (pages.length === 0) return inkSavingPromise;
    for (const p of pages) {
      void flushPendingInkPage(p);
    }
    return inkSavingPromise;
  }

  function flushPendingInkPage(pageOrd: number): Promise<void> {
    const batch = pendingInkByPage[pageOrd];
    if (!batch || batch.length === 0) return inkSavingPromise;

    const nextPending = { ...pendingInkByPage };
    delete nextPending[pageOrd];
    pendingInkByPage = nextPending;

    const activeFid = fileId;
    const aspect = pageAspectRatio(pageOrd);
    const activeRot = rotationDeg;
    const expectedHash = info?.blake3_hash ?? null;
    // Snapshot current file's page ink annotations and DOM text synchronously BEFORE queueing async save
    // so switching tabs/files mid-save can never merge strokes into a different file's annotations!
    const pageInkAnnsSnapshot = annotations.filter(
      (a) =>
        a.page_ord === pageOrd &&
        a.kind === 'ink' &&
        (!expectedHash || a.blake3_hash === expectedHash)
    );
    const slotEl =
      scrollEl?.querySelector<HTMLElement>(`.page-slot[data-page-ord="${pageOrd}"]`) ?? null;
    const batchHiStrokes = batch.filter((s) => s.tool === 'highlighter');
    const precomputedBatchQuoted =
      batchHiStrokes.length > 0
        ? extractExactTextUnderStrokes(slotEl, batchHiStrokes, activeRot)
        : '';
    const precomputedBatchContext =
      !precomputedBatchQuoted && batchHiStrokes.length === 0
        ? extractExactTextUnderStrokes(slotEl, batch, activeRot)
        : '';

    inkSavingPromise = inkSavingPromise
      .then(async () => {
        if (batch.length === 0) return;
        const batchRect = computeStrokesBoundingRect(batch);
        if (!batchRect) return;

        const currentSameFileAnns =
          !destroyed && activeFid === fileId
            ? annotations.filter(
                (a) =>
                  a.page_ord === pageOrd &&
                  a.kind === 'ink' &&
                  (!expectedHash || a.blake3_hash === expectedHash)
              )
            : pageInkAnnsSnapshot;
        const mergeTargets = findInkAnnotationsToMerge(batchRect, currentSameFileAnns);

        if (mergeTargets.length === 0) {
          const preview = renderInkPreviewDataUrl(batch, aspect);
          const dominantColor = batch[batch.length - 1]?.color ?? 'ink';

          await api.createFileAnnotation(activeFid, {
            page_ord: pageOrd,
            kind: 'ink',
            color: dominantColor as InkColor,
            rects: [batchRect],
            quoted_text: precomputedBatchQuoted,
            context_text: precomputedBatchContext,
            note_markdown: '',
            image_data_url: preview,
            strokes: batch,
          });
        } else {
          const primary = mergeTargets[0];
          const mergedStrokes: InkStroke[] = [];
          const seenIds = new Set<string>();
          for (const ann of mergeTargets) {
            for (const st of ann.strokes ?? []) {
              if (!seenIds.has(st.id)) {
                seenIds.add(st.id);
                mergedStrokes.push(st);
              }
            }
          }
          for (const st of batch) {
            if (!seenIds.has(st.id)) {
              seenIds.add(st.id);
              mergedStrokes.push(st);
            }
          }

          const mergedRect =
            computeStrokesBoundingRect(mergedStrokes) ??
            unionRects([batchRect, ...mergeTargets.flatMap((a) => a.rects)]) ??
            batchRect;
          const mergedNotes = mergeTargets
            .map((a) => a.note_markdown.trim())
            .filter(Boolean)
            .join('\n\n');
          const preview = renderInkPreviewDataUrl(mergedStrokes, aspect);
          const liveSlotEl =
            !destroyed && activeFid === fileId
              ? (scrollEl?.querySelector<HTMLElement>(`.page-slot[data-page-ord="${pageOrd}"]`) ??
                null)
              : null;
          const hiStrokes = mergedStrokes.filter((s) => s.tool === 'highlighter');
          const domQuoted =
            liveSlotEl && hiStrokes.length > 0
              ? extractExactTextUnderStrokes(liveSlotEl, hiStrokes, activeRot)
              : precomputedBatchQuoted;
          const mergedQuoted = domQuoted
            ? domQuoted
            : mergeTargets
                .map((a) => a.quoted_text.trim())
                .filter(Boolean)
                .join(' ');

          await api.updateFileAnnotation(primary.id, {
            rects: [mergedRect],
            strokes: mergedStrokes,
            ...(domQuoted
              ? { quoted_text: domQuoted }
              : mergeTargets.length > 1 && mergedQuoted
                ? { quoted_text: mergedQuoted }
                : {}),
            note_markdown: mergedNotes,
            image_data_url: preview,
          });

          for (let i = 1; i < mergeTargets.length; i++) {
            await api.deleteFileAnnotation(mergeTargets[i].id);
          }
        }

        if (!destroyed && activeFid === fileId) {
          await refreshAnnotations(activeFid);
          onAnnotationsChanged?.();
        }
      })
      .catch((err) => {
        onStatusMessage?.(
          lang === 'en'
            ? `Failed saving handwritten note: ${String(err)}`
            : `Errore salvataggio nota a mano: ${String(err)}`
        );
      });

    return inkSavingPromise;
  }

  function pointerToCanonical(overlay: HTMLElement, e: PointerEvent): [number, number] | null {
    const rect = overlay.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const vx = (e.clientX - rect.left) / rect.width;
    const vy = (e.clientY - rect.top) / rect.height;
    return viewportToCanonicalPoint(vx, vy, rotationDeg);
  }

  function handleInkPointerDown(pageOrd: number, e: PointerEvent) {
    if (!inkMode || !info) return;
    // Palm rejection: let touch scroll naturally when `inkTouchScrolls` is active (except click-to-pin Text tool)
    if (e.pointerType === 'touch' && inkTouchScrolls && inkTool !== 'text') return;
    if (e.pointerType === 'mouse' && e.button !== 0) return;

    e.preventDefault();
    e.stopPropagation();

    const overlay = e.currentTarget as HTMLElement;
    const pt = pointerToCanonical(overlay, e);
    if (!pt) return;

    if (inkTool === 'text') {
      if (activeTextBox) {
        void commitActiveTextBox();
      }
      selectedTextBoxId = null;
      const rect = overlay.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;
      const vx = Math.max(0.008, Math.min(0.992, (e.clientX - rect.left) / rect.width));
      const vy = Math.max(0.008, Math.min(0.992, (e.clientY - rect.top) / rect.height));
      try {
        overlay.setPointerCapture(e.pointerId);
      } catch {
        // Ignore synthetic pointer
      }
      textCreateDrag = {
        pageOrd,
        pointerId: e.pointerId,
        startVx: vx,
        startVy: vy,
        curVx: vx,
        curVy: vy,
      };
      return;
    }

    try {
      overlay.setPointerCapture(e.pointerId);
    } catch {
      // Ignore synthetic pointer
    }

    if (inkTool === 'eraser') {
      const state = {
        pageOrd,
        pointerId: e.pointerId,
        lastCanonical: pt,
        erasedIds: new Set<string>(),
        touchedAnnIds: new Set<number>(),
      };
      activeEraser = state;
      applyEraserSegment(state, pt, pt);
      return;
    }

    const pressure =
      e.pointerType === 'pen' && e.pressure > 0 ? Math.max(0.15, Math.min(1, e.pressure)) : 0.55;
    const stroke: InkStroke = {
      id: nextInkStrokeId(),
      tool: inkTool,
      color: inkColor,
      width_norm: inkStrokeWidthNorm(inkTool, inkSize),
      points: [[pt[0], pt[1], pressure]],
    };
    activeInkStroke = { pageOrd, pointerId: e.pointerId, stroke };
  }

  function applyEraserSegment(
    state: {
      pageOrd: number;
      lastCanonical: [number, number];
      erasedIds: Set<string>;
      touchedAnnIds: Set<number>;
    },
    segStart: [number, number],
    segEnd: [number, number]
  ) {
    let changed = false;
    const radius = inkSize === 'thin' ? 0.01 : inkSize === 'thick' ? 0.024 : 0.015;

    // 1. Erase against any unsaved pending strokes on this page
    const pending = pendingInkByPage[state.pageOrd];
    if (pending && pending.length > 0) {
      const res = hitTestStrokesForErase(pending, segStart, segEnd, radius);
      if (res.removedIds.length > 0) {
        const nextPending = { ...pendingInkByPage };
        if (res.kept.length === 0) delete nextPending[state.pageOrd];
        else nextPending[state.pageOrd] = res.kept;
        pendingInkByPage = nextPending;
      }
    }

    // 2. Mark hits against saved ink annotations for live preview + commit on pointerup
    for (const ann of annotations) {
      if (ann.page_ord !== state.pageOrd || ann.kind !== 'ink' || !ann.strokes?.length) continue;
      const remaining = ann.strokes.filter((s) => !state.erasedIds.has(s.id));
      if (remaining.length === 0) continue;
      const res = hitTestStrokesForErase(remaining, segStart, segEnd, radius);
      if (res.removedIds.length > 0) {
        for (const id of res.removedIds) {
          state.erasedIds.add(id);
        }
        state.touchedAnnIds.add(ann.id);
        changed = true;
      }
    }

    if (changed) {
      erasedPreviewIds = new Set(state.erasedIds);
    }
  }

  function handleInkPointerMove(pageOrd: number, e: PointerEvent) {
    if (!inkMode) return;
    const overlay = e.currentTarget as HTMLElement;

    if (
      textCreateDrag &&
      textCreateDrag.pageOrd === pageOrd &&
      textCreateDrag.pointerId === e.pointerId
    ) {
      e.preventDefault();
      const rect = overlay.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        textCreateDrag = {
          ...textCreateDrag,
          curVx: Math.max(0.005, Math.min(0.995, (e.clientX - rect.left) / rect.width)),
          curVy: Math.max(0.005, Math.min(0.995, (e.clientY - rect.top) / rect.height)),
        };
      }
      return;
    }

    if (activeEraser && activeEraser.pageOrd === pageOrd && activeEraser.pointerId === e.pointerId) {
      e.preventDefault();
      const overlayRect = overlay.getBoundingClientRect();
      if (overlayRect.width <= 0 || overlayRect.height <= 0) return;
      const events =
        typeof e.getCoalescedEvents === 'function' ? e.getCoalescedEvents() : [e];
      const list = events.length > 0 ? events : [e];
      for (const ev of list) {
        const vx = (ev.clientX - overlayRect.left) / overlayRect.width;
        const vy = (ev.clientY - overlayRect.top) / overlayRect.height;
        const pt = viewportToCanonicalPoint(vx, vy, rotationDeg);
        applyEraserSegment(activeEraser, activeEraser.lastCanonical, pt);
        activeEraser.lastCanonical = pt;
      }
      return;
    }

    if (
      !activeInkStroke ||
      activeInkStroke.pageOrd !== pageOrd ||
      activeInkStroke.pointerId !== e.pointerId
    ) {
      return;
    }
    e.preventDefault();

    const overlayRect = overlay.getBoundingClientRect();
    if (overlayRect.width <= 0 || overlayRect.height <= 0) return;
    const events =
      typeof e.getCoalescedEvents === 'function' ? e.getCoalescedEvents() : [e];
    const list = events.length > 0 ? events : [e];
    const pts = activeInkStroke.stroke.points;
    let added = false;

    for (const ev of list) {
      const vx = (ev.clientX - overlayRect.left) / overlayRect.width;
      const vy = (ev.clientY - overlayRect.top) / overlayRect.height;
      const pt = viewportToCanonicalPoint(vx, vy, rotationDeg);
      const prev = pts[pts.length - 1];
      const dx = pt[0] - prev[0];
      const dy = pt[1] - prev[1];
      if (dx * dx + dy * dy < 0.0000025) continue;
      const pressure =
        ev.pointerType === 'pen' && ev.pressure > 0
          ? Math.max(0.15, Math.min(1, ev.pressure))
          : 0.55;
      pts.push([pt[0], pt[1], pressure]);
      added = true;
    }

    if (added) {
      activeInkStroke = {
        ...activeInkStroke,
        stroke: { ...activeInkStroke.stroke, points: pts },
      };
    }
  }

  function handleInkPointerUp(pageOrd: number, e: PointerEvent) {
    const overlay = e.currentTarget as HTMLElement;
    try {
      overlay.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore
    }

    if (
      textCreateDrag &&
      textCreateDrag.pageOrd === pageOrd &&
      textCreateDrag.pointerId === e.pointerId
    ) {
      const drag = textCreateDrag;
      textCreateDrag = null;
      const rawX = Math.min(drag.startVx, drag.curVx);
      const rawY = Math.min(drag.startVy, drag.curVy);
      const rawW = Math.abs(drag.curVx - drag.startVx);
      const rawH = Math.abs(drag.curVy - drag.startVy);
      const isDraggedBox = rawW >= 0.035 || rawH >= 0.025;
      const w = isDraggedBox ? Math.max(MIN_TEXT_BOX_W, Math.min(0.98, rawW)) : DEFAULT_TEXT_BOX_W;
      const h = isDraggedBox ? Math.max(MIN_TEXT_BOX_H, Math.min(0.98, rawH)) : DEFAULT_TEXT_BOX_H;
      const vpRect: NormalizedRect = {
        x: Math.max(0.008, Math.min(0.992 - w, isDraggedBox ? rawX : drag.startVx)),
        y: Math.max(0.008, Math.min(0.992 - h, isDraggedBox ? rawY : drag.startVy)),
        w,
        h,
      };
      const canonicalRect =
        rotationDeg === 0 ? vpRect : viewportRectToCanonicalRect(vpRect, rotationDeg);
      activeTextBox = {
        annotationId: null,
        pageOrd,
        canonicalRect,
        draft: '',
        color: inkColor,
        fontFamily: textFontFamily,
        fontSizePt: textFontSizePt,
      };
      return;
    }

    if (activeEraser && activeEraser.pageOrd === pageOrd && activeEraser.pointerId === e.pointerId) {
      const done = activeEraser;
      activeEraser = null;
      const activeFid = fileId;
      const aspect = pageAspectRatio(pageOrd);

      if (done.touchedAnnIds.size > 0) {
        inkSavingPromise = inkSavingPromise
          .then(async () => {
            for (const annId of done.touchedAnnIds) {
              const ann = annotations.find((a) => a.id === annId);
              if (!ann || ann.kind !== 'ink') continue;
              const kept = (ann.strokes ?? []).filter((s) => !done.erasedIds.has(s.id));
              if (kept.length === 0) {
                // Strictly delete emptied ink notes so zero ghost rows remain (keeps `hasNotes` accurate!)
                await api.deleteFileAnnotation(ann.id);
              } else {
                const nextRect = computeStrokesBoundingRect(kept);
                const preview = renderInkPreviewDataUrl(kept, aspect);
                await api.updateFileAnnotation(ann.id, {
                  strokes: kept,
                  rects: nextRect ? [nextRect] : ann.rects,
                  image_data_url: preview,
                });
              }
            }
            erasedPreviewIds = new Set();
            if (!destroyed && activeFid === fileId) {
              await refreshAnnotations(activeFid);
              onAnnotationsChanged?.();
            }
          })
          .catch((err) => {
            erasedPreviewIds = new Set();
            onStatusMessage?.(
              lang === 'en' ? `Eraser error: ${String(err)}` : `Errore gomma: ${String(err)}`
            );
          });
      } else {
        erasedPreviewIds = new Set();
      }
      return;
    }

    if (
      !activeInkStroke ||
      activeInkStroke.pageOrd !== pageOrd ||
      activeInkStroke.pointerId !== e.pointerId
    ) {
      return;
    }

    const finished = activeInkStroke.stroke;
    activeInkStroke = null;
    const simplified: InkStroke = {
      ...finished,
      points: simplifyStrokePoints(finished.points),
    };
    if (simplified.points.length === 0) return;

    const existing = pendingInkByPage[pageOrd] ?? [];
    pendingInkByPage = {
      ...pendingInkByPage,
      [pageOrd]: [...existing, simplified],
    };
    inkUndoStack = [...inkUndoStack.slice(-39), { kind: 'draw', pageOrd, stroke: simplified }];
    inkRedoStack = [];
    scheduleInkFlush(pageOrd);
  }

  async function handleInkUndo() {
    if (inkUndoStack.length === 0) return;
    const last = inkUndoStack[inkUndoStack.length - 1];
    inkUndoStack = inkUndoStack.slice(0, -1);
    inkRedoStack = [...inkRedoStack.slice(-39), last];

    // 1. Check if stroke is still pending in local buffer
    const pending = pendingInkByPage[last.pageOrd];
    if (pending && pending.some((s) => s.id === last.stroke.id)) {
      const kept = pending.filter((s) => s.id !== last.stroke.id);
      const next = { ...pendingInkByPage };
      if (kept.length === 0) delete next[last.pageOrd];
      else next[last.pageOrd] = kept;
      pendingInkByPage = next;
      return;
    }

    // 2. Otherwise remove stroke from persisted SQLite annotation (chained onto inkSavingPromise)
    const activeFid = fileId;
    inkSavingPromise = inkSavingPromise
      .then(async () => {
        if (destroyed || activeFid !== fileId) return;
        const owner = annotations.find(
          (a) =>
            a.page_ord === last.pageOrd &&
            a.kind === 'ink' &&
            a.strokes?.some((s) => s.id === last.stroke.id)
        );
        if (!owner) return;
        const kept = (owner.strokes ?? []).filter((s) => s.id !== last.stroke.id);
        if (kept.length === 0) {
          await api.deleteFileAnnotation(owner.id);
        } else {
          const nextRect = computeStrokesBoundingRect(kept);
          const preview = renderInkPreviewDataUrl(kept, pageAspectRatio(last.pageOrd));
          await api.updateFileAnnotation(owner.id, {
            strokes: kept,
            rects: nextRect ? [nextRect] : owner.rects,
            image_data_url: preview,
          });
        }
        if (!destroyed && activeFid === fileId) {
          await refreshAnnotations(activeFid);
          onAnnotationsChanged?.();
        }
      })
      .catch(() => {});
    return inkSavingPromise;
  }

  async function handleInkRedo() {
    if (inkRedoStack.length === 0) return;
    const item = inkRedoStack[inkRedoStack.length - 1];
    inkRedoStack = inkRedoStack.slice(0, -1);
    inkUndoStack = [...inkUndoStack.slice(-39), item];
    const existing = pendingInkByPage[item.pageOrd] ?? [];
    pendingInkByPage = {
      ...pendingInkByPage,
      [item.pageOrd]: [...existing, item.stroke],
    };
    scheduleInkFlush(item.pageOrd);
  }

  async function handleUpdateAnnotation(
    id: number,
    noteMarkdown: string,
    color?: string,
    inkTranscript?: string | null,
    quotedText?: string | null
  ) {
    await api.updateFileAnnotation(id, {
      note_markdown: noteMarkdown,
      color: color ?? null,
      ...(inkTranscript !== undefined ? { ink_transcript: inkTranscript } : {}),
      ...(quotedText !== undefined ? { quoted_text: quotedText } : {}),
    });
    await refreshAnnotations(fileId);
    onAnnotationsChanged?.();
  }

  async function handleDeleteAnnotation(id: number) {
    await api.deleteFileAnnotation(id);
    await refreshAnnotations(fileId);
    onAnnotationsChanged?.();
  }

  async function handleExportAnnotationsMarkdown() {
    try {
      const safeTitle = (info?.title || 'annotazioni')
        .replace(/[^a-zA-Z0-9_-]+/g, '_')
        .slice(0, 48);
      const outPath = await saveFileDialog({
        defaultPath: `${safeTitle}_note.md`,
        filters: [{ name: 'Markdown', extensions: ['md'] }],
      });
      if (!outPath) return;
      await api.exportAnnotationsMarkdown(fileId, outPath);
      onStatusMessage?.(
        lang === 'en'
          ? `Annotations exported to ${outPath}`
          : `Annotazioni esportate in ${outPath}`
      );
    } catch (e) {
      onStatusMessage?.(
        lang === 'en'
          ? `Failed exporting notes: ${String(e)}`
          : `Errore esportazione note: ${String(e)}`
      );
    }
  }

  async function handleExportAnnotatedPdf() {
    if (!info || info.format !== 'pdf') return;
    try {
      await flushAllPendingInk();
      const safeTitle = (info.title || 'documento')
        .replace(/[^a-zA-Z0-9_-]+/g, '_')
        .slice(0, 48);
      const outPath = await saveFileDialog({
        defaultPath: `${safeTitle}_annotato.pdf`,
        filters: [{ name: 'PDF', extensions: ['pdf'] }],
      });
      if (!outPath) return;
      const rep = await api.exportAnnotatedPdf(fileId, outPath);
      onStatusMessage?.(
        lang === 'en'
          ? `Annotated PDF copy saved (${rep.annotations_rendered} annotations across ${rep.pages_annotated} pages)`
          : `Copia PDF annotata salvata (${rep.annotations_rendered} annotazioni su ${rep.pages_annotated} pagine)`
      );
    } catch (e) {
      onStatusMessage?.(
        lang === 'en'
          ? `Annotated PDF export failed: ${String(e)}`
          : `Errore esportazione copia PDF: ${String(e)}`
      );
    }
  }

  async function handleRetranscribeInk(id: number) {
    try {
      const updated = await api.retranscribeInkAnnotation(id);
      annotations = annotations.map((a) => (a.id === updated.id ? updated : a));
      onAnnotationsChanged?.();
      const recognized = updated.quoted_text?.trim() || updated.ink_transcript?.trim() || '';
      if (recognized) {
        onStatusMessage?.(
          lang === 'en'
            ? `OCR updated: “${recognized.slice(0, 80)}”`
            : `OCR aggiornato: «${recognized.slice(0, 80)}»`
        );
      } else {
        onStatusMessage?.(
          lang === 'en'
            ? 'No text recognized by the configured OCR engine.'
            : 'Nessun testo riconosciuto dal motore OCR configurato.'
        );
      }
    } catch (e) {
      onStatusMessage?.(
        lang === 'en'
          ? `Handwriting OCR error: ${String(e)}`
          : `Errore OCR nota: ${String(e)}`
      );
    }
  }

  const INLINE_PDF_MAX_BYTES = 2 * 1024 * 1024;

  async function loadDocument(activeFid: number) {
    const seq = ++loadSeq;
    docSearchSeq++;
    searchingDoc = false;
    docSearchMatches = [];
    docSearchIdx = 0;
    jumpBackStack = [];
    jumpForwardStack = [];
    selectionPopover = null;
    snipMode = false;
    snipDrag = null;
    snipPopover = null;
    void flushAllPendingInk();
    void commitActiveTextBox();
    inkMode = false;
    activeTextBox = null;
    selectedTextBoxId = null;
    textCreateDrag = null;
    boxTransform = null;
    hideAnnotations = false;
    statements = [];
    statementsLoading = true;
    activeInkStroke = null;
    activeEraser = null;
    erasedPreviewIds = new Set();
    inkUndoStack = [];
    inkRedoStack = [];
    clearLinkPreviewTimers();
    linkPreview = null;
    linkPreviewCache.clear();
    readingStateInitialized = false;
    loading = true;
    loadError = null;
    djvuSpansCache = {};
    djvuSpansOrder.length = 0;
    djvuSpansInFlight.clear();
    pdfSearchItemsCache.clear();
    pdfOcrSpansCache.clear();
    revokeAllDjvuUrls();

    if (activeLoadingTask) {
      try {
        await activeLoadingTask.destroy?.();
      } catch {
        // Ignore cancellation
      }
      activeLoadingTask = null;
    }
    if (pdfDoc) {
      const prevDoc = pdfDoc;
      pdfDoc = null;
      try {
        await prevDoc.destroy();
      } catch {
        // Ignore cleanup
      }
    }

    try {
      const [docInfo, anns, stmts] = await Promise.all([
        api.getViewerDoc(activeFid),
        api.listFileAnnotations(activeFid).catch(() => [] as FileAnnotation[]),
        api.listFileStatements(activeFid).catch(() => [] as FileStatementItem[]),
      ]);
      if (destroyed || seq !== loadSeq || fileId !== activeFid) return;
      info = docInfo;
      annotations = anns;
      statements = stmts;
      statementsLoading = false;

      // Restore saved zoom & rotation per file
      if (
        docInfo.zoom_mode === 'fit-width' ||
        docInfo.zoom_mode === 'fit-page' ||
        docInfo.zoom_mode === 'custom'
      ) {
        zoomMode = docInfo.zoom_mode;
      }
      if (docInfo.custom_zoom && docInfo.custom_zoom >= 0.35 && docInfo.custom_zoom <= 4.0) {
        customZoom = docInfo.custom_zoom;
      }
      rotationDeg = (((docInfo.rotation_deg ?? 0) % 360) + 360) % 360;

      if (!docInfo.is_available) {
        loadError = tr(lang, 'unavailableFolderReason') + '.';
        loading = false;
        return;
      }

      if (docInfo.format === 'pdf') {
        const totalSize = docInfo.byte_size || 0;
        if (totalSize === 0) {
          throw new Error(
            lang === 'en' ? 'PDF file is empty (0 bytes).' : 'Il file PDF risulta vuoto (0 byte).'
          );
        }

        const pdfjsLib = await loadPdfJs();
        if (destroyed || seq !== loadSeq || fileId !== activeFid) return;
        pdfjsMod = pdfjsLib;

        let loadingTask;
        if (totalSize <= INLINE_PDF_MAX_BYTES) {
          const fullBuf = toUint8Array(await api.readPdfRange(activeFid, 0, totalSize));
          if (destroyed || seq !== loadSeq || fileId !== activeFid) return;
          loadingTask = pdfjsLib.getDocument({
            data: fullBuf,
            isOffscreenCanvasSupported: false,
            isImageDecoderSupported: false,
            useSystemFonts: true,
          });
        } else {
          const chunkSize = 65536;
          const initialBytes = toUint8Array(
            await api.readPdfRange(activeFid, 0, Math.min(chunkSize, totalSize))
          );
          if (destroyed || seq !== loadSeq || fileId !== activeFid) return;
          const transport = createPdfRangeTransport(
            pdfjsLib,
            totalSize,
            initialBytes,
            async (begin, len) => toUint8Array(await api.readPdfRange(activeFid, begin, len)),
            () => destroyed || seq !== loadSeq || fileId !== activeFid,
            (err) => {
              if (!destroyed && seq === loadSeq && !loadError) {
                loadError =
                  lang === 'en'
                    ? `PDF read error: ${String(err)}`
                    : `Errore lettura PDF: ${String(err)}`;
              }
            }
          );
          loadingTask = pdfjsLib.getDocument({
            range: transport,
            length: totalSize,
            rangeChunkSize: chunkSize,
            disableAutoFetch: true,
            disableStream: true,
            isOffscreenCanvasSupported: false,
            isImageDecoderSupported: false,
            useSystemFonts: true,
          });
        }

        activeLoadingTask = loadingTask;
        const loaded = await loadingTask.promise;
        if (activeLoadingTask === loadingTask) {
          activeLoadingTask = null;
        }
        if (destroyed || seq !== loadSeq || fileId !== activeFid) {
          await loaded.destroy();
          return;
        }
        pdfDoc = loaded;
        if (!docInfo.pages.length && loaded.numPages > 0) {
          const firstPage = await loaded.getPage(1);
          const vp = firstPage.getViewport({ scale: 1 });
          pdfDefaultSize = { w: vp.width, h: vp.height };
          firstPage.cleanup();
        }
        if (docInfo.page_count === 0) {
          info = { ...docInfo, page_count: loaded.numPages };
        }
      }

      if (destroyed || seq !== loadSeq) return;
      loading = false;
      await tick();
      if (destroyed || seq !== loadSeq) return;
      if (scrollEl && scrollEl.clientWidth > 0) {
        containerWidth = scrollEl.clientWidth;
        containerHeight = scrollEl.clientHeight;
      }

      // Resume last saved reading position unless caller requested an explicit search/citation jump
      const resumePage =
        !explicitPageJump &&
        highlightRects.length === 0 &&
        targetPage <= 1 &&
        docInfo.last_page_ord &&
        docInfo.last_page_ord > 1
          ? Math.min(docInfo.last_page_ord, pageCount || docInfo.last_page_ord)
          : targetPage || 1;

      await scrollToPage(resumePage, highlightRects);
      readingStateInitialized = true;
      void api
        .upsertReadingState(activeFid, {
          last_page_ord: resumePage,
          zoom_mode: zoomMode,
          custom_zoom: customZoom,
          rotation_deg: rotationDeg,
          touch_opened: true,
        })
        .catch(() => {});
    } catch (e) {
      if (!destroyed && seq === loadSeq) {
        loadError =
          lang === 'en'
            ? `Unable to open document: ${String(e)}`
            : `Impossibile aprire il documento: ${String(e)}`;
        loading = false;
      }
    }
  }

  $effect(() => {
    const fid = fileId;
    untrack(() => {
      void loadDocument(fid);
    });
  });

  $effect(() => {
    const p = targetPage;
    const rects = highlightRects;
    const ready = !loading && info !== null && readingStateInitialized;
    if (ready && p >= 1 && (explicitPageJump || rects.length > 0)) {
      untrack(() => {
        void scrollToPage(p, rects);
      });
    }
  });

  $effect(() => {
    if (!info || loading || info.format !== 'djvu') return;
    const { start, end } = visibleRange;
    const slots = pageSlots.slots;
    const seq = loadSeq;
    untrack(() => {
      for (let p = start; p <= end; p++) {
        const slot = slots[p - 1];
        const dpi = slot && slot.scale > 1.3 ? 200 : 150;
        void ensureDjvuPageImage(p, dpi, seq);
        void ensureDjvuText(p, seq);
      }
    });
  });

  function insertBoundedDjvuUrl(key: string, url: string) {
    const next = { ...djvuImgUrls, [key]: url };
    djvuImgOrder.push(key);
    if (djvuImgOrder.length > DJVU_IMG_CACHE_LIMIT) {
      const { start, end } = visibleRange;
      const tStart = thumbWindow.start;
      const tEnd = thumbWindow.end;
      let i = 0;
      while (djvuImgOrder.length > DJVU_IMG_CACHE_LIMIT && i < djvuImgOrder.length) {
        const candKey = djvuImgOrder[i];
        const parts = candKey.split(':');
        const pg = Number(parts[1] ?? '0');
        const dpi = Number(parts[2] ?? '0');
        const pinMain = dpi !== 60 && pg >= start && pg <= end;
        const pinThumb = dpi === 60 && pg >= tStart && pg <= tEnd;
        if (!pinMain && !pinThumb) {
          djvuImgOrder.splice(i, 1);
          const oldUrl = next[candKey];
          if (oldUrl) {
            URL.revokeObjectURL(oldUrl);
            delete next[candKey];
          }
        } else {
          i++;
        }
      }
    }
    djvuImgUrls = next;
  }

  async function ensureDjvuPageImage(pageOrd: number, dpi: number, seq = loadSeq) {
    const activeFid = fileId;
    const key = `${activeFid}:${pageOrd}:${dpi}`;
    if (djvuImgUrls[key] || djvuInFlight.has(key)) return;
    djvuInFlight.add(key);
    try {
      const ab = await api.renderDjvuPage(activeFid, pageOrd, dpi);
      if (destroyed || seq !== loadSeq || fileId !== activeFid) return;
      const bytes = toUint8Array(ab);
      const url = URL.createObjectURL(new Blob([bytes], { type: 'image/png' }));
      if (destroyed || seq !== loadSeq || fileId !== activeFid) {
        URL.revokeObjectURL(url);
        return;
      }
      insertBoundedDjvuUrl(key, url);
    } catch (e) {
      if (
        !destroyed &&
        seq === loadSeq &&
        fileId === activeFid &&
        dpi !== 60 &&
        pageOrd === currentPage &&
        Object.keys(djvuImgUrls).length === 0 &&
        !loadError
      ) {
        loadError =
          lang === 'en'
            ? `Unable to render DjVu page: ${String(e)}`
            : `Impossibile renderizzare la pagina DjVu: ${String(e)}`;
      }
    } finally {
      djvuInFlight.delete(key);
    }
  }

  function djvuThumbAction(_node: HTMLElement, pageOrd: number) {
    const timer = setTimeout(() => {
      if (!destroyed) {
        void ensureDjvuPageImage(pageOrd, 60);
      }
    }, 45);
    return {
      destroy() {
        clearTimeout(timer);
      },
    };
  }

  async function ensureDjvuText(pageOrd: number, seq = loadSeq) {
    if (djvuSpansCache[pageOrd] !== undefined || djvuSpansInFlight.has(pageOrd)) return;
    djvuSpansInFlight.add(pageOrd);
    const activeFid = fileId;
    try {
      const spans = await api.getDjvuPageText(activeFid, pageOrd);
      if (destroyed || seq !== loadSeq || fileId !== activeFid) return;
      const next = { ...djvuSpansCache, [pageOrd]: spans };
      if (!djvuSpansOrder.includes(pageOrd)) {
        djvuSpansOrder.push(pageOrd);
      }
      let scanIdx = 0;
      while (djvuSpansOrder.length > DJVU_SPANS_CACHE_LIMIT && scanIdx < djvuSpansOrder.length) {
        const cand = djvuSpansOrder[scanIdx];
        if (cand < visibleRange.start || cand > visibleRange.end) {
          djvuSpansOrder.splice(scanIdx, 1);
          delete next[cand];
        } else {
          scanIdx++;
        }
      }
      djvuSpansCache = next;
    } catch {
      if (!destroyed && seq === loadSeq && fileId === activeFid) {
        djvuSpansCache = { ...djvuSpansCache, [pageOrd]: [] };
      }
    } finally {
      djvuSpansInFlight.delete(pageOrd);
    }
  }

  function thumbAction(canvas: HTMLCanvasElement, pageOrd: number) {
    let cancelled = false;
    let activeTask: RenderTask | null = null;
    let renderedThumbPage: PDFPageProxy | null = null;

    const debounceTimer = setTimeout(() => {
      void (async () => {
        const doc = pdfDoc;
        if (!doc || cancelled || destroyed) return;
        try {
          const page = await doc.getPage(pageOrd);
          if (cancelled || destroyed || pdfDoc !== doc) {
            page.cleanup();
            return;
          }
          renderedThumbPage = page;
          const vp = page.getViewport({ scale: 0.2 });
          canvas.width = Math.max(1, Math.floor(vp.width));
          canvas.height = Math.max(1, Math.floor(vp.height));
          const ctx = canvas.getContext('2d');
          if (!ctx) return;
          const task = page.render({ canvasContext: ctx, viewport: vp });
          activeTask = task;
          await task.promise;
          activeTask = null;
        } catch {
          // Ignore transient thumbnail errors
        }
      })();
    }, 45);

    return {
      destroy() {
        cancelled = true;
        clearTimeout(debounceTimer);
        if (activeTask) {
          try {
            activeTask.cancel();
          } catch {
            // Ignore cancellation
          }
          activeTask = null;
        }
        canvas.width = 0;
        canvas.height = 0;
        if (renderedThumbPage) {
          if (pageOrd < visibleRange.start || pageOrd > visibleRange.end) {
            try {
              renderedThumbPage.cleanup();
            } catch {
              // Ignore cleanup
            }
          }
          renderedThumbPage = null;
        }
      },
    };
  }

  function handleGoToSubmit(e: Event) {
    e.preventDefault();
    const pages: FilePageInfo[] = info?.pages ?? [];
    const target = resolveGoToPage(goToInput, pageCount, pages);
    if (target !== null) {
      jumpToPage(target, [], true);
    }
  }

  async function openFindBar() {
    findBarOpen = true;
    await tick();
    findInputEl?.focus();
    findInputEl?.select();
  }

  function closeFindBar() {
    findBarOpen = false;
    docSearchSeq++;
    searchingDoc = false;
    docSearchMatches = [];
    docSearchIdx = 0;
  }

  async function runInDocSearch(e?: Event) {
    e?.preventDefault();
    const q = docSearchQuery.trim();
    if (!q || !info) {
      docSearchMatches = [];
      docSearchIdx = 0;
      return;
    }
    const seq = ++docSearchSeq;
    const activeLoad = loadSeq;
    const rot = rotationDeg;
    searchingDoc = true;
    const allMatches: InDocSearchMatch[] = [];
    try {
      if (info.format === 'pdf' && pdfDoc && pdfjsMod) {
        const doc = pdfDoc;
        const pdfjsLib = pdfjsMod;
        const fid = fileId;
        const hasOcr = Boolean(info.has_ocr_text);
        for (let p = 1; p <= doc.numPages; p++) {
          if (destroyed || seq !== docSearchSeq || activeLoad !== loadSeq) return;
          const cacheKey = `${p}:${rot}`;
          let items = pdfSearchItemsCache.get(cacheKey);
          if (!items) {
            const page = await doc.getPage(p);
            try {
              const vp = page.getViewport({ scale: 1, rotation: (page.rotate + rot) % 360 });
              const tc = await page.getTextContent();
              items = pdfTextContentToPositionedItems(tc.items, vp, pdfjsLib.Util.transform);
              if (items.length === 0 && hasOcr) {
                let ocrSpans = pdfOcrSpansCache.get(p);
                if (ocrSpans === undefined) {
                  ocrSpans = await api.getPageOcrSpans(fid, p).catch(() => [] as ExtractedSpan[]);
                  pdfOcrSpansCache.set(p, ocrSpans);
                }
                const mappedSpans =
                  rot === 0
                    ? ocrSpans
                    : ocrSpans.map((sp) => ({
                        ...sp,
                        bbox: canonicalRectToViewportRect(sp.bbox, rot),
                      }));
                items = djvuSpansToPositionedItems(mappedSpans);
              }
              if (pdfSearchItemsCache.size > 400) {
                const firstKey = pdfSearchItemsCache.keys().next().value;
                if (firstKey) pdfSearchItemsCache.delete(firstKey);
              }
              pdfSearchItemsCache.set(cacheKey, items);
            } finally {
              if (p < visibleRange.start || p > visibleRange.end) {
                page.cleanup();
              }
            }
          }
          const found = findMatchesInPositionedItems(items, q, p);
          for (const m of found) allMatches.push(m);
          if (p % 25 === 0) {
            await new Promise((r) => setTimeout(r, 0));
          }
        }
      } else if (info.format === 'djvu') {
        const total = info.page_count;
        const fid = fileId;
        for (let p = 1; p <= total; p++) {
          if (destroyed || seq !== docSearchSeq || activeLoad !== loadSeq) return;
          const spans = djvuSpansCache[p] ?? (await api.getDjvuPageText(fid, p).catch(() => []));
          const mappedSpans =
            rot === 0
              ? spans
              : spans.map((sp) => ({
                  ...sp,
                  bbox: canonicalRectToViewportRect(sp.bbox, rot),
                }));
          const items = djvuSpansToPositionedItems(mappedSpans);
          const found = findMatchesInPositionedItems(items, q, p);
          for (const m of found) allMatches.push(m);
          if (p % 15 === 0) {
            await new Promise((r) => setTimeout(r, 0));
          }
        }
      }
      if (destroyed || seq !== docSearchSeq || activeLoad !== loadSeq) return;
      docSearchMatches = allMatches;
      // Start at the first match on or after currentPage for natural reading flow
      const firstFromCurrent = allMatches.findIndex((m) => m.pageOrd >= currentPage);
      docSearchIdx = firstFromCurrent >= 0 ? firstFromCurrent : 0;
      if (allMatches.length > 0) {
        const active = allMatches[docSearchIdx];
        jumpToPage(active.pageOrd, active.rects, true);
      }
    } finally {
      if (!destroyed && seq === docSearchSeq) {
        searchingDoc = false;
      }
    }
  }

  function stepDocSearch(delta: number) {
    if (!docSearchMatches.length) return;
    docSearchIdx = (docSearchIdx + delta + docSearchMatches.length) % docSearchMatches.length;
    const m = docSearchMatches[docSearchIdx];
    void scrollToPage(m.pageOrd, m.rects);
  }

  function handleWindowKeydown(e: KeyboardEvent) {
    if (destroyed || !isKeyboardActive) return;
    const mod = e.metaKey || e.ctrlKey;
    if (mod && e.shiftKey && e.key.toLowerCase() === 's') {
      e.preventDefault();
      if (!snipMode && inkMode) {
        toggleInkMode(false);
      }
      snipMode = !snipMode;
      snipDrag = null;
      snipPopover = null;
      selectionPopover = null;
      return;
    }
    if (mod && e.shiftKey && e.key.toLowerCase() === 'd') {
      e.preventDefault();
      toggleInkMode();
      return;
    }
    if (inkMode && mod && e.key.toLowerCase() === 'z') {
      const target = e.target as HTMLElement | null;
      const inEditable =
        target &&
        (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable);
      if (!inEditable) {
        e.preventDefault();
        if (e.shiftKey) void handleInkRedo();
        else void handleInkUndo();
        return;
      }
    }
    if (mod && !e.shiftKey && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      void openFindBar();
      return;
    }
    if (e.altKey && !mod && e.key === 'ArrowLeft') {
      if (jumpBackStack.length > 0) {
        e.preventDefault();
        navigateJumpBack();
      }
      return;
    }
    if (e.altKey && !mod && e.key === 'ArrowRight') {
      if (jumpForwardStack.length > 0) {
        e.preventDefault();
        navigateJumpForward();
      }
      return;
    }
    if (e.key === 'Escape') {
      let handled = true;
      if (activeTextBox) {
        void commitActiveTextBox();
      } else if (selectedTextBoxId !== null) {
        selectedTextBoxId = null;
      } else if (snipPopover) {
        snipPopover = null;
      } else if (snipMode) {
        snipMode = false;
        snipDrag = null;
      } else if (inkMode) {
        toggleInkMode(false);
      } else if (selectionPopover) {
        selectionPopover = null;
      } else if (showViewPopover) {
        showViewPopover = false;
      } else if (findBarOpen) {
        closeFindBar();
      } else {
        handled = false;
      }
      if (handled) {
        e.preventDefault();
        e.stopImmediatePropagation();
      }
    }
  }

  let resizeObserver: ResizeObserver | null = null;
  onMount(() => {
    if (scrollEl) {
      if (scrollEl.clientWidth > 0) {
        containerWidth = scrollEl.clientWidth;
        containerHeight = scrollEl.clientHeight;
      }
      resizeObserver = new ResizeObserver((entries) => {
        for (const ent of entries) {
          if (ent.contentRect.width > 0) {
            containerWidth = ent.contentRect.width;
          }
          if (ent.contentRect.height > 0) {
            containerHeight = ent.contentRect.height;
          }
        }
      });
      resizeObserver.observe(scrollEl);
    }
    const detachDragEnd = onTextSelectionDragEnd(() => {
      if (!scrollEl || destroyed) return;
      const sel = window.getSelection();
      if (!sel || sel.isCollapsed || sel.rangeCount === 0) return;
      const startNode = sel.getRangeAt(0).startContainer;
      const startEl =
        startNode instanceof HTMLElement ? startNode : startNode.parentElement;
      if (startEl && scrollEl.contains(startEl)) {
        handleViewportMouseUp(true);
      }
    });
    void listen<{ file_id: number | null; blake3_hash: string; annotation_id: number }>(
      'papero://annotation-updated',
      (ev) => {
        if (destroyed) return;
        const p = ev.payload;
        if (p.file_id === fileId || (info?.blake3_hash && p.blake3_hash === info.blake3_hash)) {
          void refreshAnnotations(fileId);
          onAnnotationsChanged?.();
        }
      }
    )
      .then((unlisten) => {
        if (destroyed) unlisten();
        else unlistenAnnotationUpdated = unlisten;
      })
      .catch(() => {});
    return () => {
      detachDragEnd();
    };
  });

  onDestroy(() => {
    const hadPendingAnnotations =
      Object.values(pendingInkByPage).some((arr) => arr.length > 0) || Boolean(activeTextBox);
    const flushPromises = [flushAllPendingInk(), commitActiveTextBox()];
    if (hadPendingAnnotations) {
      void Promise.allSettled(flushPromises).then(() => {
        onAnnotationsChanged?.();
      });
    }
    unlistenAnnotationUpdated?.();
    unlistenAnnotationUpdated = null;
    flushReadingStateNow();
    destroyed = true;
    loadSeq++;
    docSearchSeq++;
    if (scrollRafId !== null) {
      cancelAnimationFrame(scrollRafId);
      scrollRafId = null;
    }
    if (readingStateSaveTimer) {
      clearTimeout(readingStateSaveTimer);
      readingStateSaveTimer = null;
    }
    clearLinkPreviewTimers();
    linkPreviewCache.clear();
    resizeObserver?.disconnect();
    djvuSpansInFlight.clear();
    pdfSearchItemsCache.clear();
    pdfOcrSpansCache.clear();
    revokeAllDjvuUrls();
    if (activeLoadingTask) {
      try {
        void activeLoadingTask.destroy?.();
      } catch {
        // Ignore cleanup
      }
      activeLoadingTask = null;
    }
    if (pdfDoc) {
      const prev = pdfDoc;
      pdfDoc = null;
      void prev.destroy();
    }
  });
</script>

<svelte:window onkeydown={handleWindowKeydown} />


<div class="viewer-shell" bind:this={shellEl}>
  <ViewerToolbar
    {lang}
    {sidebarMode}
    annotationsCount={annotations.length}
    statementsCount={statements.length}
    jumpBackCount={jumpBackStack.length}
    jumpForwardCount={jumpForwardStack.length}
    bind:goToInput
    bind:pageInputEl
    {pageCount}
    {isCurrentPageBookmarked}
    {zoomMode}
    zoomPercent={Math.round(effectiveScaleForPage(currentPage) * 100)}
    matchesCount={matches.length}
    {activeMatchIndex}
    {inkMode}
    {hideAnnotations}
    {snipMode}
    {findBarOpen}
    {showViewPopover}
    {colorMode}
    {spreadMode}
    {rotationDeg}
    {llmProvider}
    hasDocInfo={Boolean(info)}
    {askOpen}
    canOpenExternal={Boolean(onOpenExternal)}
    onToggleThumbnails={async () => {
      const opening = sidebarMode !== 'thumbnails';
      sidebarMode = opening ? 'thumbnails' : 'none';
      if (opening) {
        const nextTop = Math.max(0, (currentPage - 2) * THUMB_ROW_HEIGHT);
        thumbScrollTop = nextTop;
        await tick();
        if (thumbSidebarEl) {
          if (thumbSidebarEl.clientHeight > 0) {
            thumbViewportHeight = thumbSidebarEl.clientHeight;
          }
          thumbSidebarEl.scrollTop = nextTop;
        }
      }
    }}
    onToggleSidebar={(mode) => (sidebarMode = sidebarMode === mode ? 'none' : mode)}
    onJumpBack={navigateJumpBack}
    onJumpForward={navigateJumpForward}
    onGoToSubmit={handleGoToSubmit}
    onToggleBookmark={handleToggleBookmark}
    onSetZoomMode={(mode) => {
      zoomMode = mode;
      scheduleReadingStateSave(false);
    }}
    onZoomStep={(delta) => {
      const curScale = effectiveScaleForPage(currentPage);
      zoomMode = 'custom';
      customZoom = Math.max(0.4, Math.min(3.5, curScale + delta));
      scheduleReadingStateSave(false);
    }}
    {onSelectMatchIndex}
    onToggleInkMode={() => toggleInkMode()}
    onToggleHideAnnotations={() => {
      hideAnnotations = !hideAnnotations;
      if (hideAnnotations) {
        void commitActiveTextBox();
        selectedTextBoxId = null;
      }
    }}
    onToggleSnipMode={() => {
      if (!snipMode && inkMode) toggleInkMode(false);
      snipMode = !snipMode;
      snipDrag = null;
      snipPopover = null;
      selectionPopover = null;
    }}
    onToggleFindBar={() => (findBarOpen ? closeFindBar() : openFindBar())}
    onToggleViewPopover={() => (showViewPopover = !showViewPopover)}
    onSetColorMode={setColorMode}
    onSetSpreadMode={(sp) => (spreadMode = sp)}
    onRotateBy={rotateBy}
    onToggleAsk={() => {
      if (!askOpen) askInitialScope = 'document';
      askOpen = !askOpen;
    }}
    onOpenExternal={() => onOpenExternal?.(fileId, currentPage)}
  />

  {#if inkMode}
    <ViewerInkToolbar
      {lang}
      {inkTool}
      {inkColor}
      {inkSize}
      {textFontFamily}
      {textFontSizePt}
      {inkTouchScrolls}
      colors={INK_COLORS}
      canUndo={inkUndoStack.length > 0}
      canRedo={inkRedoStack.length > 0}
      onSelectTool={selectInkTool}
      onSelectColor={(c) => handleSelectToolbarColor(c as InkColor)}
      onSelectSize={(s) => (inkSize = s)}
      onSelectFontFamily={handleSelectTextFontFamily}
      onChangeFontSizePt={handleChangeTextFontSizePt}
      onToggleTouchScroll={(checked) => (inkTouchScrolls = checked)}
      onUndo={() => void handleInkUndo()}
      onRedo={() => void handleInkRedo()}
      onClose={() => toggleInkMode(false)}
    />
  {/if}

  {#if snipMode}
    <div class="snip-mode-banner" role="status">
      <span class="snip-banner-label">
        <Icon name="scissors" size={13} />
        <span>{tr(lang, 'areaSnipBanner')}</span>
      </span>
      <button
        type="button"
        class="snip-banner-cancel"
        onclick={() => {
          snipMode = false;
          snipDrag = null;
        }}
      >
        {tr(lang, 'cancel')}
      </button>
    </div>
  {/if}

  {#if snipPopover && info}
    <ViewerSnipPopover
      {lang}
      documentId={info.document_id}
      pageOrd={snipPopover.pageOrd}
      rect={snipPopover.rect}
      imageDataUrl={snipPopover.imageDataUrl}
      x={snipPopover.x}
      y={snipPopover.y}
      {llmProvider}
      onSaveSnipAnnotation={handleSaveSnipAnnotation}
      {onConsentAccepted}
      {onStatusMessage}
      onClose={() => (snipPopover = null)}
    />
  {/if}

  {#if findBarOpen}
    <form class="floating-find-bar" onsubmit={runInDocSearch}>
      <input
        type="search"
        class="find-input"
        bind:this={findInputEl}
        bind:value={docSearchQuery}
        placeholder={tr(lang, 'findPlaceholder')}
        onkeydown={(e) => {
          if (e.key === 'Enter' && docSearchMatches.length > 0 && !searchingDoc) {
            e.preventDefault();
            stepDocSearch(e.shiftKey ? -1 : 1);
          } else if (e.key === 'Escape') {
            e.preventDefault();
            closeFindBar();
          }
        }}
      />
      <button type="submit" class="v-icon-btn" disabled={searchingDoc} title={tr(lang, 'btnSearch')}>
        {searchingDoc ? '…' : '↵'}
      </button>
      {#if docSearchMatches.length > 0}
        <span class="match-count">{docSearchIdx + 1}/{docSearchMatches.length}</span>
        <button type="button" class="v-icon-btn" title="Shift+Enter" onclick={() => stepDocSearch(-1)}>◀</button>
        <button type="button" class="v-icon-btn" title="Enter" onclick={() => stepDocSearch(1)}>▶</button>
      {:else if docSearchQuery.trim() && !searchingDoc}
        <span class="match-count zero">0</span>
      {/if}
      <button type="button" class="v-icon-btn" title={tr(lang, 'close')} onclick={closeFindBar}>×</button>
    </form>
  {/if}

  {#if linkPreview}
    <ViewerLinkPreview
      {lang}
      {linkPreview}
      {colorMode}
      onMouseEnter={cancelLinkPreviewHide}
      onMouseLeave={handleInternalLinkLeave}
      onJump={(dest) => {
        clearLinkPreviewTimers();
        linkPreview = null;
        if (dest !== undefined) void handleInternalPdfLink(dest);
      }}
      onOpenLibraryDoc={onOpenLibraryDoc
        ? (doc, inSplit) => {
            clearLinkPreviewTimers();
            linkPreview = null;
            onOpenLibraryDoc(doc, inSplit);
          }
        : undefined}
    />
  {/if}

  {#if selectionPopover}
    <ViewerSelectionPopover
      {lang}
      bind:popover={selectionPopover}
      {llmProvider}
      onHighlight={(color) => saveSelectionAnnotation('highlight', color)}
      onStartNote={() => {
        if (selectionPopover) selectionPopover = { ...selectionPopover, addingNote: true };
      }}
      onSaveNote={(color, draft) => saveSelectionAnnotation('note', color, draft)}
      onCancel={() => (selectionPopover = null)}
      onAskSelection={openAskWithSelection}
    />
  {/if}

  <div class="viewer-body">
    {#if sidebarMode !== 'none' && info}
      <aside class="viewer-sidebar" bind:this={thumbSidebarEl} onscroll={handleThumbSidebarScroll}>
        {#if sidebarMode === 'thumbnails'}
          <div
            class="thumbs-list"
            style="padding-top: {thumbWindow.topPad}px; padding-bottom: {thumbWindow.bottomPad}px;"
          >
            {#each thumbWindow.pages as p (p)}
              <button
                type="button"
                class="thumb-item"
                class:current={p === currentPage}
                onclick={() => jumpToPage(p, [], true)}
              >
                {#if info.format === 'pdf'}
                  <canvas use:thumbAction={p} class="thumb-canvas"></canvas>
                {:else}
                  {@const thumbUrl = djvuImgUrls[`${fileId}:${p}:60`]}
                  <div use:djvuThumbAction={p}>
                    {#if thumbUrl}
                      <img
                        src={thumbUrl}
                        alt={lang === 'en' ? `Page ${p}` : `Pagina ${p}`}
                        class="thumb-img"
                      />
                    {:else}
                      <div class="thumb-placeholder">p. {p}</div>
                    {/if}
                  </div>
                {/if}
                <span>p. {p}</span>
              </button>
            {/each}
          </div>
        {:else if sidebarMode === 'outline'}
          <div class="outline-tree">
            {#if info.outline.length === 0}
              <div class="empty-side">{tr(lang, 'noOutlineMsg')}</div>
            {:else}
              {#snippet renderOutline(items: OutlineItem[], depth: number)}
                {#each items as item}
                  <button
                    type="button"
                    class="outline-item"
                    style="padding-left: {8 + Math.min(depth, 5) * 10}px"
                    disabled={!item.page_ord}
                    onclick={() => item.page_ord && jumpToPage(item.page_ord, [], true)}
                  >
                    <span class="out-title">{item.title}</span>
                    {#if item.page_ord}
                      <span class="out-pg">p. {item.page_ord}</span>
                    {/if}
                  </button>
                  {#if item.children.length}
                    {@render renderOutline(item.children, depth + 1)}
                  {/if}
                {/each}
              {/snippet}
              {@render renderOutline(info.outline, 0)}
            {/if}
          </div>
        {:else if sidebarMode === 'annotations'}
          <ViewerAnnotationsPane
            {lang}
            {currentPage}
            format={info.format}
            {annotations}
            onStartVisualTextNote={startVisualTextNoteFromSidebar}
            onEditVisualTextNote={handleEditVisualTextNoteFromSidebar}
            onJump={(p, rects) =>
              jumpToPage(
                p,
                rotationDeg === 0 ? rects : rects.map((r) => canonicalRectToViewportRect(r, rotationDeg)),
                true
              )}
            onUpdateNote={handleUpdateAnnotation}
            onRetranscribeInk={handleRetranscribeInk}
            onDelete={handleDeleteAnnotation}
            onExportMarkdown={handleExportAnnotationsMarkdown}
            onExportAnnotatedPdf={info.format === 'pdf' ? handleExportAnnotatedPdf : undefined}
          />
        {:else if sidebarMode === 'statements'}
          <ViewerStatementsPane
            {lang}
            {statements}
            loading={statementsLoading}
            onJump={(p, rects) =>
              jumpToPage(
                p,
                rotationDeg === 0 ? rects : rects.map((r) => canonicalRectToViewportRect(r, rotationDeg)),
                true
              )}
          />
        {/if}
      </aside>
    {/if}

    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="scroll-viewport mode-{colorMode}"
      bind:this={scrollEl}
      onscroll={handleViewportScroll}
      onmouseup={() => handleViewportMouseUp(false)}
      onpointerdown={(e) => {
        const target = e.target as HTMLElement | null;
        if (target && !target.closest('.visual-text-box')) {
          if (activeTextBox) {
            void commitActiveTextBox();
          }
          if (selectedTextBoxId !== null) {
            selectedTextBoxId = null;
          }
        }
      }}
      onclick={() => {
        if (showViewPopover) showViewPopover = false;
      }}
    >
      {#if loading}
        <div class="center-msg">{tr(lang, 'loadingDocumentMsg')}</div>
      {:else if loadError}
        <div class="center-msg error">{loadError}</div>
      {:else if info}
        <div class="pages-canvas-stage" style="height: {pageSlots.totalHeight}px;">
          {#each visibleSlots as slot (slot.pageOrd)}
            {@const pageAnns = annotationsByPage.get(slot.pageOrd) ?? []}
            {@const pageVisualNotes = pageAnns.filter(isVisualTextBoxNote)}
            {@const pageFindHits = searchMatchesByPage.get(slot.pageOrd) ?? []}
            {@const pageSavedInkPaths = savedInkPathsByPage.get(slot.pageOrd) ?? []}
            {@const pagePendingInkPaths = pendingInkPathsByPage.get(slot.pageOrd) ?? []}
            {@const pageLiveStroke = activeInkStroke?.pageOrd === slot.pageOrd ? activeInkStroke.stroke : null}
            <div
              id={`page-wrap-${fileId}-${slot.pageOrd}`}
              data-page-ord={slot.pageOrd}
              class="page-slot"
              style="top: {slot.top}px; left: {slot.leftPx}px; width: {slot.width}px; height: {slot.height}px;"
            >
              {#if info.format === 'pdf' && pdfDoc && pdfjsMod}
                <PdfPageSurface
                  {lang}
                  pdfjsLib={pdfjsMod}
                  doc={pdfDoc}
                  fileId={info.file_id}
                  hasOcrText={Boolean(info.has_ocr_text)}
                  pageOrd={slot.pageOrd}
                  scale={slot.scale}
                  rotation={rotationDeg}
                  width={slot.width}
                  height={slot.height}
                  ocrSpansCache={pdfOcrSpansCache}
                  onInternalLink={handleInternalPdfLink}
                  onInternalLinkHover={handleInternalLinkHover}
                  onInternalLinkLeave={handleInternalLinkLeave}
                  onExternalLink={handleExternalPdfLink}
                />
              {:else}
                {@const pageDpi = slot.scale > 1.3 ? 200 : 150}
                <DjvuPageSurface
                  {lang}
                  pageOrd={slot.pageOrd}
                  width={slot.width}
                  height={slot.height}
                  {rotationDeg}
                  imgUrl={djvuImgUrls[`${fileId}:${slot.pageOrd}:${pageDpi}`]}
                  spans={djvuSpansCache[slot.pageOrd] ?? []}
                />
              {/if}

              <!-- Saved non-destructive highlight & snip overlays -->
              {#if !hideAnnotations && pageAnns.length > 0}
                <div class="annotation-layer">
                  {#each pageAnns as ann (ann.id)}
                    {#if !isVisualTextBoxNote(ann) && ann.kind !== 'ink'}
                      {#each ann.rects as r}
                        {@const vr = rotationDeg === 0 ? r : canonicalRectToViewportRect(r, rotationDeg)}
                        <div
                          class="ann-rect ann-{ann.color}"
                          class:ann-snip={ann.kind === 'snip'}
                          style="left: {vr.x * 100}%; top: {vr.y * 100}%; width: {vr.w * 100}%; height: {vr.h * 100}%;"
                        ></div>
                      {/each}
                    {/if}
                  {/each}
                </div>
              {/if}

              <ViewerInkLayer
                {lang}
                pageOrd={slot.pageOrd}
                slotWidth={slot.width}
                slotHeight={slot.height}
                slotScale={slot.scale}
                {rotationDeg}
                {colorMode}
                {hideAnnotations}
                {inkMode}
                {inkTool}
                {inkTouchScrolls}
                savedInkPaths={pageSavedInkPaths}
                pendingInkPaths={pagePendingInkPaths}
                liveStroke={pageLiveStroke}
                {erasedPreviewIds}
                {textCreateDrag}
                visualNotes={pageVisualNotes}
                {activeTextBox}
                {selectedTextBoxId}
                {boxTransform}
                {getNoteFontFamily}
                {getNoteFontSizePt}
                onInkPointerDown={handleInkPointerDown}
                onInkPointerMove={handleInkPointerMove}
                onInkPointerUp={handleInkPointerUp}
                onCommitActiveTextBox={commitActiveTextBox}
                onCancelDraftTextBox={() => (activeTextBox = null)}
                onEnterEditTextBox={enterEditTextBox}
                onStartTextBoxTransform={startTextBoxTransform}
                onTextBoxTransformMove={handleTextBoxTransformMove}
                onTextBoxTransformUp={handleTextBoxTransformUp}
                onCancelTextBoxTransform={() => (boxTransform = null)}
                onSelectTextFontFamily={handleSelectTextFontFamily}
                onChangeTextFontSizePt={handleChangeTextFontSizePt}
                onSelectToolbarColor={handleSelectToolbarColor}
                onDeleteVisualTextBox={(annId) => {
                  if (activeTextBox?.annotationId === annId) activeTextBox = null;
                  if (selectedTextBoxId === annId) selectedTextBoxId = null;
                  void handleDeleteAnnotation(annId);
                }}
              />

              {#if snipMode}
                <div
                  class="snip-capture-overlay"
                  onpointerdown={(e) => handleSnipPointerDown(slot.pageOrd, e)}
                  onpointermove={(e) => handleSnipPointerMove(slot.pageOrd, e)}
                  onpointerup={(e) => handleSnipPointerUp(slot.pageOrd, e)}
                  onpointercancel={() => {
                    snipDrag = null;
                  }}
                >
                  {#if snipDrag && snipDrag.pageOrd === slot.pageOrd}
                    {@const dx = Math.min(snipDrag.startX, snipDrag.curX)}
                    {@const dy = Math.min(snipDrag.startY, snipDrag.curY)}
                    {@const dw = Math.abs(snipDrag.curX - snipDrag.startX)}
                    {@const dh = Math.abs(snipDrag.curY - snipDrag.startY)}
                    <div
                      class="snip-drag-box"
                      style="left: {dx}px; top: {dy}px; width: {dw}px; height: {dh}px;"
                    ></div>
                  {/if}
                </div>
              {/if}

              <!-- In-document Find (⌘F) visual highlights -->
              {#if pageFindHits.length > 0}
                <div class="find-highlight-layer">
                  {#each pageFindHits as fh}
                    <div
                      class="find-box"
                      class:active={fh.active}
                      style="left: {fh.rect.x * 100}%; top: {fh.rect.y * 100}%; width: {fh.rect.w * 100}%; height: {fh.rect.h * 100}%;"
                    ></div>
                  {/each}
                </div>
              {/if}

              <!-- Library search passage target highlights -->
              {#if slot.pageOrd === targetPage && highlightRects.length > 0}
                <div class="highlight-layer">
                  {#each highlightRects as rect}
                    {@const vr = rotationDeg === 0 ? rect : canonicalRectToViewportRect(rect, rotationDeg)}
                    <div
                      class="highlight-box"
                      style="left: {vr.x * 100}%; top: {vr.y * 100}%; width: {vr.w * 100}%; height: {vr.h * 100}%;"
                    ></div>
                  {/each}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>

    {#if askOpen && llmProvider !== 'disabled' && info}
      <ViewerAskPanel
        {lang}
        documentId={info.document_id}
        {fileId}
        {currentPage}
        {llmProvider}
        initialScope={askInitialScope}
        selectionText={askSelectionText}
        onJumpToPage={(pg) => jumpToPage(pg, [], true)}
        onClose={() => (askOpen = false)}
        {onConsentAccepted}
      />
    {/if}
  </div>
</div>

<style>
  .viewer-shell {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    overflow: hidden;
  }
  .v-icon-btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 28px;
    height: 28px;
    padding: 0 6px;
    border-radius: 6px;
    font-weight: 600;
  }
  .match-count {
    font-size: 11.5px;
    min-width: 36px;
    text-align: center;
    color: var(--text-muted);
  }
  .match-count.zero {
    color: var(--danger);
  }
  .floating-find-bar {
    position: absolute;
    top: 44px;
    right: 16px;
    z-index: 25;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 5px 7px;
    border-radius: 8px;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.22);
    max-width: calc(100% - 32px);
  }
  .find-input {
    width: 210px;
    min-width: 0;
    flex: 1;
    height: 26px;
    padding: 2px 7px;
    font-size: 12px;
  }
  .viewer-body {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow: hidden;
  }
  .viewer-sidebar {
    width: 224px;
    flex-shrink: 0;
    border-right: 1px solid var(--border);
    background: var(--bg-panel);
    overflow-y: auto;
    padding: 6px;
    contain: content;
  }
  .thumbs-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .thumb-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    height: 168px;
    box-sizing: border-box;
    gap: 4px;
    padding: 6px;
    background: transparent;
  }
  .thumb-item.current {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .thumb-canvas,
  .thumb-img {
    max-width: 150px;
    max-height: 132px;
    border: 1px solid var(--border);
    background: #fff;
    display: block;
  }
  .thumb-placeholder {
    width: 110px;
    height: 132px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border);
    background: #fff;
    color: #94a3b8;
    font-size: 11px;
  }
  .outline-tree {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .outline-item {
    display: flex;
    justify-content: space-between;
    gap: 6px;
    text-align: left;
    border: none;
    background: transparent;
    padding: 4px 6px;
    font-size: 12px;
    min-width: 0;
  }
  .out-title {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .outline-item:hover:not(:disabled) {
    background: var(--accent-soft);
  }
  .out-pg {
    color: var(--text-muted);
    font-size: 11px;
    flex-shrink: 0;
    white-space: nowrap;
  }
  .empty-side {
    padding: 12px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .scroll-viewport {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    overflow-x: auto;
    position: relative;
    background: var(--bg-muted);
    contain: strict;
  }
  .scroll-viewport.mode-sepia {
    background: #e5dcc8;
  }
  .scroll-viewport.mode-night {
    background: #14171d;
  }
  .scroll-viewport.mode-sepia :global(.page-media) {
    filter: sepia(0.32) contrast(0.95) brightness(0.97);
  }
  .scroll-viewport.mode-night :global(.page-media) {
    filter: invert(0.88) hue-rotate(180deg) contrast(0.94);
  }
  .pages-canvas-stage {
    position: relative;
    width: 100%;
  }
  .page-slot {
    position: absolute;
    background: #fff;
    box-shadow: 0 2px 10px rgba(0, 0, 0, 0.16);
    overflow: hidden;
    contain: layout paint;
  }
  .scroll-viewport.mode-night .page-slot {
    background: #1d2128;
  }
  .annotation-layer,
  .find-highlight-layer,
  .highlight-layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
    z-index: 3;
  }
  .ann-rect {
    position: absolute;
    border-radius: 2px;
    mix-blend-mode: multiply;
  }
  .scroll-viewport.mode-night .ann-rect {
    mix-blend-mode: screen;
  }
  .ann-yellow {
    background: rgba(250, 204, 21, 0.34);
  }
  .ann-green {
    background: rgba(74, 222, 128, 0.32);
  }
  .ann-blue {
    background: rgba(96, 165, 250, 0.32);
  }
  .ann-pink {
    background: rgba(244, 114, 182, 0.32);
  }
  .ann-rect.ann-snip {
    background: rgba(59, 130, 246, 0.08);
    border: 1.5px dashed rgba(37, 99, 235, 0.7);
    mix-blend-mode: normal;
  }
  .snip-mode-banner {
    position: absolute;
    top: 44px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 29;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 11px;
    border-radius: 999px;
    background: var(--bg-panel);
    border: 1px solid var(--accent);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.24);
    font-size: 11.5px;
    font-weight: 600;
    color: var(--accent);
    max-width: calc(100% - 28px);
  }
  .snip-banner-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .snip-banner-cancel {
    font-size: 11px;
    padding: 1px 7px;
    border-radius: 999px;
  }
  .snip-capture-overlay {
    position: absolute;
    inset: 0;
    z-index: 8;
    cursor: crosshair;
    touch-action: none;
  }
  .snip-drag-box {
    position: absolute;
    border: 2px dashed var(--accent);
    background: rgba(59, 130, 246, 0.16);
    border-radius: 3px;
    pointer-events: none;
  }
  .find-box {
    position: absolute;
    background: rgba(250, 204, 21, 0.36);
    border: 1px solid rgba(202, 138, 4, 0.55);
    border-radius: 2px;
  }
  .find-box.active {
    background: rgba(249, 115, 22, 0.48);
    border: 1.5px solid #ea580c;
  }
  .highlight-box {
    position: absolute;
    background: var(--highlight);
    border: 1px solid var(--highlight-border);
    border-radius: 2px;
  }
  .center-msg {
    padding: 40px;
    text-align: center;
    color: var(--text-muted);
  }
  .center-msg.error {
    color: var(--danger);
  }
</style>
