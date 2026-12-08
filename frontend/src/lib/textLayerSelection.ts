export interface SpanBox {
  left: number;
  top: number;
  right: number;
  bottom: number;
  charCount: number;
}

export interface CharRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export type CharSnapRole =
  | 'anchor-forward'
  | 'anchor-backward'
  | 'focus-forward'
  | 'focus-backward'
  | 'neutral';

export interface CharOffsetHit {
  offset: number;
  charIndex: number;
  fraction: number;
  insideGlyph: boolean;
}

export interface ClientBox {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

/**
 * Two-tier line-band + inline-distance geometric span finder for PDF.js and DjVu text layers.
 *
 * - Tier 1: If any span's line band overlaps the pointer along the cross-line axis, picks the span
 *   in that band with minimum inline distance (preventing short paragraph lines from jumping down
 *   to the next line AND keeping multi-column pages inside the active column).
 * - Tier 2: When the pointer is in inter-line whitespace, snaps to the nearest line band first and
 *   then picks the closest span along that line.
 */
export function findClosestSpanIndex(
  spans: readonly SpanBox[],
  x: number,
  y: number,
  rotationDeg = 0
): number {
  if (spans.length === 0) return -1;
  const verticalLines = ((rotationDeg % 360) + 360) % 360 % 180 !== 0;
  const cross = verticalLines ? x : y;
  const inline = verticalLines ? y : x;
  const BAND_PAD = 2.0;

  let bestBandIdx = -1;
  let bestBandInlineDist = Infinity;
  let bestBandCenterDist = Infinity;

  let minCrossDist = Infinity;

  for (let i = 0; i < spans.length; i++) {
    const s = spans[i];
    if (s.charCount <= 0) continue;
    const cMin = verticalLines ? s.left : s.top;
    const cMax = verticalLines ? s.right : s.bottom;
    const iMin = verticalLines ? s.top : s.left;
    const iMax = verticalLines ? s.bottom : s.right;

    const crossDist = cross < cMin ? cMin - cross : cross > cMax ? cross - cMax : 0;
    if (crossDist < minCrossDist) {
      minCrossDist = crossDist;
    }

    if (cross >= cMin - BAND_PAD && cross <= cMax + BAND_PAD) {
      const inlineDist = inline < iMin ? iMin - inline : inline > iMax ? inline - iMax : 0;
      const centerDist = Math.abs(cross - (cMin + cMax) * 0.5);
      if (
        inlineDist < bestBandInlineDist - 0.5 ||
        (Math.abs(inlineDist - bestBandInlineDist) <= 0.5 && centerDist < bestBandCenterDist)
      ) {
        bestBandIdx = i;
        bestBandInlineDist = inlineDist;
        bestBandCenterDist = centerDist;
      }
    }
  }

  if (bestBandIdx !== -1) {
    return bestBandIdx;
  }

  const NEAR_LINE_TOL = 4.5;
  let bestGapIdx = -1;
  let bestGapInlineDist = Infinity;
  let bestGapCrossDist = Infinity;

  for (let i = 0; i < spans.length; i++) {
    const s = spans[i];
    if (s.charCount <= 0) continue;
    const cMin = verticalLines ? s.left : s.top;
    const cMax = verticalLines ? s.right : s.bottom;
    const crossDist = cross < cMin ? cMin - cross : cross > cMax ? cross - cMax : 0;
    if (crossDist > minCrossDist + NEAR_LINE_TOL) continue;

    const iMin = verticalLines ? s.top : s.left;
    const iMax = verticalLines ? s.bottom : s.right;
    const inlineDist = inline < iMin ? iMin - inline : inline > iMax ? inline - iMax : 0;

    if (
      inlineDist < bestGapInlineDist - 0.5 ||
      (Math.abs(inlineDist - bestGapInlineDist) <= 0.5 && crossDist < bestGapCrossDist)
    ) {
      bestGapIdx = i;
      bestGapInlineDist = inlineDist;
      bestGapCrossDist = crossDist;
    }
  }

  return bestGapIdx;
}

function unitReadingAxis(charRects: readonly CharRect[], rotationDeg = 0): { ux: number; uy: number } {
  if (charRects.length >= 2) {
    let first: CharRect | null = null;
    let last: CharRect | null = null;
    for (let i = 0; i < charRects.length; i++) {
      const r = charRects[i];
      if (r.right - r.left > 0.05 || r.bottom - r.top > 0.05) {
        if (!first) first = r;
        last = r;
      }
    }
    if (first && last && first !== last) {
      const dx = (last.left + last.right) * 0.5 - (first.left + first.right) * 0.5;
      const dy = (last.top + last.bottom) * 0.5 - (first.top + first.bottom) * 0.5;
      const len = Math.hypot(dx, dy);
      if (len > 0.5) {
        return { ux: dx / len, uy: dy / len };
      }
    }
  }
  const rot = ((rotationDeg % 360) + 360) % 360;
  if (rot === 90) return { ux: 0, uy: 1 };
  if (rot === 180) return { ux: -1, uy: 0 };
  if (rot === 270) return { ux: 0, uy: -1 };
  return { ux: 1, uy: 0 };
}

/**
 * Resolves the exact character offset `0..=charRects.length` inside a span for `(x, y)`,
 * supporting directional start/end glyph inclusion so both left-to-right and right-to-left
 * mouse drags reliably include the starting character under the cursor and stop accurately
 * at the character where the cursor arrives.
 */
export function resolveCharOffsetFromRects(
  charRects: readonly CharRect[],
  x: number,
  y: number,
  role: CharSnapRole = 'neutral',
  rotationDeg = 0
): CharOffsetHit {
  const len = charRects.length;
  if (len === 0) {
    return { offset: 0, charIndex: 0, fraction: 0, insideGlyph: false };
  }

  const { ux, uy } = unitReadingAxis(charRects, rotationDeg);
  const p = x * ux + y * uy;

  let minProj = Infinity;
  let maxProj = -Infinity;
  let chosenIdx = 0;
  let chosenFrac = 0.5;
  let inside = false;
  let bestDist = Infinity;

  for (let i = 0; i < len; i++) {
    const r = charRects[i];
    const c1 = r.left * ux + r.top * uy;
    const c2 = r.right * ux + r.top * uy;
    const c3 = r.left * ux + r.bottom * uy;
    const c4 = r.right * ux + r.bottom * uy;
    const pStart = Math.min(c1, c2, c3, c4);
    const pEnd = Math.max(c1, c2, c3, c4);
    const span = pEnd - pStart;
    if (span <= 0.01) continue;

    if (pStart < minProj) minProj = pStart;
    if (pEnd > maxProj) maxProj = pEnd;

    if (p >= pStart && p <= pEnd) {
      chosenIdx = i;
      chosenFrac = (p - pStart) / span;
      inside = true;
      bestDist = 0;
      break;
    }

    const dist = p < pStart ? pStart - p : p - pEnd;
    if (dist < bestDist) {
      bestDist = dist;
      chosenIdx = i;
      chosenFrac = p < pStart ? 0 : 1;
    }
  }

  if (!Number.isFinite(minProj) || !Number.isFinite(maxProj)) {
    return { offset: 0, charIndex: 0, fraction: 0, insideGlyph: false };
  }

  if (p < minProj - 0.5) {
    return { offset: 0, charIndex: 0, fraction: 0, insideGlyph: false };
  }
  if (p > maxProj + 0.5) {
    return { offset: len, charIndex: len - 1, fraction: 1, insideGlyph: false };
  }

  let offset: number;
  if (!inside) {
    offset = chosenFrac <= 0.5 ? chosenIdx : chosenIdx + 1;
  } else {
    switch (role) {
      case 'anchor-forward':
        // Clicking anywhere across the first character (up to 84%) includes it when dragging forward
        offset = chosenFrac <= 0.84 ? chosenIdx : chosenIdx + 1;
        break;
      case 'focus-forward':
        // Reaching >= 16% into the target character includes it when dragging forward
        offset = chosenFrac >= 0.16 ? chosenIdx + 1 : chosenIdx;
        break;
      case 'anchor-backward':
        // Clicking anywhere across the starting character (>= 16%) includes it when dragging backward
        offset = chosenFrac >= 0.16 ? chosenIdx + 1 : chosenIdx;
        break;
      case 'focus-backward':
        // Reaching <= 84% from the right into the target character includes it when dragging backward
        offset = chosenFrac <= 0.84 ? chosenIdx : chosenIdx + 1;
        break;
      default:
        offset = chosenFrac < 0.5 ? chosenIdx : chosenIdx + 1;
        break;
    }
  }

  return {
    offset: Math.max(0, Math.min(len, offset)),
    charIndex: chosenIdx,
    fraction: chosenFrac,
    insideGlyph: inside,
  };
}

/**
 * Merges horizontally adjacent or overlapping client rectangles on the same text line
 * so multi-span LaTeX/PDF sentences produce one clean highlight bar per line without
 * dark `mix-blend-mode: multiply` seams between spans.
 */
export function mergeCollinearClientRects(
  rects: readonly ClientBox[],
  rotationDeg = 0
): ClientBox[] {
  const valid = rects.filter((r) => r.width > 1 && r.height > 1);
  if (valid.length <= 1) return valid.map((r) => ({ ...r }));

  const verticalLines = ((rotationDeg % 360) + 360) % 360 % 180 !== 0;
  const sorted = valid
    .map((r) => ({ ...r }))
    .sort((a, b) =>
      verticalLines
        ? Math.abs(a.left - b.left) > 4
          ? a.left - b.left
          : a.top - b.top
        : Math.abs(a.top - b.top) > 4
          ? a.top - b.top
          : a.left - b.left
    );

  const merged: ClientBox[] = [];
  for (const r of sorted) {
    let absorbed = false;
    for (let i = merged.length - 1; i >= 0; i--) {
      const m = merged[i];
      if (!verticalLines) {
        const minH = Math.min(m.height, r.height);
        if (m.bottom < r.top - minH) break;
        const overlapY = Math.min(m.bottom, r.bottom) - Math.max(m.top, r.top);
        const sameLine = overlapY >= minH * 0.52 && Math.max(m.height, r.height) <= minH * 2.1;
        const gapX = Math.max(r.left - m.right, m.left - r.right);
        if (sameLine && gapX <= Math.max(4, minH * 0.35)) {
          m.left = Math.min(m.left, r.left);
          m.top = Math.min(m.top, r.top);
          m.right = Math.max(m.right, r.right);
          m.bottom = Math.max(m.bottom, r.bottom);
          m.width = m.right - m.left;
          m.height = m.bottom - m.top;
          absorbed = true;
          break;
        }
      } else {
        const minW = Math.min(m.width, r.width);
        if (m.right < r.left - minW) break;
        const overlapX = Math.min(m.right, r.right) - Math.max(m.left, r.left);
        const sameCol = overlapX >= minW * 0.52 && Math.max(m.width, r.width) <= minW * 2.1;
        const gapY = Math.max(r.top - m.bottom, m.top - r.bottom);
        if (sameCol && gapY <= Math.max(4, minW * 0.35)) {
          m.left = Math.min(m.left, r.left);
          m.top = Math.min(m.top, r.top);
          m.right = Math.max(m.right, r.right);
          m.bottom = Math.max(m.bottom, r.bottom);
          m.width = m.right - m.left;
          m.height = m.bottom - m.top;
          absorbed = true;
          break;
        }
      }
    }
    if (!absorbed) {
      merged.push(r);
    }
  }
  return merged;
}

// --- Live DOM Selection Controller ---

interface IndexedSpan {
  textNode: Text;
  box: SpanBox; // Stored in scroll-invariant page coordinates (client + scroll)
  charRects: CharRect[] | null; // Lazily populated once per drag in scroll-invariant coords
}

interface IndexedLayer {
  layerEl: HTMLElement;
  rotationDeg: number;
  spans: IndexedSpan[];
  boxes: SpanBox[];
}

interface LayerRegistration {
  layerEl: HTMLElement;
  surfaceEl: HTMLElement;
  endDiv: HTMLDivElement;
}

const activeLayers = new Map<HTMLElement, LayerRegistration>();
const dragEndListeners = new Set<() => void>();
let scratchMeasureCanvas: HTMLCanvasElement | null = null;
let lastDragEndTimestamp = 0;

/** Returns true immediately after a custom text-selection drag finished so duplicate bubble mouseups are skipped. */
export function wasTextSelectionDragJustEnded(): boolean {
  return typeof performance !== 'undefined' && performance.now() - lastDragEndTimestamp < 45;
}

/**
 * Aligns DjVu & scanned-PDF OCR invisible text-layer spans horizontally to their exact bounding
 * box widths via `transform: scaleX(...)` without double-scaling CSS `width` or causing DOM reflow.
 */
export function fitDjvuTextLayerSpans(layerEl: HTMLElement): void {
  const layerWidth = layerEl.clientWidth;
  if (layerWidth <= 0) return;
  if (!scratchMeasureCanvas && typeof document !== 'undefined') {
    scratchMeasureCanvas = document.createElement('canvas');
  }
  const ctx = scratchMeasureCanvas?.getContext('2d');
  if (!ctx) return;

  const fontFamily =
    typeof window !== 'undefined'
      ? window.getComputedStyle(layerEl).fontFamily || 'sans-serif'
      : 'sans-serif';

  const spans = layerEl.querySelectorAll<HTMLSpanElement>('.djvu-text-span');
  for (const sp of spans) {
    const txt = sp.textContent ?? '';
    if (!txt) continue;
    const pctWidth = parseFloat(sp.dataset.wPct || sp.style.width || '0');
    const fontPx = parseFloat(sp.style.fontSize || '12');
    if (!(pctWidth > 0) || !(fontPx > 0)) continue;
    const targetW = (pctWidth / 100) * layerWidth;
    ctx.font = `${fontPx}px ${fontFamily}`;
    const naturalW = ctx.measureText(txt).width;
    if (naturalW > 1 && targetW > 1) {
      const sx = Math.max(0.25, Math.min(4.0, targetW / naturalW));
      sp.style.transform = `scaleX(${sx.toFixed(4)})`;
    }
  }
}

export function onTextSelectionDragEnd(listener: () => void): () => void {
  dragEndListeners.add(listener);
  return () => {
    dragEndListeners.delete(listener);
  };
}

function getScrollOffsets(scrollEl: HTMLElement | null): { sx: number; sy: number } {
  return scrollEl ? { sx: scrollEl.scrollLeft, sy: scrollEl.scrollTop } : { sx: 0, sy: 0 };
}

function detectLayerRotation(layerEl: HTMLElement): number {
  const attr = layerEl.getAttribute('data-main-rotation');
  if (attr) {
    const parsed = Number(attr);
    if (Number.isFinite(parsed)) return ((parsed % 360) + 360) % 360;
  }
  const rotWrap = layerEl.closest<HTMLElement>('.djvu-rot-wrap');
  const tf = rotWrap?.style.transform ?? '';
  const m = tf.match(/rotate\((-?\d+(?:\.\d+)?)deg\)/);
  if (m) {
    const deg = Number(m[1]);
    if (Number.isFinite(deg)) return ((Math.round(deg) % 360) + 360) % 360;
  }
  return 0;
}

function buildIndexedLayer(
  layerEl: HTMLElement,
  scrollEl: HTMLElement | null
): IndexedLayer {
  const { sx, sy } = getScrollOffsets(scrollEl);
  const rotationDeg = detectLayerRotation(layerEl);
  const spans: IndexedSpan[] = [];

  const walker = document.createTreeWalker(layerEl, NodeFilter.SHOW_TEXT);
  let cur = walker.nextNode();
  while (cur) {
    const textNode = cur as Text;
    const data = textNode.data;
    const parent = textNode.parentElement;
    if (
      data.length > 0 &&
      parent &&
      !parent.classList.contains('endOfContent') &&
      parent.getAttribute('role') !== 'img'
    ) {
      const r = parent.getBoundingClientRect();
      if (r.width > 0.2 && r.height > 0.2) {
        spans.push({
          textNode,
          box: {
            left: r.left + sx,
            top: r.top + sy,
            right: r.right + sx,
            bottom: r.bottom + sy,
            charCount: data.length,
          },
          charRects: null,
        });
      }
    }
    cur = walker.nextNode();
  }

  const boxes = spans.map((s) => s.box);
  return { layerEl, rotationDeg, spans, boxes };
}

function getOrMeasureCharRects(
  indexed: IndexedLayer,
  spanIdx: number,
  scrollEl: HTMLElement | null,
  scratchRange: Range
): CharRect[] {
  const item = indexed.spans[spanIdx];
  if (item.charRects) return item.charRects;

  const { sx, sy } = getScrollOffsets(scrollEl);
  const len = item.textNode.data.length;
  const rects: CharRect[] = new Array(len);
  for (let i = 0; i < len; i++) {
    scratchRange.setStart(item.textNode, i);
    scratchRange.setEnd(item.textNode, i + 1);
    const cr = scratchRange.getBoundingClientRect();
    if (cr.width > 0.05 || cr.height > 0.05) {
      rects[i] = {
        left: cr.left + sx,
        top: cr.top + sy,
        right: cr.right + sx,
        bottom: cr.bottom + sy,
      };
    } else {
      // Zero-width / trailing newline fallback anchored to previous char or span edge
      const prev = i > 0 ? rects[i - 1] : null;
      const edgeX = prev ? prev.right : item.box.left;
      rects[i] = {
        left: edgeX,
        top: item.box.top,
        right: edgeX,
        bottom: item.box.bottom,
      };
    }
  }
  item.charRects = rects;
  return rects;
}

function findTargetLayerForPoint(
  scrollEl: HTMLElement | null,
  originLayer: HTMLElement,
  clientX: number,
  clientY: number
): HTMLElement {
  let bestLayer = originLayer;
  let bestScore = Infinity;

  for (const reg of activeLayers.values()) {
    if (scrollEl && !scrollEl.contains(reg.layerEl)) continue;
    const r = reg.layerEl.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) continue;
    const dy = clientY < r.top ? r.top - clientY : clientY > r.bottom ? clientY - r.bottom : 0;
    const dx = clientX < r.left ? r.left - clientX : clientX > r.right ? clientX - r.right : 0;
    const score = dy * 4 + dx;
    if (score < bestScore) {
      bestScore = score;
      bestLayer = reg.layerEl;
    }
  }
  return bestLayer;
}

