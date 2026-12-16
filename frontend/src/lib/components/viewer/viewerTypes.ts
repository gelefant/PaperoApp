import type {
  CitationLinkItem,
  InkColor,
  NormalizedRect,
  TextNoteFontFamily,
} from '../../types';
import type { TextBoxCorner } from '../../viewerInkUtils';

export type PageColorMode = 'normal' | 'sepia' | 'night';
export type ViewerSidebarMode = 'none' | 'thumbnails' | 'outline' | 'annotations' | 'statements';
export type ViewerZoomMode = 'fit-width' | 'fit-page' | 'custom';
export type InkTool = 'pen' | 'highlighter' | 'text' | 'eraser';
export type InkSize = 'thin' | 'medium' | 'thick';

export const TEXT_BOX_FONT_SIZES = [9, 10, 11, 12, 14, 16, 18, 22, 28, 36] as const;

export interface SavedInkRenderPath {
  id: string;
  d: string;
  color: string;
  widthNorm: number;
  isHighlighter: boolean;
}

export interface ActiveTextBoxState {
  annotationId: number | null;
  pageOrd: number;
  canonicalRect: NormalizedRect;
  draft: string;
  color: InkColor;
  fontFamily: TextNoteFontFamily;
  fontSizePt: number;
  saving?: boolean;
}

export interface TextCreateDragState {
  pageOrd: number;
  pointerId: number;
  startVx: number;
  startVy: number;
  curVx: number;
  curVy: number;
}

export interface TextBoxTransformState {
  mode: 'move' | 'resize';
  fromBody?: boolean;
  corner?: TextBoxCorner;
  annotationId: number | null;
  pageOrd: number;
  pointerId: number;
  startClientX: number;
  startClientY: number;
  slotWidth: number;
  slotHeight: number;
  startVpRect: NormalizedRect;
  currentVpRect: NormalizedRect;
  moved: boolean;
}

export interface LinkPreviewState {
  pageOrd: number;
  printedLabel: string | null;
  dest: unknown;
  imageUrl: string | null;
  matchedLibraryDoc: CitationLinkItem | null;
  loading: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SelectionPopoverState {
  pageOrd: number;
  text: string;
  rects: NormalizedRect[];
  x: number;
  y: number;
  addingNote: boolean;
  noteDraft: string;
  noteColor: 'yellow' | 'green' | 'blue' | 'pink';
}
