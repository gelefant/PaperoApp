import { describe, expect, it } from 'vitest';
import {
  type CharRect,
  type ClientBox,
  type SpanBox,
  findClosestSpanIndex,
  mergeCollinearClientRects,
  resolveCharOffsetFromRects,
} from './textLayerSelection';

function makeWordCharRects(text: string, startX: number, top: number, charW = 10, h = 16): CharRect[] {
  return Array.from({ length: text.length }, (_, i) => ({
    left: startX + i * charW,
    top,
    right: startX + (i + 1) * charW,
    bottom: top + h,
  }));
}

describe('textLayerSelection', () => {
  describe('findClosestSpanIndex', () => {
    it('resolves fragmented multi-span LaTeX lines across inter-span gaps', () => {
      const spans: SpanBox[] = [
        { left: 60, top: 100, right: 140, bottom: 116, charCount: 8 }, // "Theorem "
        { left: 144, top: 100, right: 170, bottom: 116, charCount: 3 }, // "2.1"
        { left: 175, top: 96, right: 185, bottom: 108, charCount: 1 }, // superscript "*"
        { left: 190, top: 100, right: 320, bottom: 116, charCount: 14 }, // " Let X be compact"
      ];

      expect(findClosestSpanIndex(spans, 90, 108)).toBe(0);
      // Inside 4px gap between span 0 (right=140) and span 1 (left=144), closer to 144:
      expect(findClosestSpanIndex(spans, 143, 108)).toBe(1);
      // Superscript hit
      expect(findClosestSpanIndex(spans, 180, 101)).toBe(2);
      expect(findClosestSpanIndex(spans, 250, 108)).toBe(3);
    });

    it('keeps short paragraph-ending lines stable when dragging into right whitespace', () => {
      const spans: SpanBox[] = [
        // Short line ending at x=210 on y=[100..116]
        { left: 60, top: 100, right: 210, bottom: 116, charCount: 18 },
        // Next paragraph full-width line on y=[126..142] extending out to x=520
        { left: 60, top: 126, right: 520, bottom: 142, charCount: 64 },
      ];

      // Pointer at x=380, y=108 is directly to the right of the short line: must stay on span 0!
      expect(findClosestSpanIndex(spans, 380, 108)).toBe(0);
    });

    it('isolates two-column layouts when pointer enters the central gutter', () => {
      const spans: SpanBox[] = [
        { left: 50, top: 200, right: 280, bottom: 215, charCount: 35 }, // Left column
        { left: 320, top: 200, right: 550, bottom: 215, charCount: 35 }, // Right column
      ];

      expect(findClosestSpanIndex(spans, 292, 207)).toBe(0);
      expect(findClosestSpanIndex(spans, 309, 207)).toBe(1);
    });

    it('snaps inter-line vertical gaps to the nearest line band', () => {
      const spans: SpanBox[] = [
        { left: 60, top: 100, right: 450, bottom: 114, charCount: 50 },
        { left: 60, top: 126, right: 450, bottom: 140, charCount: 50 },
      ];

      expect(findClosestSpanIndex(spans, 200, 117)).toBe(0);
      expect(findClosestSpanIndex(spans, 200, 123)).toBe(1);
    });

    it('supports 90-degree rotated vertical text lines', () => {
      const spans: SpanBox[] = [
        // Line 1 runs vertically at x=[400..416], y=[60..240]
        { left: 400, top: 60, right: 416, bottom: 240, charCount: 22 },
        // Line 2 runs vertically at x=[370..386], y=[60..480]
        { left: 370, top: 60, right: 386, bottom: 480, charCount: 52 },
      ];

      // Below short vertical line 1 at x=408, y=310: must stay in vertical line band 0
      expect(findClosestSpanIndex(spans, 408, 310, 90)).toBe(0);
      expect(findClosestSpanIndex(spans, 378, 310, 90)).toBe(1);
    });
  });

  describe('resolveCharOffsetFromRects', () => {
    const phrase = 'Every compact.';
    const rects = makeWordCharRects(phrase, 100, 200, 10, 16);

    it('includes start and end characters accurately during forward (left-to-right) drag', () => {
      // Clicking 75% across the first character 'E' (x = 107.5) still includes 'E' (offset 0)
      const startHit = resolveCharOffsetFromRects(rects, 107.5, 208, 'anchor-forward');
      expect(startHit.offset).toBe(0);

      // Arriving 25% into the trailing period '.' (index 13, x in [230..240] -> 232.5) includes '.' (offset 14)
      const endHit = resolveCharOffsetFromRects(rects, 232.5, 208, 'focus-forward');
      expect(endHit.offset).toBe(phrase.length);
      expect(phrase.slice(startHit.offset, endHit.offset)).toBe('Every compact.');
    });

    it('includes start and end characters accurately during backward (right-to-left) drag', () => {
      // Starting right-to-left drag 25% into '.' (x = 232.5) includes '.' at the right anchor (offset 14)
      const anchorBack = resolveCharOffsetFromRects(rects, 232.5, 208, 'anchor-backward');
      expect(anchorBack.offset).toBe(phrase.length);

      // Dragging leftward to 75% inside 'E' (x = 107.5) includes 'E' at the left focus (offset 0)
      const focusBack = resolveCharOffsetFromRects(rects, 107.5, 208, 'focus-backward');
      expect(focusBack.offset).toBe(0);
      expect(phrase.slice(focusBack.offset, anchorBack.offset)).toBe('Every compact.');
    });

    it('selects exact mid-word substrings in both forward and backward directions', () => {
      // "compact" starts at index 6 ('c' at [160..170], 'o' [170..180], 'm' [180..190], 'p' [190..200])
      const fwdStart = resolveCharOffsetFromRects(rects, 164, 208, 'anchor-forward');
      const fwdEnd = resolveCharOffsetFromRects(rects, 196, 208, 'focus-forward');
      expect(phrase.slice(fwdStart.offset, fwdEnd.offset)).toBe('comp');

      const bwdStart = resolveCharOffsetFromRects(rects, 196, 208, 'anchor-backward');
      const bwdEnd = resolveCharOffsetFromRects(rects, 164, 208, 'focus-backward');
      expect(phrase.slice(bwdEnd.offset, bwdStart.offset)).toBe('comp');
    });

    it('clamps cleanly before span start and after span end', () => {
      expect(resolveCharOffsetFromRects(rects, 40, 208, 'focus-backward').offset).toBe(0);
      expect(resolveCharOffsetFromRects(rects, 310, 208, 'focus-forward').offset).toBe(
        phrase.length
      );
    });

    it('handles 180-degree and 90-degree rotated character sequences', () => {
      // 180° rotated: characters progress right-to-left (x decreases as index increases)
      const rot180: CharRect[] = [
        { left: 190, top: 50, right: 200, bottom: 66 }, // 'A'
        { left: 180, top: 50, right: 190, bottom: 66 }, // 'B'
        { left: 170, top: 50, right: 180, bottom: 66 }, // 'C'
      ];
      expect(resolveCharOffsetFromRects(rot180, 197, 58, 'anchor-forward', 180).offset).toBe(0);
      expect(resolveCharOffsetFromRects(rot180, 173, 58, 'focus-forward', 180).offset).toBe(3);

      // 90° rotated: characters progress top-to-bottom (y increases as index increases)
      const rot90: CharRect[] = [
        { left: 300, top: 100, right: 316, bottom: 110 }, // 'A'
        { left: 300, top: 110, right: 316, bottom: 120 }, // 'B'
        { left: 300, top: 120, right: 316, bottom: 130 }, // 'C'
      ];
      expect(resolveCharOffsetFromRects(rot90, 308, 103, 'anchor-forward', 90).offset).toBe(0);
      expect(resolveCharOffsetFromRects(rot90, 308, 127, 'focus-forward', 90).offset).toBe(3);
    });
  });

  describe('mergeCollinearClientRects', () => {
    it('merges fragmented collinear LaTeX spans on the same line while separating distinct lines', () => {
      const raw: ClientBox[] = [
        { left: 100, top: 200, right: 160, bottom: 216, width: 60, height: 16 },
        { left: 163, top: 201, right: 210, bottom: 216, width: 47, height: 15 },
        { left: 209, top: 200, right: 290, bottom: 216, width: 81, height: 16 },
        // Second line
        { left: 100, top: 224, right: 240, bottom: 240, width: 140, height: 16 },
      ];

      const merged = mergeCollinearClientRects(raw, 0);
      expect(merged).toHaveLength(2);
      expect(merged[0]).toEqual({
        left: 100,
        top: 200,
        right: 290,
        bottom: 216,
        width: 190,
        height: 16,
      });
      expect(merged[1]).toEqual({
        left: 100,
        top: 224,
        right: 240,
        bottom: 240,
        width: 140,
        height: 16,
      });
    });

    it('merges collinear vertical spans when rotated 90 degrees', () => {
      const raw: ClientBox[] = [
        { left: 400, top: 80, right: 416, bottom: 140, width: 16, height: 60 },
        { left: 400, top: 143, right: 416, bottom: 210, width: 16, height: 67 },
      ];
      const merged = mergeCollinearClientRects(raw, 90);
      expect(merged).toHaveLength(1);
      expect(merged[0]).toEqual({
        left: 400,
        top: 80,
        right: 416,
        bottom: 210,
        width: 16,
        height: 130,
      });
    });
  });
});