function isTargetBeforeAnchorInDom(
  anchorLayer: HTMLElement,
  anchorSpanIdx: number,
  anchorNeutral: CharOffsetHit,
  anchorPageX: number,
  anchorPageY: number,
  focusLayer: HTMLElement,
  focusSpanIdx: number,
  focusNeutral: CharOffsetHit,
  focusPageX: number,
  focusPageY: number,
  rotationDeg: number
): boolean {
  if (anchorLayer !== focusLayer) {
    const pos = anchorLayer.compareDocumentPosition(focusLayer);
    return (pos & Node.DOCUMENT_POSITION_PRECEDING) !== 0;
  }
  if (focusSpanIdx !== anchorSpanIdx) {
    return focusSpanIdx < anchorSpanIdx;
  }
  if (focusNeutral.charIndex !== anchorNeutral.charIndex) {
    return focusNeutral.charIndex < anchorNeutral.charIndex;
  }
  if (Math.abs(focusNeutral.fraction - anchorNeutral.fraction) > 0.02) {
    return focusNeutral.fraction < anchorNeutral.fraction;
  }
  const rot = ((rotationDeg % 360) + 360) % 360;
  if (rot === 90) return focusPageY < anchorPageY;
  if (rot === 180) return focusPageX > anchorPageX;
  if (rot === 270) return focusPageY > anchorPageY;
  return focusPageX < anchorPageX;
}

