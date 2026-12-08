import type {
  FileAnnotation,
  InkColor,
  InkStroke,
  NormalizedRect,
  TextNoteFontFamily,
} from './types';

export type TextBoxCorner = 'nw' | 'ne' | 'sw' | 'se';

export const MIN_TEXT_BOX_W = 0.08;
export const MIN_TEXT_BOX_H = 0.032;
export const DEFAULT_TEXT_BOX_W = 0.28;
export const DEFAULT_TEXT_BOX_H = 0.095;

function clamp01(v: number): number {
  return Math.max(0, Math.min(1, v));
}

function normalizeRotation(deg: number): 0 | 90 | 180 | 270 {
  const rem = ((deg % 360) + 360) % 360;
  const q = Math.round(rem / 90) % 4;
  return (q * 90) as 0 | 90 | 180 | 270;
}

/**
 * Converts a normalized `[0, 1]` point on the currently rotated page slot back into
 * canonical unrotated (`0°`) `[0, 1]` page space so ink stays pinned across `±90°` rotations.
 */
export function viewportToCanonicalPoint(
  vx: number,
  vy: number,
  rotationDeg: number
): [number, number] {
  const x = clamp01(vx);
  const y = clamp01(vy);
  switch (normalizeRotation(rotationDeg)) {
    case 90:
      return [y, 1 - x];
    case 180:
      return [1 - x, 1 - y];
    case 270:
      return [1 - y, x];
    default:
      return [x, y];
  }
}

/**
 * Converts a canonical unrotated (`0°`) `[0, 1]` point into the rotated page viewport `[0, 1]`.
 */
export function canonicalToViewportPoint(
  cx: number,
  cy: number,
  rotationDeg: number
): [number, number] {
  const x = clamp01(cx);
  const y = clamp01(cy);
  switch (normalizeRotation(rotationDeg)) {
    case 90:
      return [1 - y, x];
    case 180:
      return [1 - x, 1 - y];
    case 270:
      return [y, 1 - x];
    default:
      return [x, y];
  }
}

/**
 * Transforms a canonical unrotated `NormalizedRect` into viewport coordinates under `rotationDeg`.
 */
export function canonicalRectToViewportRect(
  rect: NormalizedRect,
  rotationDeg: number
): NormalizedRect {
  const corners: [number, number][] = [
    canonicalToViewportPoint(rect.x, rect.y, rotationDeg),
    canonicalToViewportPoint(rect.x + rect.w, rect.y, rotationDeg),
    canonicalToViewportPoint(rect.x, rect.y + rect.h, rotationDeg),
    canonicalToViewportPoint(rect.x + rect.w, rect.y + rect.h, rotationDeg),
  ];
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const [px, py] of corners) {
    if (px < minX) minX = px;
    if (py < minY) minY = py;
    if (px > maxX) maxX = px;
    if (py > maxY) maxY = py;
  }
  return {
    x: clamp01(minX),
    y: clamp01(minY),
    w: Math.max(0.004, Math.min(1, maxX - minX)),
    h: Math.max(0.004, Math.min(1, maxY - minY)),
  };
}

/**
 * Converts a viewport-space `NormalizedRect` on a rotated page back into canonical unrotated (`0°`) page space.
 */
export function viewportRectToCanonicalRect(
  rect: NormalizedRect,
  rotationDeg: number
): NormalizedRect {
  const corners: [number, number][] = [
    viewportToCanonicalPoint(rect.x, rect.y, rotationDeg),
    viewportToCanonicalPoint(rect.x + rect.w, rect.y, rotationDeg),
    viewportToCanonicalPoint(rect.x, rect.y + rect.h, rotationDeg),
    viewportToCanonicalPoint(rect.x + rect.w, rect.y + rect.h, rotationDeg),
  ];
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const [px, py] of corners) {
    if (px < minX) minX = px;
    if (py < minY) minY = py;
    if (px > maxX) maxX = px;
    if (py > maxY) maxY = py;
  }
  return {
    x: clamp01(minX),
    y: clamp01(minY),
    w: Math.max(0.004, Math.min(1, maxX - minX)),
    h: Math.max(0.004, Math.min(1, maxY - minY)),
  };
}

