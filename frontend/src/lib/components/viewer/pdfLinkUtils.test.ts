import { describe, expect, it } from 'vitest';
import { extractPdfPageLinks, parseSafeExternalHttpUrl } from './pdfLinkUtils';

describe('pdfLinkUtils', () => {
  it('accepts safe http/https URLs and rejects unsafe schemes', () => {
    expect(parseSafeExternalHttpUrl('https://arxiv.org/abs/2301.00001')).toBe(
      'https://arxiv.org/abs/2301.00001'
    );
    expect(parseSafeExternalHttpUrl('http://dx.doi.org/10.1000/xyz')).toBe(
      'http://dx.doi.org/10.1000/xyz'
    );
    expect(parseSafeExternalHttpUrl('javascript:alert(1)')).toBeNull();
    expect(parseSafeExternalHttpUrl('file:///etc/passwd')).toBeNull();
    expect(parseSafeExternalHttpUrl('data:text/html,<b>x</b>')).toBeNull();
    expect(parseSafeExternalHttpUrl('https://evil.com/\nfoo')).toBeNull();
    expect(parseSafeExternalHttpUrl('')).toBeNull();
  });

  it('extracts both internal destinations and safe external web links from PDF annotations', () => {
    const vp = {
      width: 600,
      height: 800,
      convertToViewportRectangle: (r: number[]) => r,
    };
    const links = extractPdfPageLinks(
      [
        { subtype: 'Link', dest: 'theorem.3.2', rect: [60, 80, 180, 100] },
        { subtype: 'Link', url: 'https://mathscinet.ams.org/mr/1234', rect: [60, 160, 300, 180] },
        { subtype: 'Link', unsafeUrl: 'javascript:alert(1)', rect: [60, 240, 200, 260] },
        { subtype: 'Text', url: 'https://ignored.example', rect: [60, 300, 100, 320] },
      ],
      vp
    );
    expect(links).toHaveLength(2);
    expect(links[0].kind).toBe('internal');
    if (links[0].kind === 'internal') {
      expect(links[0].dest).toBe('theorem.3.2');
      expect(links[0].rect.x).toBeCloseTo(0.1);
    }
    expect(links[1].kind).toBe('external');
    if (links[1].kind === 'external') {
      expect(links[1].url).toBe('https://mathscinet.ams.org/mr/1234');
      expect(links[1].rect.y).toBeCloseTo(0.2);
    }
  });
});
