import type { NormalizedRect } from '../../types';

export type PdfPageLink =
  | {
      kind: 'internal';
      rect: NormalizedRect;
      dest: unknown;
    }
  | {
      kind: 'external';
      rect: NormalizedRect;
      url: string;
    };

export interface PdfAnnotationLike {
  subtype?: string;
  dest?: unknown;
  url?: unknown;
  unsafeUrl?: unknown;
  rect?: unknown;
}

export interface ViewportRectConverter {
  width: number;
  height: number;
  convertToViewportRectangle(rect: number[]): number[];
}

/**
 * Validates and normalizes a PDF external link annotation URL, allowing ONLY `http:` and `https:`
 * web URLs and rejecting `javascript:`, `file:`, `data:`, control characters, or malformed URIs.
 */
export function parseSafeExternalHttpUrl(raw: unknown): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 2048) return null;
  if (/[\x00-\x1f\x7f\s]/.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

/**
 * Extracts both internal PDF links (`\ref`, `\cite`, TOC jumps) and safe external web links
 * (`http://` / `https://`) from PDF.js display annotations into normalized page rectangles.
 */
export function extractPdfPageLinks(
  anns: PdfAnnotationLike[],
  viewport: ViewportRectConverter
): PdfPageLink[] {
  const vpW = Math.max(1, viewport.width);
  const vpH = Math.max(1, viewport.height);
  const links: PdfPageLink[] = [];

  for (const a of anns) {
    if (a?.subtype !== 'Link') continue;
    if (!Array.isArray(a.rect) || a.rect.length < 4) continue;

    const externalUrl = parseSafeExternalHttpUrl(a.url) ?? parseSafeExternalHttpUrl(a.unsafeUrl);
    const hasInternalDest = !externalUrl && Boolean(a.dest) && !a.url && !a.unsafeUrl;
    if (!externalUrl && !hasInternalDest) continue;

    const vr = viewport.convertToViewportRectangle(a.rect as number[]);
    const x1 = Math.min(vr[0], vr[2]);
    const x2 = Math.max(vr[0], vr[2]);
    const y1 = Math.min(vr[1], vr[3]);
    const y2 = Math.max(vr[1], vr[3]);
    if (x2 <= x1 || y2 <= y1) continue;

    const rect: NormalizedRect = {
      x: Math.max(0, Math.min(1, x1 / vpW)),
      y: Math.max(0, Math.min(1, y1 / vpH)),
      w: Math.max(0.004, Math.min(1, (x2 - x1) / vpW)),
      h: Math.max(0.004, Math.min(1, (y2 - y1) / vpH)),
    };

    if (externalUrl) {
      links.push({ kind: 'external', url: externalUrl, rect });
    } else {
      links.push({ kind: 'internal', dest: a.dest, rect });
    }
  }

  return links;
}
