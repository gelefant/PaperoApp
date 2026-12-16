<script lang="ts">
  import type { PDFDocumentProxy, PDFPageProxy, RenderTask } from 'pdfjs-dist';
  import { api } from '../../api';
  import type { Lang } from '../../i18n';
  import type { PdfJsModule } from '../../pdfjsLoader';
  import { attachSelectableTextLayer, fitDjvuTextLayerSpans } from '../../textLayerSelection';
  import type { ExtractedSpan } from '../../types';
  import { extractPdfPageLinks } from './pdfLinkUtils';

  const MAX_CANVAS_PIXELS = 16_777_216; // 16 MP cap prevents 80+ MB Retina BackingStore spikes

  interface Props {
    lang: Lang;
    pdfjsLib: PdfJsModule;
    doc: PDFDocumentProxy;
    fileId: number;
    hasOcrText: boolean;
    pageOrd: number;
    scale: number;
    rotation: number;
    width: number;
    height: number;
    ocrSpansCache: Map<number, ExtractedSpan[]>;
    onInternalLink: (dest: unknown) => void;
    onInternalLinkHover: (dest: unknown, anchorRect: DOMRect) => void;
    onInternalLinkLeave: () => void;
    onExternalLink: (url: string) => void;
  }

  let {
    lang,
    pdfjsLib,
    doc,
    fileId,
    hasOcrText,
    pageOrd,
    scale,
    rotation,
    width,
    height,
    ocrSpansCache,
    onInternalLink,
    onInternalLinkHover,
    onInternalLinkLeave,
    onExternalLink,
  }: Props = $props();

  interface RenderParams {
    lang: Lang;
    pdfjsLib: PdfJsModule;
    doc: PDFDocumentProxy;
    fileId: number;
    hasOcrText: boolean;
    pageOrd: number;
    scale: number;
    rotation: number;
    width: number;
    height: number;
    ocrSpansCache: Map<number, ExtractedSpan[]>;
    onInternalLink: (dest: unknown) => void;
    onInternalLinkHover: (dest: unknown, anchorRect: DOMRect) => void;
    onInternalLinkLeave: () => void;
    onExternalLink: (url: string) => void;
  }

  function pdfPageAction(surfaceEl: HTMLDivElement, initial: RenderParams) {
    let current = initial;
    let activeTask: RenderTask | null = null;
    let activeTextLayer: { cancel?: () => void } | null = null;
    let renderedPage: PDFPageProxy | null = null;
    let detachSelection: (() => void) | null = null;
    let renderToken = 0;
    let lastRenderedKey = '';

    async function draw(params: RenderParams) {
      const key = `${params.lang}:${params.fileId}:${params.hasOcrText ? 1 : 0}:${params.pageOrd}:${params.scale.toFixed(4)}:${params.rotation}:${params.width}x${params.height}`;
      if (key === lastRenderedKey) return;

      const token = ++renderToken;
      if (activeTextLayer) {
        try {
          activeTextLayer.cancel?.();
        } catch {
          // Ignore textLayer cancellation errors
        }
        activeTextLayer = null;
      }
      if (activeTask) {
        const prev = activeTask;
        activeTask = null;
        try {
          prev.cancel();
          await prev.promise;
        } catch {
          // Ignore cancellation errors
        }
      }
      if (token !== renderToken) return;

      const canvas = surfaceEl.querySelector('canvas');
      const textDiv = surfaceEl.querySelector('.textLayer') as HTMLDivElement | null;
      const linkDiv = surfaceEl.querySelector('.linkLayer') as HTMLDivElement | null;
      if (!canvas || !textDiv) return;

      try {
        const page = await params.doc.getPage(params.pageOrd);
        if (token !== renderToken) {
          page.cleanup();
          return;
        }
        if (renderedPage && renderedPage !== page) {
          renderedPage.cleanup();
        }
        renderedPage = page;

        const baseDpr = window.devicePixelRatio || 1;
        const effectiveRot = (page.rotate + params.rotation) % 360;
        const viewport = page.getViewport({ scale: params.scale, rotation: effectiveRot });
        const rawPixels =
          Math.max(1, viewport.width * baseDpr) * Math.max(1, viewport.height * baseDpr);
        const renderDpr =
          rawPixels > MAX_CANVAS_PIXELS
            ? baseDpr * Math.sqrt(MAX_CANVAS_PIXELS / rawPixels)
            : baseDpr;

        canvas.width = Math.max(1, Math.floor(viewport.width * renderDpr));
        canvas.height = Math.max(1, Math.floor(viewport.height * renderDpr));
        canvas.style.width = `${Math.floor(viewport.width)}px`;
        canvas.style.height = `${Math.floor(viewport.height)}px`;

        const ctx = canvas.getContext('2d');
        if (!ctx) return;

        const task = page.render({
          canvasContext: ctx,
          viewport,
          transform: renderDpr !== 1 ? [renderDpr, 0, 0, renderDpr, 0, 0] : undefined,
        });
        activeTask = task;
        await task.promise;
        if (token !== renderToken) return;
        activeTask = null;
        lastRenderedKey = key;

        // TextLayer (native PDF text layer, or cached SQLite OCR overlay on scanned PDFs)
        try {
          detachSelection?.();
          detachSelection = null;
          textDiv.textContent = '';
          textDiv.removeAttribute('data-main-rotation');
          textDiv.style.width = `${Math.floor(viewport.width)}px`;
          textDiv.style.height = `${Math.floor(viewport.height)}px`;
          textDiv.style.setProperty('--scale-factor', String(params.scale));
          const textContent = await page.getTextContent();
          if (token !== renderToken) return;
          const hasNativeText =
            Array.isArray(textContent.items) &&
            textContent.items.some(
              (it) => 'str' in it && typeof it.str === 'string' && it.str.trim().length > 0
            );
          if (hasNativeText) {
            const textLayer = new params.pdfjsLib.TextLayer({
              textContentSource: textContent,
              container: textDiv,
              viewport,
            });
            activeTextLayer = textLayer;
            await textLayer.render();
            if (token !== renderToken) return;
            activeTextLayer = null;
            detachSelection = attachSelectableTextLayer(textDiv);
          } else if (params.hasOcrText) {
            let ocrSpans = params.ocrSpansCache.get(params.pageOrd);
            if (ocrSpans === undefined) {
              ocrSpans = await api
                .getPageOcrSpans(params.fileId, params.pageOrd)
                .catch(() => [] as ExtractedSpan[]);
              if (token !== renderToken) return;
              if (params.ocrSpansCache.size > 200) {
                const firstKey = params.ocrSpansCache.keys().next().value;
                if (firstKey !== undefined) params.ocrSpansCache.delete(firstKey);
              }
              params.ocrSpansCache.set(params.pageOrd, ocrSpans);
            }
            if (token !== renderToken) return;
            if (ocrSpans.length > 0) {
              const rot = ((params.rotation % 360) + 360) % 360;
              const baseW = Math.floor(rot % 180 === 0 ? viewport.width : viewport.height);
              const baseH = Math.floor(rot % 180 === 0 ? viewport.height : viewport.width);
              textDiv.style.width = `${baseW}px`;
              textDiv.style.height = `${baseH}px`;
              if (rot !== 0) {
                textDiv.setAttribute('data-main-rotation', String(rot));
              }
              const frag = document.createDocumentFragment();
              for (const sp of ocrSpans) {
                const el = document.createElement('span');
                el.className = 'djvu-text-span';
                el.style.left = `${sp.bbox.x * 100}%`;
                el.style.top = `${sp.bbox.y * 100}%`;
                el.dataset.wPct = String(sp.bbox.w * 100);
                el.style.height = `${sp.bbox.h * 100}%`;
                el.style.fontSize = `${Math.max(8, sp.bbox.h * baseH * 0.85)}px`;
                el.textContent = sp.text;
                frag.appendChild(el);
              }
              textDiv.appendChild(frag);
              fitDjvuTextLayerSpans(textDiv);
              detachSelection = attachSelectableTextLayer(textDiv);
            }
          }
        } catch {
          // Keep rendered canvas even if TextLayer encounters font quirks
        }

        // PDF Link overlay: internal links (`\ref`, `\cite`, TOC) AND safe external web links (`http/https`)
        if (linkDiv) {
          try {
            linkDiv.textContent = '';
            const anns = await page.getAnnotations({ intent: 'display' });
            if (token !== renderToken) return;
            const links = extractPdfPageLinks(anns, viewport);
            const internalTitle =
              params.lang === 'en' ? 'Go to internal reference' : 'Vai al riferimento interno';
            const externalPrefix =
              params.lang === 'en' ? 'Open in browser: ' : 'Apri nel browser: ';

            for (const lnk of links) {
              const btn = document.createElement('button');
              btn.type = 'button';
              btn.className =
                lnk.kind === 'external'
                  ? 'pdf-link-hotspot external'
                  : 'pdf-link-hotspot';
              btn.style.left = `${lnk.rect.x * 100}%`;
              btn.style.top = `${lnk.rect.y * 100}%`;
              btn.style.width = `${lnk.rect.w * 100}%`;
              btn.style.height = `${lnk.rect.h * 100}%`;

              if (lnk.kind === 'external') {
                btn.title = `${externalPrefix}${lnk.url}`;
                btn.setAttribute('aria-label', `${externalPrefix}${lnk.url}`);
                btn.addEventListener('click', (ev) => {
                  ev.preventDefault();
                  ev.stopPropagation();
                  current.onInternalLinkLeave();
                  current.onExternalLink(lnk.url);
                });
              } else {
                btn.title = internalTitle;
                btn.setAttribute('aria-label', internalTitle);
                btn.addEventListener('click', (ev) => {
                  ev.preventDefault();
                  ev.stopPropagation();
                  current.onInternalLinkLeave();
                  current.onInternalLink(lnk.dest);
                });
                btn.addEventListener('mouseenter', () => {
                  current.onInternalLinkHover(lnk.dest, btn.getBoundingClientRect());
                });
                btn.addEventListener('mouseleave', () => {
                  current.onInternalLinkLeave();
                });
              }
              linkDiv.appendChild(btn);
            }
          } catch {
            // Ignore malformed PDF link annotations
          }
        }
      } catch (err) {
        if (token === renderToken) {
          activeTask = null;
          const name = (err as { name?: string })?.name;
          if (name !== 'RenderingCancelledException') {
            console.warn(`PDF page ${params.pageOrd} render error:`, err);
          }
        }
      }
    }

    void draw(current);

    return {
      update(next: RenderParams) {
        current = next;
        void draw(current);
      },
      destroy() {
        renderToken++;
        detachSelection?.();
        detachSelection = null;
        if (activeTextLayer) {
          try {
            activeTextLayer.cancel?.();
          } catch {
            // Ignore
          }
          activeTextLayer = null;
        }
        if (activeTask) {
          try {
            activeTask.cancel();
          } catch {
            // Ignore
          }
          activeTask = null;
        }
        if (renderedPage) {
          try {
            renderedPage.cleanup();
          } catch {
            // Ignore
          }
          renderedPage = null;
        }
        const canvas = surfaceEl.querySelector('canvas');
        if (canvas) {
          canvas.width = 0;
          canvas.height = 0;
        }
        const linkDiv = surfaceEl.querySelector('.linkLayer');
        if (linkDiv) {
          linkDiv.textContent = '';
        }
      },
    };
  }
