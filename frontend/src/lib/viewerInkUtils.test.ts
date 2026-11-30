import { describe, expect, it } from 'vitest';
import type { FileAnnotation, InkStroke } from './types';
import {
  canonicalRectToViewportRect,
  canonicalToViewportPoint,
  computeStrokesBoundingRect,
  findInkAnnotationsToMerge,
  hitTestStrokesForErase,
  joinOrderedWordBoxes,
  simplifyStrokePoints,
  strokeToViewportSvgPath,
  viewportToCanonicalPoint,
  wordOverlapsAnyBox,
} from './viewerInkUtils';

function makeInkAnnotation(id: number, strokes: InkStroke[]): FileAnnotation {
  const rect = computeStrokesBoundingRect(strokes)!;
  return {
    id,
    blake3_hash: 'h1',
    page_ord: 3,
    kind: 'ink',
    color: 'ink',
    rects: [rect],
    quoted_text: '',
    note_markdown: '',
    strokes,
    ink_transcript: '',
    context_text: '',
    created_at: 100,
    updated_at: 100,
  };
}

describe('viewerInkUtils', () => {
  it('round-trips viewport and canonical coordinates across all 90-degree rotations', () => {
    const samples: [number, number][] = [
      [0.15, 0.25],
      [0.82, 0.12],
      [0.5, 0.9],
      [0.05, 0.77],
    ];
    for (const rot of [0, 90, 180, 270]) {
      for (const [vx, vy] of samples) {
        const [cx, cy] = viewportToCanonicalPoint(vx, vy, rot);
        const [rx, ry] = canonicalToViewportPoint(cx, cy, rot);
        expect(rx).toBeCloseTo(vx, 6);
        expect(ry).toBeCloseTo(vy, 6);
      }
    }

    const r90 = canonicalRectToViewportRect({ x: 0.1, y: 0.2, w: 0.3, h: 0.1 }, 90);
    expect(r90.x).toBeCloseTo(0.7, 5);
    expect(r90.y).toBeCloseTo(0.1, 5);
    expect(r90.w).toBeCloseTo(0.1, 5);
    expect(r90.h).toBeCloseTo(0.3, 5);
  });

  it('simplifies collinear points while keeping sharp corners and pressure', () => {
    const raw: [number, number, number][] = [
      [0.1, 0.1, 0.5],
      [0.15, 0.1, 0.5],
      [0.2, 0.1, 0.5],
      [0.25, 0.1, 0.6],
      [0.25, 0.3, 0.8],
    ];
    const simplified = simplifyStrokePoints(raw, 0.001);
    expect(simplified.length).toBe(3);
    expect(simplified[0]).toEqual([0.1, 0.1, 0.5]);
    expect(simplified[1]).toEqual([0.25, 0.1, 0.6]);
    expect(simplified[2]).toEqual([0.25, 0.3, 0.8]);
  });

  it('auto-groups nearby ink strokes and merges two clusters connected by a bridge stroke', () => {
    const leftAnn = makeInkAnnotation(1, [
      {
        id: 's1',
        tool: 'pen',
        color: 'ink',
        width_norm: 0.003,
        points: [
          [0.1, 0.2, 0.6],
          [0.16, 0.22, 0.6],
        ],
      },
    ]);
    const rightAnn = makeInkAnnotation(2, [
      {
        id: 's2',
        tool: 'pen',
        color: 'ink',
        width_norm: 0.003,
        points: [
          [0.34, 0.2, 0.6],
          [0.4, 0.22, 0.6],
        ],
      },
    ]);
    const farAnn = makeInkAnnotation(3, [
      {
        id: 's3',
        tool: 'pen',
        color: 'red',
        width_norm: 0.003,
        points: [
          [0.7, 0.8, 0.6],
          [0.8, 0.84, 0.6],
        ],
      },
    ]);

    // Nearby stroke merges into leftAnn only
    const nearMatches = findInkAnnotationsToMerge(
      { x: 0.18, y: 0.2, w: 0.04, h: 0.03 },
      [leftAnn, rightAnn, farAnn]
    );
    expect(nearMatches.map((a) => a.id)).toEqual([1]);

    // Bridging stroke connects leftAnn + rightAnn while leaving farAnn independent
    const bridgeMatches = findInkAnnotationsToMerge(
      { x: 0.15, y: 0.21, w: 0.21, h: 0.02 },
      [leftAnn, rightAnn, farAnn]
    );
    expect(bridgeMatches.map((a) => a.id)).toEqual([1, 2]);
  });

  it('erases individual strokes and reports empty remaining array when last stroke is removed', () => {
    const strokes: InkStroke[] = [
      {
        id: 'a',
        tool: 'pen',
        color: 'ink',
        width_norm: 0.003,
        points: [
          [0.1, 0.1, 0.5],
          [0.3, 0.1, 0.5],
        ],
      },
      {
        id: 'b',
        tool: 'pen',
        color: 'red',
        width_norm: 0.003,
        points: [
          [0.5, 0.6, 0.5],
          [0.7, 0.6, 0.5],
        ],
      },
    ];

    const first = hitTestStrokesForErase(strokes, [0.2, 0.08], [0.2, 0.12], 0.015);
    expect(first.removedIds).toEqual(['a']);
    expect(first.kept.map((s) => s.id)).toEqual(['b']);

    const second = hitTestStrokesForErase(first.kept, [0.58, 0.59], [0.62, 0.61], 0.015);
    expect(second.removedIds).toEqual(['b']);
    expect(second.kept).toEqual([]);
  });

  it('builds valid SVG paths for single-point dots and multi-point curves', () => {
    const dotPath = strokeToViewportSvgPath(
      { id: 'd', tool: 'pen', color: 'ink', width_norm: 0.003, points: [[0.5, 0.5, 0.5]] },
      0
    );
    expect(dotPath).toContain('M 500 500 L');

    const curvePath = strokeToViewportSvgPath(
      {
        id: 'c',
        tool: 'pen',
        color: 'blue',
        width_norm: 0.003,
        points: [
          [0.1, 0.1, 0.5],
          [0.2, 0.15, 0.6],
          [0.3, 0.1, 0.5],
        ],
      },
      0
    );
    expect(curvePath).toContain('Q 200 150');
  });

  it('extracts only overlapping words in reading order and rejoins hyphenated breaks', () => {
    const strokeBox = [{ left: 100, top: 100, right: 260, bottom: 118 }];
    // Word inside highlighter band matches
    expect(wordOverlapsAnyBox({ left: 110, top: 102, right: 170, bottom: 116 }, strokeBox)).toBe(true);
    // Word on the line right below (barely touching edge) is excluded
    expect(wordOverlapsAnyBox({ left: 110, top: 117, right: 170, bottom: 132 }, strokeBox)).toBe(false);
    // Word completely to the right of highlighter is excluded
    expect(wordOverlapsAnyBox({ left: 280, top: 102, right: 340, bottom: 116 }, strokeBox)).toBe(false);

    const joined = joinOrderedWordBoxes([
      { text: 'mani-', rect: { left: 200, top: 100, right: 250, bottom: 114 } },
      { text: 'compact', rect: { left: 100, top: 101, right: 160, bottom: 114 } },
      { text: 'fold', rect: { left: 100, top: 120, right: 140, bottom: 134 } },
      { text: 'Kahler', rect: { left: 165, top: 100, right: 196, bottom: 114 } },
    ]);
    expect(joined).toBe('compact Kahler manifold');
  });
});