/**
 * Normalizes a typed on-page note's bounding rect, smoothly upgrading legacy v0.6.1 `0.028x0.028` pin
 * coordinates into a comfortable readable visual box without clipping off-page.
 */
export function resolveVisualNoteRect(rect?: NormalizedRect | null): NormalizedRect {
  if (!rect) {
    return { x: 0.56, y: 0.12, w: DEFAULT_TEXT_BOX_W, h: DEFAULT_TEXT_BOX_H };
  }
  if (rect.w <= 0.036 && rect.h <= 0.036) {
    const w = DEFAULT_TEXT_BOX_W;
    const h = DEFAULT_TEXT_BOX_H;
    return {
      x: Math.max(0.01, Math.min(0.99 - w, rect.x)),
      y: Math.max(0.01, Math.min(0.99 - h, rect.y)),
      w,
      h,
    };
  }
  const w = Math.max(MIN_TEXT_BOX_W, Math.min(0.98, rect.w));
  const h = Math.max(MIN_TEXT_BOX_H, Math.min(0.98, rect.h));
  return {
    x: Math.max(0.005, Math.min(0.995 - w, rect.x)),
    y: Math.max(0.005, Math.min(0.995 - h, rect.y)),
    w,
    h,
  };
}

/**
 * Resizes a viewport-space `NormalizedRect` by dragging one of its 4 corners (`nw`, `ne`, `sw`, `se`),
 * keeping the opposite corner pinned and enforcing minimum readable dimensions inside `[0.005, 0.995]`.
 */
export function computeCornerResizedRect(
  startRect: NormalizedRect,
  corner: TextBoxCorner,
  dxNorm: number,
  dyNorm: number,
  minW = MIN_TEXT_BOX_W,
  minH = MIN_TEXT_BOX_H
): NormalizedRect {
  let left = startRect.x;
  let top = startRect.y;
  let right = startRect.x + startRect.w;
  let bottom = startRect.y + startRect.h;

  if (corner === 'nw' || corner === 'sw') {
    left = Math.max(0.005, Math.min(right - minW, left + dxNorm));
  } else {
    right = Math.min(0.995, Math.max(left + minW, right + dxNorm));
  }

  if (corner === 'nw' || corner === 'ne') {
    top = Math.max(0.005, Math.min(bottom - minH, top + dyNorm));
  } else {
    bottom = Math.min(0.995, Math.max(top + minH, bottom + dyNorm));
  }

  return {
    x: left,
    y: top,
    w: Math.max(minW, right - left),
    h: Math.max(minH, bottom - top),
  };
}

/**
 * Moves a viewport-space `NormalizedRect` by `(dxNorm, dyNorm)` clamped cleanly within page boundaries.
 */
export function computeMovedRect(
  startRect: NormalizedRect,
  dxNorm: number,
  dyNorm: number
): NormalizedRect {
  const w = Math.min(0.99, startRect.w);
  const h = Math.min(0.99, startRect.h);
  return {
    x: Math.max(0.005, Math.min(0.995 - w, startRect.x + dxNorm)),
    y: Math.max(0.005, Math.min(0.995 - h, startRect.y + dyNorm)),
    w,
    h,
  };
}

export function textNoteFontCssFamily(family?: TextNoteFontFamily | string | null): string {
  switch (family) {
    case 'serif':
      return '"STIX Two Text", "Latin Modern Roman", Cambria, Georgia, "Times New Roman", serif';
    case 'mono':
      return '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';
    case 'hand':
      return '"Bradley Hand", "Segoe Print", "Snell Roundhand", "URW Chancery L", cursive';
    default:
      return 'Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif';
  }
}

export function textNoteCssColor(color: string, isNightMode = false): string {
  if (color === 'yellow') {
    return isNightMode ? '#fde047' : '#92400e';
  }
  return inkStrokeCssColor(color, isNightMode);
}

function pointToSegmentDistSq(
  px: number,
  py: number,
  ax: number,
  ay: number,
  bx: number,
  by: number
): number {
  const dx = bx - ax;
  const dy = by - ay;
  const lenSq = dx * dx + dy * dy;
  if (lenSq <= 1e-12) {
    return (px - ax) * (px - ax) + (py - ay) * (py - ay);
  }
  const t = Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / lenSq));
  const projX = ax + t * dx;
  const projY = ay + t * dy;
  return (px - projX) * (px - projX) + (py - projY) * (py - projY);
}