</script>

<div
  class="pdf-page-surface"
  use:pdfPageAction={{
    lang,
    pdfjsLib,
    doc,
    fileId,
    hasOcrText,
    pageOrd,
    scale,
    rotation,
    width,
    height,
    ocrSpansCache,
    onInternalLink,
    onInternalLinkHover,
    onInternalLinkLeave,
    onExternalLink,
  }}
>
  <canvas class="pdf-canvas page-media"></canvas>
  <div class="textLayer"></div>
  <div class="linkLayer"></div>
</div>

<style>
  .pdf-page-surface {
    position: relative;
    width: 100%;
    height: 100%;
  }
  .pdf-canvas {
    display: block;
    pointer-events: none;
    -webkit-user-select: none;
    user-select: none;
  }
  .linkLayer {
    position: absolute;
    inset: 0;
    pointer-events: none;
    z-index: 4;
  }
  .linkLayer :global(.pdf-link-hotspot) {
    position: absolute;
    pointer-events: auto;
    border: none;
    background: transparent;
    padding: 0;
    cursor: pointer;
    border-radius: 2px;
    transition: background 0.12s;
  }
  .linkLayer :global(.pdf-link-hotspot:hover) {
    background: rgba(59, 130, 246, 0.16);
    outline: 1px solid rgba(59, 130, 246, 0.45);
  }
  .linkLayer :global(.pdf-link-hotspot.external:hover) {
    background: rgba(16, 185, 129, 0.14);
    outline: 1px dashed rgba(16, 185, 129, 0.65);
  }
  :global(.scroll-viewport.selecting-text) .linkLayer :global(.pdf-link-hotspot) {
    pointer-events: none;
  }
</style>