function applySelectionEndpoints(
  sel: Selection,
  anchorNode: Node,
  anchorOffset: number,
  focusNode: Node,
  focusOffset: number
): void {
  if (typeof sel.setBaseAndExtent === 'function') {
    sel.setBaseAndExtent(anchorNode, anchorOffset, focusNode, focusOffset);
    return;
  }
  const range = document.createRange();
  const pos =
    anchorNode === focusNode
      ? focusOffset < anchorOffset
        ? Node.DOCUMENT_POSITION_PRECEDING
        : 0
      : anchorNode.compareDocumentPosition(focusNode);
  if (pos & Node.DOCUMENT_POSITION_PRECEDING) {
    range.setStart(focusNode, focusOffset);
    range.setEnd(anchorNode, anchorOffset);
  } else {
    range.setStart(anchorNode, anchorOffset);
    range.setEnd(focusNode, focusOffset);
  }
  sel.removeAllRanges();
  sel.addRange(range);
}

/**
 * Enhances a PDF.js `.textLayer` or DjVu `.djvu-text-layer` with deterministic,
 * character-accurate bidirectional (`left-to-right` AND `right-to-left`) mouse drag selection,
 * while preserving native double/triple-click word/line selection, `Shift+Click` extension,
 * clean plain-text `Copy`, and internal PDF link clicks.
 */
