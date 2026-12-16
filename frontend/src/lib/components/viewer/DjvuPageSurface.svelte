<script lang="ts">
  import type { Lang } from '../../i18n';
  import { attachSelectableTextLayer, fitDjvuTextLayerSpans } from '../../textLayerSelection';
  import type { ExtractedSpan } from '../../types';

  interface Props {
    lang: Lang;
    pageOrd: number;
    width: number;
    height: number;
    rotationDeg: number;
    imgUrl: string | undefined;
    spans: ExtractedSpan[];
  }

  let { lang, pageOrd, width, height, rotationDeg, imgUrl, spans }: Props = $props();

  const swapped = $derived(rotationDeg % 180 !== 0);

  interface DjvuTextLayerParams {
    spanCount: number;
    width: number;
    height: number;
  }

  function djvuTextLayerAction(node: HTMLDivElement, initial: DjvuTextLayerParams) {
    const detach = attachSelectableTextLayer(node);
    let rafId: number | null = null;
    const scheduleFit = () => {
      if (rafId !== null) cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        rafId = null;
        if (node.isConnected) fitDjvuTextLayerSpans(node);
      });
    };
    if (initial.spanCount > 0) scheduleFit();
    return {
      update(next: DjvuTextLayerParams) {
        if (next.spanCount > 0) scheduleFit();
      },
      destroy() {
        if (rafId !== null) cancelAnimationFrame(rafId);
        detach();
      },
    };
  }
</script>

<div
  class="djvu-rot-wrap"
  style={swapped
    ? `position:absolute;left:50%;top:50%;width:${height}px;height:${width}px;transform:translate(-50%,-50%) rotate(${rotationDeg}deg);`
    : rotationDeg === 180
      ? 'transform:rotate(180deg);'
      : ''}
>
  {#if imgUrl}
    <img
      class="djvu-page-img page-media"
      src={imgUrl}
      alt={lang === 'en' ? `Page ${pageOrd}` : `Pagina ${pageOrd}`}
      draggable="false"
    />
  {:else}
    <div class="page-placeholder">
      {lang === 'en' ? `Rendering DjVu p. ${pageOrd}…` : `Rendering DjVu p. ${pageOrd}…`}
    </div>
  {/if}
  <div
    class="djvu-text-layer"
    use:djvuTextLayerAction={{
      spanCount: spans.length,
      width,
      height,
    }}
  >
    {#each spans as sp}
      <span
        class="djvu-text-span"
        data-w-pct={sp.bbox.w * 100}
        style="left: {sp.bbox.x * 100}%; top: {sp.bbox.y * 100}%; height: {sp.bbox.h * 100}%; font-size: {Math.max(8, sp.bbox.h * (swapped ? width : height) * 0.85)}px;"
      >{sp.text}</span>
    {/each}
  </div>
</div>

<style>
  .djvu-rot-wrap {
    position: relative;
    width: 100%;
    height: 100%;
  }
  .djvu-page-img {
    width: 100%;
    height: 100%;
    display: block;
    pointer-events: none;
    -webkit-user-select: none;
    user-select: none;
  }
  .page-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    color: #94a3b8;
  }
</style>