/**
 * Simplifies raw high-frequency pointer points using Ramer-Douglas-Peucker while preserving
 * pressure values and stroke endpoints. Keeps JSON payloads compact (< a few KB per note).
 */
export function simplifyStrokePoints(
  points: [number, number, number][],
  epsilon = 0.00055
): [number, number, number][] {
  if (points.length <= 2) {
    return points.map(([x, y, p]) => [
      Math.round(clamp01(x) * 10000) / 10000,
      Math.round(clamp01(y) * 10000) / 10000,
      Math.round(Math.max(0.05, Math.min(1, p)) * 100) / 100,
    ]);
  }
  const epsSq = epsilon * epsilon;
  const keep = new Uint8Array(points.length);
  keep[0] = 1;
  keep[points.length - 1] = 1;

  const stack: [number, number][] = [[0, points.length - 1]];
  while (stack.length > 0) {
    const [start, end] = stack.pop()!;
    if (end - start <= 1) continue;
    const [ax, ay] = points[start];
    const [bx, by] = points[end];
    let maxDistSq = -1;
    let maxIdx = -1;
    for (let i = start + 1; i < end; i++) {
      const dSq = pointToSegmentDistSq(points[i][0], points[i][1], ax, ay, bx, by);
      if (dSq > maxDistSq) {
        maxDistSq = dSq;
        maxIdx = i;
      }
    }
    if (maxDistSq > epsSq && maxIdx > start && maxIdx < end) {
      keep[maxIdx] = 1;
      stack.push([start, maxIdx], [maxIdx, end]);
    }
  }

  const out: [number, number, number][] = [];
  for (let i = 0; i < points.length; i++) {
    if (keep[i]) {
      const [x, y, p] = points[i];
      out.push([
        Math.round(clamp01(x) * 10000) / 10000,
        Math.round(clamp01(y) * 10000) / 10000,
        Math.round(Math.max(0.05, Math.min(1, p)) * 100) / 100,
      ]);
    }
  }
  return out;
}

export function computeStrokesBoundingRect(strokes: InkStroke[]): NormalizedRect | null {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const st of strokes) {
    const pad = Math.max(0.002, Math.min(0.02, st.width_norm * 0.5));
    for (const [x, y] of st.points) {
      if (!Number.isFinite(x) || !Number.isFinite(y)) continue;
      minX = Math.min(minX, clamp01(x - pad));
      minY = Math.min(minY, clamp01(y - pad));
      maxX = Math.max(maxX, clamp01(x + pad));
      maxY = Math.max(maxY, clamp01(y + pad));
    }
  }
  if (!Number.isFinite(minX)) return null;
  return {
    x: minX,
    y: minY,
    w: Math.max(0.008, maxX - minX),
    h: Math.max(0.008, maxY - minY),
  };
}

export function unionRects(rects: NormalizedRect[]): NormalizedRect | null {
  if (rects.length === 0) return null;
  let minX = rects[0].x;
  let minY = rects[0].y;
  let maxX = rects[0].x + rects[0].w;
  let maxY = rects[0].y + rects[0].h;
  for (let i = 1; i < rects.length; i++) {
    const r = rects[i];
    minX = Math.min(minX, r.x);
    minY = Math.min(minY, r.y);
    maxX = Math.max(maxX, r.x + r.w);
    maxY = Math.max(maxY, r.y + r.h);
  }
  return {
    x: clamp01(minX),
    y: clamp01(minY),
    w: Math.max(0.008, Math.min(1, maxX - minX)),
    h: Math.max(0.008, Math.min(1, maxY - minY)),
  };
}

function rectsIntersectExpanded(
  a: NormalizedRect,
  b: NormalizedRect,
  padX: number,
  padY: number
): boolean {
  const ax1 = a.x - padX;
  const ay1 = a.y - padY;
  const ax2 = a.x + a.w + padX;
  const ay2 = a.y + a.h + padY;
  const bx1 = b.x;
  const by1 = b.y;
  const bx2 = b.x + b.w;
  const by2 = b.y + b.h;
  return ax1 <= bx2 && ax2 >= bx1 && ay1 <= by2 && ay2 >= by1;
}

