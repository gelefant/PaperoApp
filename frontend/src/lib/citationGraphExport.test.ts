import { describe, expect, it } from 'vitest';
import { buildStandaloneGraphSvg, computeCurvedEdgePath } from './citationGraphExport';

describe('citationGraphExport', () => {
  it('generates valid self-contained SVG with XML escaping, books, papers, and year ticks', () => {
    const svg = buildStandaloneGraphSvg({
      title: 'PDE & Spectral <Survey>',
      width: 1200,
      height: 700,
      nodes: [
        {
          document_id: 1,
          file_id: 10,
          title: 'Functional Analysis',
          authors_summary: 'Rudin, Walter',
          year: 1991,
          work_type: 'book',
          msc_primary: '46A03',
          tags: ['banach'],
          in_collection: true,
          in_degree: 3,
          out_degree: 0,
          x: 220,
          y: 310,
          r: 14,
          shortLabel: "Rudin '91",
        },
        {
          document_id: 2,
          file_id: 20,
          title: 'Compact Operators',
          authors_summary: 'Evans, Lawrence',
          year: 2010,
          work_type: 'article',
          msc_primary: '35J05',
          tags: ['pde'],
          in_collection: true,
          in_degree: 0,
          out_degree: 1,
          x: 680,
          y: 340,
          r: 8,
          shortLabel: "Evans '10",
        },
      ],
      edges: [{ source_doc_id: 2, target_doc_id: 1, source: 'doi' }],
      yearTicks: [
        { year: 1991, x: 220 },
        { year: 2010, x: 680 },
      ],
    });

    expect(svg).toContain('<?xml version="1.0" encoding="UTF-8"?>');
    expect(svg).toContain('PDE &amp; Spectral &lt;Survey&gt;');
    expect(svg).toContain('<rect x="-');
    expect(svg).toContain('<circle r="8.0"');
    expect(svg).toContain("Rudin &apos;91");
    expect(svg).toContain('marker-end="url(#arrow-muted)"');
    expect(svg).toContain('>1991</text>');
  });

  it('computes curved Bezier path and skips zero-length self-loops', () => {
    expect(computeCurvedEdgePath({ x: 10, y: 10, r: 8 }, { x: 10, y: 10, r: 8 })).toBeNull();
    const path = computeCurvedEdgePath({ x: 0, y: 0, r: 10 }, { x: 200, y: 0, r: 10 });
    expect(path).toMatch(/^M \d+\.\d+ \d+\.\d+ Q /);
  });
});
