import type { CitationGraphEdge, CitationGraphNode, GraphLayoutYearTick } from './types';

export interface ExportGraphNode extends CitationGraphNode {
  x: number;
  y: number;
  r: number;
  shortLabel: string;
}

export interface CitationGraphPalette {
  bg: string;
  bgPanel: string;
  border: string;
  text: string;
  textMuted: string;
  accent: string;
  accentSolid: string;
  book: string;
  success: string;
}

export function resolveGraphPalette(): CitationGraphPalette {
  const cs = typeof document !== 'undefined' ? getComputedStyle(document.documentElement) : null;
  const pick = (varName: string, fallback: string) =>
    cs?.getPropertyValue(varName).trim() || fallback;
  return {
    bg: pick('--bg', '#f8fafc'),
    bgPanel: pick('--bg-panel', '#ffffff'),
    border: pick('--border', '#cbd5e1'),
    text: pick('--text', '#0f172a'),
    textMuted: pick('--text-muted', '#64748b'),
    accent: pick('--accent', '#2563eb'),
    accentSolid: pick('--accent-solid', '#2563eb'),
    book: pick('--book', '#7c3aed'),
    success: pick('--success', '#16a34a'),
  };
}

function escapeXml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&apos;');
}

export function computeCurvedEdgePath(
  source: { x: number; y: number; r: number },
  target: { x: number; y: number; r: number }
): string | null {
  const dx = target.x - source.x;
  const dy = target.y - source.y;
  const dist = Math.hypot(dx, dy);
  if (dist < 1) return null;
  const ux = dx / dist;
  const uy = dy / dist;
  const sx = source.x + ux * (source.r + 2);
  const sy = source.y + uy * (source.r + 2);
  const tx = target.x - ux * (target.r + 7);
  const ty = target.y - uy * (target.r + 7);
  const curve = Math.min(28, dist * 0.14);
  const mx = (sx + tx) / 2 - uy * curve;
  const my = (sy + ty) / 2 + ux * curve;
  return `M ${sx.toFixed(1)} ${sy.toFixed(1)} Q ${mx.toFixed(1)} ${my.toFixed(1)} ${tx.toFixed(1)} ${ty.toFixed(1)}`;
}

export interface BuildStandaloneSvgParams {
  title: string;
  width: number;
  height: number;
  nodes: ExportGraphNode[];
  edges: CitationGraphEdge[];
  yearTicks: GraphLayoutYearTick[];
  palette?: CitationGraphPalette;
}

/**
 * Generates a fully self-contained, theme-accurate SVG document suitable for slides,
 * vector editors (Illustrator/Inkscape), LaTeX inclusion, or rasterization to PNG.
 */