/**
 * Finds all existing `kind === 'ink'` annotations on the same page whose bounding box
 * is spatially adjacent to `newRect` (auto-grouping nearby handwriting into a single card,
 * and merging two clusters when a bridging stroke connects them).
 */
export function findInkAnnotationsToMerge(
  newRect: NormalizedRect,
  pageInkAnnotations: FileAnnotation[],
  padX = 0.08,
  padY = 0.045
): FileAnnotation[] {
  const matches: FileAnnotation[] = [];
  for (const ann of pageInkAnnotations) {
    if (ann.kind !== 'ink') continue;
    const annRect =
      unionRects(ann.rects) ??
      (ann.strokes && ann.strokes.length > 0 ? computeStrokesBoundingRect(ann.strokes) : null);
    if (!annRect) continue;
    if (rectsIntersectExpanded(annRect, newRect, padX, padY)) {
      matches.push(ann);
    }
  }
  return matches;
}

/**
 * Generates a smooth quadratic-Bézier SVG path string in `viewBox="0 0 1000 1000"` coordinates.
 */
export function strokeToViewportSvgPath(stroke: InkStroke, rotationDeg: number): string {
  const pts = stroke.points;
  if (pts.length === 0) return '';
  if (pts.length === 1) {
    const [vx, vy] = canonicalToViewportPoint(pts[0][0], pts[0][1], rotationDeg);
    const x = +(vx * 1000).toFixed(2);
    const y = +(vy * 1000).toFixed(2);
    return `M ${x} ${y} L ${(x + 0.1).toFixed(2)} ${y}`;
  }

  const mapped: [number, number][] = pts.map(([cx, cy]) => {
    const [vx, vy] = canonicalToViewportPoint(cx, cy, rotationDeg);
    return [+(vx * 1000).toFixed(2), +(vy * 1000).toFixed(2)];
  });

  if (mapped.length === 2) {
    return `M ${mapped[0][0]} ${mapped[0][1]} L ${mapped[1][0]} ${mapped[1][1]}`;
  }

  let d = `M ${mapped[0][0]} ${mapped[0][1]}`;
  for (let i = 1; i < mapped.length - 1; i++) {
    const [cx, cy] = mapped[i];
    const [nx, ny] = mapped[i + 1];
    const mx = +((cx + nx) * 0.5).toFixed(2);
    const my = +((cy + ny) * 0.5).toFixed(2);
    d += ` Q ${cx} ${cy} ${mx} ${my}`;
  }
  const last = mapped[mapped.length - 1];
  d += ` L ${last[0]} ${last[1]}`;
  return d;
}

function segmentsDistanceSq(
  ax: number,
  ay: number,
  bx: number,
  by: number,
  cx: number,
  cy: number,
  dx: number,
  dy: number
): number {
  // Check proper intersection first
  const orient = (px: number, py: number, qx: number, qy: number, rx: number, ry: number) =>
    (qx - px) * (ry - py) - (qy - py) * (rx - px);
  const o1 = orient(ax, ay, bx, by, cx, cy);
  const o2 = orient(ax, ay, bx, by, dx, dy);
  const o3 = orient(cx, cy, dx, dy, ax, ay);
  const o4 = orient(cx, cy, dx, dy, bx, by);
  if (o1 * o2 < 0 && o3 * o4 < 0) return 0;

  return Math.min(
    pointToSegmentDistSq(ax, ay, cx, cy, dx, dy),
    pointToSegmentDistSq(bx, by, cx, cy, dx, dy),
    pointToSegmentDistSq(cx, cy, ax, ay, bx, by),
    pointToSegmentDistSq(dx, dy, ax, ay, bx, by)
  );
}

/**
 * Tests which strokes intersect an eraser pointer segment `(segStart -> segEnd)` in canonical `[0, 1]` space.
 */