export function attachSelectableTextLayer(layerEl: HTMLElement): () => void {
  let endDiv = Array.from(layerEl.children).find((c) =>
    c.classList.contains('endOfContent')
  ) as HTMLDivElement | undefined;
  if (!endDiv) {
    endDiv = document.createElement('div');
    endDiv.className = 'endOfContent';
    layerEl.append(endDiv);
  }

  if (layerEl.classList.contains('djvu-text-layer')) {
    fitDjvuTextLayerSpans(layerEl);
  }

  const surfaceEl = layerEl.parentElement ?? layerEl;
  let cancelActiveDrag: (() => void) | null = null;

  const onCopy = (event: ClipboardEvent) => {
    const sel = document.getSelection()?.toString();
    if (sel && event.clipboardData) {
      event.clipboardData.setData('text/plain', sel.replace(/\0/g, ''));
      event.preventDefault();
    }
  };

  const onMouseDown = (event: MouseEvent) => {
    // Only handle primary left-button drags; preserve right-click context menu & native double/triple-click
    if (event.button !== 0 || event.detail >= 2) {
      if (event.button === 0) {
        layerEl.classList.add('selecting');
        window.addEventListener(
          'mouseup',
          () => {
            layerEl.classList.remove('selecting');
          },
          { capture: true, once: true }
        );
      }
      return;
    }

    const target = event.target as HTMLElement | null;
    if (!target) return;
    if (target.closest('.visual-text-box, .ink-capture-overlay, .snip-capture-overlay')) {
      return;
    }
    const pageSlot = layerEl.closest('.page-slot');
    if (pageSlot?.querySelector('.ink-capture-overlay, .snip-capture-overlay')) {
      return;
    }

    const startedOnLink = Boolean(target.closest('.pdf-link-hotspot'));
    const scrollEl = layerEl.closest<HTMLElement>('.scroll-viewport');
    const scratchRange = document.createRange();
    const layerCache = new Map<HTMLElement, IndexedLayer>();

    const getIndexed = (el: HTMLElement): IndexedLayer => {
      let cached = layerCache.get(el);
      if (!cached) {
        cached = buildIndexedLayer(el, scrollEl);
        layerCache.set(el, cached);
      }
      return cached;
    };

    const originIndexed = getIndexed(layerEl);
    if (originIndexed.spans.length === 0) return;

    const { sx: downSx, sy: downSy } = getScrollOffsets(scrollEl);
    const downClientX = event.clientX;
    const downClientY = event.clientY;
    const anchorPageX = downClientX + downSx;
    const anchorPageY = downClientY + downSy;

    const anchorSpanIdx = findClosestSpanIndex(
      originIndexed.boxes,
      anchorPageX,
      anchorPageY,
      originIndexed.rotationDeg
    );
    if (anchorSpanIdx < 0) return;

    const anchorCharRects = getOrMeasureCharRects(
      originIndexed,
      anchorSpanIdx,
      scrollEl,
      scratchRange
    );
    const anchorNeutral = resolveCharOffsetFromRects(
      anchorCharRects,
      anchorPageX,
      anchorPageY,
      'neutral',
      originIndexed.rotationDeg
    );

    // Shift+Click extends an existing viewer selection immediately in either direction
    if (event.shiftKey && !startedOnLink) {
      const sel = document.getSelection();
      if (sel && sel.anchorNode && !sel.isCollapsed) {
        const anchorEl =
          sel.anchorNode instanceof HTMLElement ? sel.anchorNode : sel.anchorNode.parentElement;
        if (anchorEl?.closest('.textLayer, .djvu-text-layer')) {
          event.preventDefault();
          const targetNode = originIndexed.spans[anchorSpanIdx].textNode;
          applySelectionEndpoints(
            sel,
            sel.anchorNode,
            sel.anchorOffset,
            targetNode,
            anchorNeutral.offset
          );
          return;
        }
      }
    }

    // Prevent erratic native browser selection jump across positioned spans; if started on a link,
    // wait until 4px drag threshold so simple link clicks still fire natively!
    if (!startedOnLink) {
      event.preventDefault();
    }

    let isDragging = false;
    let lastClientX = downClientX;
    let lastClientY = downClientY;
    let moveRafId: number | null = null;
    let autoScrollRafId: number | null = null;

    const updateDragSelection = (curClientX: number, curClientY: number) => {
      const sel = document.getSelection();
      if (!sel) return;

      const focusLayerEl = findTargetLayerForPoint(scrollEl, layerEl, curClientX, curClientY);
      const focusIndexed = getIndexed(focusLayerEl);
      if (focusIndexed.spans.length === 0) return;

      const { sx, sy } = getScrollOffsets(scrollEl);
      const focusPageX = curClientX + sx;
      const focusPageY = curClientY + sy;

      const focusSpanIdx = findClosestSpanIndex(
        focusIndexed.boxes,
        focusPageX,
        focusPageY,
        focusIndexed.rotationDeg
      );
      if (focusSpanIdx < 0) return;

      const focusCharRects = getOrMeasureCharRects(
        focusIndexed,
        focusSpanIdx,
        scrollEl,
        scratchRange
      );
      const focusNeutral = resolveCharOffsetFromRects(
        focusCharRects,
        focusPageX,
        focusPageY,
        'neutral',
        focusIndexed.rotationDeg
      );

      const backward = isTargetBeforeAnchorInDom(
        layerEl,
        anchorSpanIdx,
        anchorNeutral,
        anchorPageX,
        anchorPageY,
        focusLayerEl,
        focusSpanIdx,
        focusNeutral,
        focusPageX,
        focusPageY,
        originIndexed.rotationDeg
      );

      const anchorResolved = resolveCharOffsetFromRects(
        anchorCharRects,
        anchorPageX,
        anchorPageY,
        backward ? 'anchor-backward' : 'anchor-forward',
        originIndexed.rotationDeg
      );
      const focusResolved = resolveCharOffsetFromRects(
        focusCharRects,
        focusPageX,
        focusPageY,
        backward ? 'focus-backward' : 'focus-forward',
        focusIndexed.rotationDeg
      );

      const anchorTextNode = originIndexed.spans[anchorSpanIdx].textNode;
      const focusTextNode = focusIndexed.spans[focusSpanIdx].textNode;
      if (!anchorTextNode.isConnected || !focusTextNode.isConnected) return;

      applySelectionEndpoints(
        sel,
        anchorTextNode,
        anchorResolved.offset,
        focusTextNode,
        focusResolved.offset
      );
    };

    const runAutoScrollLoop = () => {
      autoScrollRafId = null;
      if (!isDragging || !scrollEl) return;
      const rect = scrollEl.getBoundingClientRect();
      const EDGE_ZONE = 36;
      let deltaY = 0;
      if (lastClientY < rect.top + EDGE_ZONE) {
        deltaY = -Math.ceil(((rect.top + EDGE_ZONE - lastClientY) / EDGE_ZONE) * 14);
      } else if (lastClientY > rect.bottom - EDGE_ZONE) {
        deltaY = Math.ceil(((lastClientY - (rect.bottom - EDGE_ZONE)) / EDGE_ZONE) * 14);
      }
      if (deltaY !== 0) {
        const prevTop = scrollEl.scrollTop;
        scrollEl.scrollTop += deltaY;
        if (scrollEl.scrollTop !== prevTop) {
          updateDragSelection(lastClientX, lastClientY);
          autoScrollRafId = requestAnimationFrame(runAutoScrollLoop);
        }
      }
    };

    const onWindowMouseMove = (moveEv: MouseEvent) => {
      if ((moveEv.buttons & 1) === 0) {
        finishDrag(moveEv);
        return;
      }
      lastClientX = moveEv.clientX;
      lastClientY = moveEv.clientY;

      if (!isDragging) {
        const dist = Math.hypot(lastClientX - downClientX, lastClientY - downClientY);
        const threshold = startedOnLink ? 4 : 2.5;
        if (dist < threshold) return;
        isDragging = true;
        layerEl.classList.add('selecting');
        scrollEl?.classList.add('selecting-text');
      }

      moveEv.preventDefault();
      if (moveRafId === null) {
        moveRafId = requestAnimationFrame(() => {
          moveRafId = null;
          if (isDragging) {
            updateDragSelection(lastClientX, lastClientY);
          }
        });
      }
      if (scrollEl && autoScrollRafId === null) {
        const rect = scrollEl.getBoundingClientRect();
        if (lastClientY < rect.top + 36 || lastClientY > rect.bottom - 36) {
          autoScrollRafId = requestAnimationFrame(runAutoScrollLoop);
        }
      }
    };

    const cleanupDragListeners = () => {
      window.removeEventListener('mousemove', onWindowMouseMove, true);
      window.removeEventListener('mouseup', finishDrag, true);
      window.removeEventListener('blur', onWindowBlur);
      if (moveRafId !== null) {
        cancelAnimationFrame(moveRafId);
        moveRafId = null;
      }
      if (autoScrollRafId !== null) {
        cancelAnimationFrame(autoScrollRafId);
        autoScrollRafId = null;
      }
      layerEl.classList.remove('selecting');
      scrollEl?.classList.remove('selecting-text');
      if (cancelActiveDrag === abortDrag) {
        cancelActiveDrag = null;
      }
    };

    const abortDrag = () => {
      const wasDragging = isDragging;
      isDragging = false;
      cleanupDragListeners();
      if (wasDragging) {
        lastDragEndTimestamp = typeof performance !== 'undefined' ? performance.now() : 0;
        for (const cb of dragEndListeners) {
          cb();
        }
      }
    };

    const onWindowBlur = () => {
      abortDrag();
    };

    const finishDrag = (upEv: MouseEvent) => {
      cleanupDragListeners();

      if (isDragging) {
        isDragging = false;
        updateDragSelection(upEv.clientX, upEv.clientY);
        if (startedOnLink) {
          const suppressLinkClick = (clickEv: MouseEvent) => {
            clickEv.preventDefault();
            clickEv.stopImmediatePropagation();
          };
          window.addEventListener('click', suppressLinkClick, { capture: true, once: true });
          setTimeout(() => {
            window.removeEventListener('click', suppressLinkClick, true);
          }, 80);
        }
        lastDragEndTimestamp = typeof performance !== 'undefined' ? performance.now() : 0;
        for (const cb of dragEndListeners) {
          cb();
        }
      } else if (!startedOnLink) {
        // Simple click without dragging clears any previous text selection
        document.getSelection()?.removeAllRanges();
      }
    };

    cancelActiveDrag?.();
    cancelActiveDrag = abortDrag;
    window.addEventListener('mousemove', onWindowMouseMove, true);
    window.addEventListener('mouseup', finishDrag, true);
    window.addEventListener('blur', onWindowBlur);
  };

  surfaceEl.addEventListener('mousedown', onMouseDown);
  layerEl.addEventListener('copy', onCopy);
  activeLayers.set(layerEl, { layerEl, surfaceEl, endDiv });

  return () => {
    cancelActiveDrag?.();
    cancelActiveDrag = null;
    surfaceEl.removeEventListener('mousedown', onMouseDown);
    layerEl.removeEventListener('copy', onCopy);
    activeLayers.delete(layerEl);
    endDiv?.remove();
  };
}