export function buildStandaloneGraphSvg(params: BuildStandaloneSvgParams): string {
  const { title, width, height, nodes, edges, yearTicks } = params;
  const pal = params.palette ?? resolveGraphPalette();
  const w = Math.max(400, Math.round(width));
  const h = Math.max(300, Math.round(height));
  const nodeMap = new Map<number, ExportGraphNode>();
  for (const n of nodes) nodeMap.set(n.document_id, n);

  const parts: string[] = [];
  parts.push(
    `<?xml version="1.0" encoding="UTF-8"?>`,
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, sans-serif">`,
    `<defs>`,
    `<marker id="arrow-muted" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">`,
    `<path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="${escapeXml(pal.textMuted)}" opacity="0.6"/>`,
    `</marker>`,
    `</defs>`,
    `<rect x="0" y="0" width="${w}" height="${h}" fill="${escapeXml(pal.bg)}"/>`,
    `<text x="20" y="28" fill="${escapeXml(pal.text)}" font-size="14" font-weight="700">${escapeXml(title)}</text>`,
    `<text x="${w - 20}" y="28" fill="${escapeXml(pal.textMuted)}" font-size="11" text-anchor="end">${nodes.length} docs · ${edges.length} links · Papero</text>`
  );

  // Chronological year guide lines
  for (const tick of yearTicks) {
    parts.push(
      `<line x1="${tick.x.toFixed(1)}" y1="48" x2="${tick.x.toFixed(1)}" y2="${(h - 52).toFixed(1)}" stroke="${escapeXml(pal.border)}" stroke-width="1" stroke-dasharray="4 4" opacity="0.65"/>`,
      `<text x="${tick.x.toFixed(1)}" y="${(h - 32).toFixed(1)}" fill="${escapeXml(pal.textMuted)}" font-size="11" font-weight="600" text-anchor="middle">${tick.year}</text>`
    );
  }

  // Edges
  for (const e of edges) {
    const s = nodeMap.get(e.source_doc_id);
    const t = nodeMap.get(e.target_doc_id);
    if (!s || !t) continue;
    const d = computeCurvedEdgePath(s, t);
    if (!d) continue;
    parts.push(
      `<path d="${d}" fill="none" stroke="${escapeXml(pal.textMuted)}" stroke-width="1.35" opacity="0.4" marker-end="url(#arrow-muted)"/>`
    );
  }

  // Nodes
  for (const n of nodes) {
    const isBook = n.work_type === 'book';
    const isExt = !n.in_collection;
    const fill = isExt ? pal.bgPanel : isBook ? pal.book : pal.accentSolid;
    const stroke = isExt ? pal.textMuted : pal.bg;
    const strokeDash = isExt ? ` stroke-dasharray="3 2"` : '';
    const degFill = isExt ? pal.text : '#ffffff';

    parts.push(`<g transform="translate(${n.x.toFixed(1)}, ${n.y.toFixed(1)})">`);
    if (isBook) {
      const half = (n.r * 0.92).toFixed(1);
      const side = (n.r * 1.84).toFixed(1);
      parts.push(
        `<rect x="-${half}" y="-${half}" width="${side}" height="${side}" rx="4" fill="${escapeXml(fill)}" stroke="${escapeXml(stroke)}" stroke-width="2"${strokeDash}/>`
      );
    } else {
      parts.push(
        `<circle r="${n.r.toFixed(1)}" fill="${escapeXml(fill)}" stroke="${escapeXml(stroke)}" stroke-width="2"${strokeDash}/>`
      );
    }
    if (n.in_degree > 0) {
      parts.push(
        `<text y="3.5" fill="${escapeXml(degFill)}" font-size="9.5" font-weight="700" text-anchor="middle">${n.in_degree}</text>`
      );
    }
    parts.push(
      `<text y="${(n.r + 13).toFixed(1)}" fill="${escapeXml(pal.text)}" font-size="10.5" font-weight="600" text-anchor="middle" paint-order="stroke" stroke="${escapeXml(pal.bg)}" stroke-width="3" stroke-linejoin="round">${escapeXml(n.shortLabel)}</text>`,
      `</g>`
    );
  }

  parts.push(`</svg>`);
  return parts.join('\n');
}

/**
 * Renders a standalone SVG string onto an offscreen HiDPI `<canvas>` and returns PNG bytes.
 */
export async function renderSvgToPngBytes(
  svgString: string,
  width: number,
  height: number
): Promise<Uint8Array> {
  const MAX_CANVAS_DIM = 4096;
  const maxDim = Math.max(width, height, 1);
  const scale = Math.min(2, MAX_CANVAS_DIM / maxDim);
  const outW = Math.max(1, Math.round(width * scale));
  const outH = Math.max(1, Math.round(height * scale));

  const svgBlob = new Blob([svgString], { type: 'image/svg+xml;charset=utf-8' });
  const blobUrl = URL.createObjectURL(svgBlob);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error('Failed to rasterize SVG for PNG export'));
      el.src = blobUrl;
    });

    const canvas = document.createElement('canvas');
    canvas.width = outW;
    canvas.height = outH;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Canvas 2D context unavailable');
    ctx.scale(scale, scale);
    ctx.drawImage(img, 0, 0, width, height);

    const pngBlob = await new Promise<Blob>((resolve, reject) => {
      canvas.toBlob(
        (b) => (b ? resolve(b) : reject(new Error('PNG encoding failed'))),
        'image/png'
      );
    });
    const buf = await pngBlob.arrayBuffer();
    return new Uint8Array(buf);
  } finally {
    URL.revokeObjectURL(blobUrl);
  }
}
