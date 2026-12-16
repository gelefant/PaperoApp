<script lang="ts">
  import { tr, type Lang } from '../../i18n';
  import type { CitationLinkItem } from '../../types';
  import Icon from '../Icon.svelte';
  import type { LinkPreviewState, PageColorMode } from './viewerTypes';

  interface Props {
    lang: Lang;
    linkPreview: LinkPreviewState;
    colorMode: PageColorMode;
    onMouseEnter: () => void;
    onMouseLeave: () => void;
    onJump: (dest: unknown) => void;
    onOpenLibraryDoc?: (doc: CitationLinkItem, inSplit: boolean) => void;
  }

  let {
    lang,
    linkPreview,
    colorMode,
    onMouseEnter,
    onMouseLeave,
    onJump,
    onOpenLibraryDoc,
  }: Props = $props();
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="link-preview-popover mode-{colorMode}"
  style="left: {linkPreview.x}px; top: {linkPreview.y}px; width: {linkPreview.width + 12}px;"
  onmouseenter={onMouseEnter}
  onmouseleave={onMouseLeave}
>
  <div class="lp-head">
    <span>
      {tr(lang, 'linkPreviewLabel')} {linkPreview.printedLabel ?? linkPreview.pageOrd}
    </span>
    <button
      type="button"
      class="lp-jump-btn"
      onclick={() => onJump(linkPreview.dest)}
    >
      {tr(lang, 'goToPageBtn')}
    </button>
  </div>
  <div
    class="lp-body"
    style="width: {linkPreview.width}px; height: {linkPreview.height}px;"
  >
    {#if linkPreview.imageUrl}
      <button
        type="button"
        class="lp-img-btn"
        onclick={() => onJump(linkPreview.dest)}
      >
        <img
          src={linkPreview.imageUrl}
          alt={`Preview p. ${linkPreview.pageOrd}`}
          class="lp-img"
          style="width: {linkPreview.width}px; height: {linkPreview.height}px;"
        />
      </button>
    {:else}
      <div class="lp-loading">{lang === 'en' ? 'Loading preview…' : 'Caricamento anteprima…'}</div>
    {/if}
  </div>
  {#if linkPreview.matchedLibraryDoc && onOpenLibraryDoc}
    <div class="lp-library-bridge">
      <div class="lp-lib-info" title={linkPreview.matchedLibraryDoc.title}>
        <span class="lp-lib-badge">✓ {tr(lang, 'ownedInLibraryBadge')}</span>
        <span class="lp-lib-title">{linkPreview.matchedLibraryDoc.title}</span>
      </div>
      <div class="lp-lib-actions">
        <button
          type="button"
          class="lp-lib-btn primary"
          onclick={() => {
            const doc = linkPreview.matchedLibraryDoc;
            if (doc) onOpenLibraryDoc(doc, false);
          }}
        >
          {tr(lang, 'openInPaperoBtn')}
        </button>
        <button
          type="button"
          class="lp-lib-btn"
          onclick={() => {
            const doc = linkPreview.matchedLibraryDoc;
            if (doc) onOpenLibraryDoc(doc, true);
          }}
        >
          <Icon name="columns" size={12} />
          <span>{tr(lang, 'openSideBySideBtn')}</span>
        </button>
      </div>
    </div>
  {/if}
</div>

<style>
  .link-preview-popover {
    position: absolute;
    z-index: 36;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 8px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.28);
    overflow: hidden;
    padding: 5px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    pointer-events: auto;
  }
  .lp-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
    padding: 0 3px;
  }
  .lp-jump-btn {
    border: none;
    background: transparent;
    color: var(--accent);
    font-size: 11px;
    font-weight: 600;
    padding: 1px 4px;
    cursor: pointer;
  }
  .lp-jump-btn:hover {
    text-decoration: underline;
  }
  .lp-body {
    overflow: hidden;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: #ffffff;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .lp-img-btn {
    border: none;
    background: transparent;
    padding: 0;
    margin: 0;
    cursor: pointer;
    display: block;
    line-height: 0;
  }
  .lp-img {
    display: block;
    object-fit: cover;
    object-position: top left;
  }
  .link-preview-popover.mode-sepia .lp-img {
    filter: sepia(0.32) contrast(0.96) brightness(0.96);
  }
  .link-preview-popover.mode-night .lp-img {
    filter: invert(0.9) hue-rotate(180deg) contrast(0.94);
  }
  .lp-loading {
    font-size: 11px;
    color: #64748b;
  }
  .lp-library-bridge {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 5px 2px;
    border-top: 1px solid var(--border);
    background: var(--bg-panel);
  }
  .lp-lib-info {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 1;
  }
  .lp-lib-badge {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--book-soft);
    color: var(--book);
    border: 1px solid var(--book-border);
    flex-shrink: 0;
  }
  .lp-lib-title {
    font-size: 11px;
    font-weight: 600;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lp-lib-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }
  .lp-lib-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 5px;
    cursor: pointer;
  }
</style>