export function hitTestStrokesForErase(
  strokes: InkStroke[],
  segStart: [number, number],
  segEnd: [number, number],
  eraserRadiusNorm = 0.014
): { kept: InkStroke[]; removedIds: string[] } {
  const kept: InkStroke[] = [];
  const removedIds: string[] = [];

  for (const st of strokes) {
    const hitR = eraserRadiusNorm + Math.max(0.002, st.width_norm * 0.5);
    const hitRSq = hitR * hitR;
    let hit = false;

    if (st.points.length === 1) {
      const [px, py] = st.points[0];
      if (pointToSegmentDistSq(px, py, segStart[0], segStart[1], segEnd[0], segEnd[1]) <= hitRSq) {
        hit = true;
      }
    } else {
      for (let i = 0; i < st.points.length - 1; i++) {
        const [x0, y0] = st.points[i];
        const [x1, y1] = st.points[i + 1];
        if (
          segmentsDistanceSq(segStart[0], segStart[1], segEnd[0], segEnd[1], x0, y0, x1, y1) <=
          hitRSq
        ) {
          hit = true;
          break;
        }
      }
    }

    if (hit) removedIds.push(st.id);
    else kept.push(st);
  }

  return { kept, removedIds };
}

export function inkStrokeCssColor(color: string, isNightMode = false): string {
  switch (color) {
    case 'ink':
      return isNightMode ? '#f1f5f9' : '#1e293b';
    case 'red':
      return isNightMode ? '#f87171' : '#dc2626';
    case 'blue':
      return isNightMode ? '#60a5fa' : '#2563eb';
    case 'green':
      return isNightMode ? '#4ade80' : '#16a34a';
    case 'pink':
      return isNightMode ? '#f472b6' : '#db2777';
    case 'yellow':
      return isNightMode ? '#facc15' : '#eab308';
    default:
      return isNightMode ? '#f1f5f9' : '#1e293b';
  }
}

export function nextInkStrokeId(): string {
  return `ink_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

/**
 * Renders a crisp compact PNG preview (`data:image/png;base64,...`) of an ink stroke cluster
 * onto a clean white card canvas for ViewerAnnotationsPane, NotesSearchResults, and Markdown export.
 */
export function renderInkPreviewDataUrl(
  strokes: InkStroke[],
  pageAspect = 0.707
): string | null {
  if (typeof document === 'undefined' || strokes.length === 0) return null;
  const aspect = Number.isFinite(pageAspect) ? Math.max(0.35, Math.min(3.0, pageAspect)) : 0.707;

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const st of strokes) {
    for (const [x, y] of st.points) {
      const ax = clamp01(x) * aspect;
      const ay = clamp01(y);
      if (ax < minX) minX = ax;
      if (ay < minY) minY = ay;
      if (ax > maxX) maxX = ax;
      if (ay > maxY) maxY = ay;
    }
  }
  if (!Number.isFinite(minX)) return null;

  const spanX = Math.max(0.02, maxX - minX);
  const spanY = Math.max(0.02, maxY - minY);
  const pad = 14;
  const maxW = 360;
  const maxH = 160;
  const scale = Math.min((maxW - pad * 2) / spanX, (maxH - pad * 2) / spanY, 900);
  const cw = Math.max(72, Math.min(maxW, Math.ceil(spanX * scale + pad * 2)));
  const ch = Math.max(44, Math.min(maxH, Math.ceil(spanY * scale + pad * 2)));

  const canvas = document.createElement('canvas');
  canvas.width = cw * 2;
  canvas.height = ch * 2;
  const ctx = canvas.getContext('2d');
  if (!ctx) return null;

  ctx.scale(2, 2);
  ctx.fillStyle = '#ffffff';
  ctx.fillRect(0, 0, cw, ch);
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';

  // Draw highlighters beneath pen strokes
  const ordered = [...strokes].sort((a, b) =>
    a.tool === b.tool ? 0 : a.tool === 'highlighter' ? -1 : 1
  );

  for (const st of ordered) {
    if (st.points.length === 0) continue;
    const isHi = st.tool === 'highlighter';
    ctx.strokeStyle = inkStrokeCssColor(st.color, false);
    ctx.globalAlpha = isHi ? 0.36 : 0.96;
    ctx.lineWidth = Math.max(isHi ? 5 : 1.6, Math.min(isHi ? 16 : 5.5, st.width_norm * scale * 1.1));

    ctx.beginPath();
    const mapX = (nx: number) => (clamp01(nx) * aspect - minX) * scale + pad;
    const mapY = (ny: number) => (clamp01(ny) - minY) * scale + pad;

    const firstX = mapX(st.points[0][0]);
    const firstY = mapY(st.points[0][1]);
    ctx.moveTo(firstX, firstY);
    if (st.points.length === 1) {
      ctx.lineTo(firstX + 0.2, firstY);
    } else if (st.points.length === 2) {
      ctx.lineTo(mapX(st.points[1][0]), mapY(st.points[1][1]));
    } else {
      for (let i = 1; i < st.points.length - 1; i++) {
        const cx = mapX(st.points[i][0]);
        const cy = mapY(st.points[i][1]);
        const mx = (cx + mapX(st.points[i + 1][0])) * 0.5;
        const my = (cy + mapY(st.points[i + 1][1])) * 0.5;
        ctx.quadraticCurveTo(cx, cy, mx, my);
      }
      const last = st.points[st.points.length - 1];
      ctx.lineTo(mapX(last[0]), mapY(last[1]));
    }
    ctx.stroke();
  }

  ctx.globalAlpha = 1;
  try {
    return canvas.toDataURL('image/png');
  } catch {
    return null;
  } finally {
    canvas.width = 0;
    canvas.height = 0;
  }
}

export const INK_COLORS: { id: InkColor; hex: string; labelIt: string; labelEn: string }[] = [
  { id: 'ink', hex: '#1e293b', labelIt: 'Inchiostro scuro (adattivo)', labelEn: 'Dark ink (adaptive)' },
  { id: 'red', hex: '#dc2626', labelIt: 'Rosso', labelEn: 'Red' },
  { id: 'blue', hex: '#2563eb', labelIt: 'Blu', labelEn: 'Blue' },
  { id: 'green', hex: '#16a34a', labelIt: 'Verde', labelEn: 'Green' },
  { id: 'pink', hex: '#db2777', labelIt: 'Rosa', labelEn: 'Pink' },
  { id: 'yellow', hex: '#eab308', labelIt: 'Giallo', labelEn: 'Yellow' },
];

export interface BoxRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface PositionedWordBox {
  text: string;
  rect: BoxRect;
}

export function boxIntersectsAnyBox(box: BoxRect, targets: BoxRect[]): boolean {
  if (box.right - box.left <= 0.5 || box.bottom - box.top <= 0.5) return false;
  for (const t of targets) {
    if (box.left < t.right && box.right > t.left && box.top < t.bottom && box.bottom > t.top) {
      return true;
    }
  }
  return false;
}

/**
 * Checks whether a word bounding box meaningfully overlaps at least one stroke bounding box
 * (requiring >= 25% horizontal overlap and >= 20% vertical overlap so adjacent lines are excluded).
 */
export function wordOverlapsAnyBox(wordRect: BoxRect, strokeBoxes: BoxRect[]): boolean {
  const ww = wordRect.right - wordRect.left;
  const wh = wordRect.bottom - wordRect.top;
  if (ww <= 0.5 || wh <= 0.5) return false;
  for (const sb of strokeBoxes) {
    const sh = sb.bottom - sb.top;
    if (sh <= 0.5) continue;
    const hOv = Math.min(wordRect.right, sb.right) - Math.max(wordRect.left, sb.left);
    if (hOv <= 0) continue;
    const vOv = Math.min(wordRect.bottom, sb.bottom) - Math.max(wordRect.top, sb.top);
    if (vOv <= 0) continue;
    const minH = Math.min(wh, sh);
    if (hOv / ww >= 0.25 && vOv / minH >= 0.2) {
      return true;
    }
  }
  return false;
}

/**
 * Sorts extracted overlapping word boxes into natural reading order (top-to-bottom grouped by visual
 * line, left-to-right within each line) and rejoins hyphenated line breaks cleanly.
 */
export function joinOrderedWordBoxes(words: PositionedWordBox[], maxChars = 600): string {
  if (words.length === 0) return '';
  const sorted = [...words].sort((a, b) => {
    const ah = Math.max(4, a.rect.bottom - a.rect.top);
    const bh = Math.max(4, b.rect.bottom - b.rect.top);
    const lineTol = Math.min(ah, bh) * 0.55;
    const aMid = (a.rect.top + a.rect.bottom) * 0.5;
    const bMid = (b.rect.top + b.rect.bottom) * 0.5;
    if (Math.abs(aMid - bMid) <= lineTol) {
      return a.rect.left - b.rect.left;
    }
    return aMid - bMid;
  });

  let out = '';
  let prevBottom = -Infinity;
  let prevTop = -Infinity;
  for (const w of sorted) {
    const token = w.text.trim();
    if (!token) continue;
    const isNewLine = prevBottom > -Infinity && w.rect.top > prevTop + Math.max(4, (prevBottom - prevTop) * 0.65);
    if (out.length === 0) {
      out = token;
    } else if (isNewLine && out.endsWith('-') && /^[a-zà-öø-ÿ]/i.test(token)) {
      out = out.slice(0, -1) + token;
    } else {
      out += ' ' + token;
    }
    prevTop = w.rect.top;
    prevBottom = w.rect.bottom;
    if (out.length >= maxChars) {
      out = out.slice(0, maxChars).trimEnd() + '…';
      break;
    }
  }
  return out.trim();
}

/**
 * Extracts exact printed words underneath freehand highlighter (or direct-overlap pen) strokes
 * directly from the rendered PDF.js `.textLayer` or DjVu `.djvu-text-layer` DOM inside `slotEl`.
 * Returns `''` when strokes sit in a blank margin or on a scanned page with no text layer.
 */
export function extractExactTextUnderStrokes(
  slotEl: HTMLElement | null,
  strokes: InkStroke[],
  rotationDeg: number
): string {
  if (!slotEl || strokes.length === 0 || typeof document === 'undefined') return '';
  const slotBounds = slotEl.getBoundingClientRect();
  if (slotBounds.width <= 1 || slotBounds.height <= 1) return '';

  // Compute tight per-stroke client rects in viewport pixel space so separate highlighted lines
  // never capture unselected lines in between.
  const strokeBoxes: BoxRect[] = [];
  for (const st of strokes) {
    const canonRect = computeStrokesBoundingRect([st]);
    if (!canonRect) continue;
    const vp = canonicalRectToViewportRect(canonRect, rotationDeg);
    strokeBoxes.push({
      left: slotBounds.left + vp.x * slotBounds.width,
      top: slotBounds.top + vp.y * slotBounds.height,
      right: slotBounds.left + (vp.x + vp.w) * slotBounds.width,
      bottom: slotBounds.top + (vp.y + vp.h) * slotBounds.height,
    });
  }
  if (strokeBoxes.length === 0) return '';

  const spans = slotEl.querySelectorAll<HTMLElement>('.textLayer span, .djvu-text-layer .djvu-text-span');
  if (spans.length === 0) return '';

  const matchedWords: PositionedWordBox[] = [];
  const range = document.createRange();

  for (const span of spans) {
    const rawText = span.textContent ?? '';
    if (!rawText.trim()) continue;
    const sr = span.getBoundingClientRect();
    const spanBox: BoxRect = { left: sr.left, top: sr.top, right: sr.right, bottom: sr.bottom };
    if (!boxIntersectsAnyBox(spanBox, strokeBoxes)) continue;

    // Walk individual word offsets inside the span's text nodes for exact word-level extraction
    let foundGranular = false;
    for (const child of Array.from(span.childNodes)) {
      if (child.nodeType !== Node.TEXT_NODE) continue;
      const txt = child.textContent ?? '';
      const wordRe = /\S+/g;
      let m: RegExpExecArray | null;
      while ((m = wordRe.exec(txt)) !== null) {
        try {
          range.setStart(child, m.index);
          range.setEnd(child, m.index + m[0].length);
          const wr = range.getBoundingClientRect();
          if (wr.width > 0.5 && wr.height > 0.5) {
            foundGranular = true;
            const wb: BoxRect = { left: wr.left, top: wr.top, right: wr.right, bottom: wr.bottom };
            if (wordOverlapsAnyBox(wb, strokeBoxes)) {
              matchedWords.push({ text: m[0], rect: wb });
            }
          }
        } catch {
          // Ignore malformed text range offsets
        }
      }
    }

    // Fallback for transformed spans where Range rects are unavailable
    if (!foundGranular) {
      matchedWords.push({ text: rawText.trim(), rect: spanBox });
    }
  }

  return joinOrderedWordBoxes(matchedWords, 600);
}
