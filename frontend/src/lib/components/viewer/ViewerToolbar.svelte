<script lang="ts">
  import { tr, type Lang } from '../../i18n';
  import type { LlmProvider } from '../../types';
  import Icon from '../Icon.svelte';
  import type { PageColorMode, ViewerSidebarMode, ViewerZoomMode } from './viewerTypes';

  interface Props {
    lang: Lang;
    sidebarMode: ViewerSidebarMode;
    annotationsCount: number;
    statementsCount: number;
    jumpBackCount: number;
    jumpForwardCount: number;
    goToInput: string;
    pageInputEl?: HTMLInputElement;
    pageCount: number;
    isCurrentPageBookmarked: boolean;
    zoomMode: ViewerZoomMode;
    zoomPercent: number;
    matchesCount: number;
    activeMatchIndex: number;
    inkMode: boolean;
    hideAnnotations: boolean;
    snipMode: boolean;
    findBarOpen: boolean;
    showViewPopover: boolean;
    colorMode: PageColorMode;
    spreadMode: boolean;
    rotationDeg: number;
    llmProvider: LlmProvider;
    hasDocInfo: boolean;
    askOpen: boolean;
    canOpenExternal: boolean;
    onToggleThumbnails: () => void;
    onToggleSidebar: (mode: Exclude<ViewerSidebarMode, 'none' | 'thumbnails'>) => void;
    onJumpBack: () => void;
    onJumpForward: () => void;
    onGoToSubmit: (e: Event) => void;
    onToggleBookmark: () => void;
    onSetZoomMode: (mode: 'fit-width' | 'fit-page') => void;
    onZoomStep: (delta: number) => void;
    onSelectMatchIndex?: (idx: number) => void;
    onToggleInkMode: () => void;
    onToggleHideAnnotations: () => void;
    onToggleSnipMode: () => void;
    onToggleFindBar: () => void;
    onToggleViewPopover: () => void;
    onSetColorMode: (mode: PageColorMode) => void;
    onSetSpreadMode: (spread: boolean) => void;
    onRotateBy: (delta: number) => void;
    onToggleAsk: () => void;
    onOpenExternal: () => void;
  }

  let {
    lang,
    sidebarMode,
    annotationsCount,
    statementsCount,
    jumpBackCount,
    jumpForwardCount,
    goToInput = $bindable('1'),
    pageInputEl = $bindable<HTMLInputElement | undefined>(undefined),
    pageCount,
    isCurrentPageBookmarked,
    zoomMode,
    zoomPercent,
    matchesCount,
    activeMatchIndex,
    inkMode,
    hideAnnotations,
    snipMode,
    findBarOpen,
    showViewPopover,
    colorMode,
    spreadMode,
    rotationDeg,
    llmProvider,
    hasDocInfo,
    askOpen,
    canOpenExternal,
    onToggleThumbnails,
    onToggleSidebar,
    onJumpBack,
    onJumpForward,
    onGoToSubmit,
    onToggleBookmark,
    onSetZoomMode,
    onZoomStep,
    onSelectMatchIndex,
    onToggleInkMode,
    onToggleHideAnnotations,
    onToggleSnipMode,
    onToggleFindBar,
    onToggleViewPopover,
    onSetColorMode,
    onSetSpreadMode,
    onRotateBy,
    onToggleAsk,
    onOpenExternal,
  }: Props = $props();
</script>

<div class="viewer-toolbar">
  <!-- Left sidebar toggles: Thumbnails / Outline / Annotations / Statements -->
  <div class="group">
    <button
      type="button"
      class="v-icon-btn"
      class:active={sidebarMode === 'thumbnails'}
      title={tr(lang, 'thumbnailsTip')}
      aria-label={tr(lang, 'thumbnailsTip')}
      onclick={onToggleThumbnails}
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="3" y="3" width="7" height="7" rx="1" />
        <rect x="14" y="3" width="7" height="7" rx="1" />
        <rect x="3" y="14" width="7" height="7" rx="1" />
        <rect x="14" y="14" width="7" height="7" rx="1" />
      </svg>
    </button>
    <button
      type="button"
      class="v-icon-btn"
      class:active={sidebarMode === 'outline'}
      title={tr(lang, 'outlineTip')}
      aria-label={tr(lang, 'outlineTip')}
      onclick={() => onToggleSidebar('outline')}
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
        <path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01" />
      </svg>
    </button>
    <button
      type="button"
      class="v-icon-btn"
      class:active={sidebarMode === 'annotations'}
      title={`${tr(lang, 'annotationsTip')} (${annotationsCount})`}
      aria-label={tr(lang, 'annotationsTip')}
      onclick={() => onToggleSidebar('annotations')}
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 20h9" />
        <path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z" />
      </svg>
      {#if annotationsCount > 0}
        <span class="mini-count">{annotationsCount}</span>
      {/if}
    </button>
    <button
      type="button"
      class="v-icon-btn"
      class:active={sidebarMode === 'statements'}
      title={tr(lang, 'statementsTip')}
      aria-label={tr(lang, 'statementsTip')}
      onclick={() => onToggleSidebar('statements')}
    >
      <span style="font-weight: 700; font-size: 13px; line-height: 1;">§</span>
      {#if statementsCount > 0}
        <span class="mini-count">{statementsCount}</span>
      {/if}
    </button>
  </div>

  <!-- Jump history Back/Forward -->
  {#if jumpBackCount > 0 || jumpForwardCount > 0}
    <div class="group">
      <button
        type="button"
        class="v-icon-btn"
        disabled={jumpBackCount === 0}
        title={tr(lang, 'jumpBackTip')}
        aria-label={tr(lang, 'jumpBackTip')}
        onclick={onJumpBack}
      >
        ←
      </button>
      <button
        type="button"
        class="v-icon-btn"
        disabled={jumpForwardCount === 0}
        title={tr(lang, 'jumpForwardTip')}
        aria-label={tr(lang, 'jumpForwardTip')}
        onclick={onJumpForward}
      >
        →
      </button>
    </div>
  {/if}

  <!-- Page indicator & Quick bookmark -->
  <form class="group" onsubmit={onGoToSubmit}>
    <input
      class="page-input"
      bind:this={pageInputEl}
      bind:value={goToInput}
      title={lang === 'en' ? 'Page number (Enter to jump)' : 'Numero di pagina (Invio per andare)'}
      aria-label={lang === 'en' ? 'Current page' : 'Pagina corrente'}
    />
    <span class="pg-total">/ {pageCount}</span>
    <button
      type="button"
      class="v-icon-btn"
      class:active={isCurrentPageBookmarked}
      title={isCurrentPageBookmarked
        ? lang === 'en'
          ? 'Remove page bookmark'
          : 'Rimuovi segnalibro pagina'
        : lang === 'en'
          ? 'Bookmark this page'
          : 'Aggiungi segnalibro a questa pagina'}
      aria-label={tr(lang, 'kindBookmark')}
      onclick={onToggleBookmark}
    >
      <svg
        viewBox="0 0 24 24"
        width="14"
        height="14"
        fill={isCurrentPageBookmarked ? 'currentColor' : 'none'}
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" />
      </svg>
    </button>
  </form>

  <!-- Zoom controls -->
  <div class="group">
    <button
      type="button"
      class="v-icon-btn"
      class:active={zoomMode === 'fit-width'}
      title={tr(lang, 'fitWidthTip')}
      aria-label={tr(lang, 'fitWidthTip')}
      onclick={() => onSetZoomMode('fit-width')}
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M4 8V5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v3M4 16v3a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-3" />
        <path d="M7 12h10M7 12l2.5-2.5M7 12l2.5 2.5M17 12l-2.5-2.5M17 12l-2.5 2.5" />
      </svg>
    </button>
    <button
      type="button"
      class="v-icon-btn"
      class:active={zoomMode === 'fit-page'}
      title={tr(lang, 'fitPageTip')}
      aria-label={tr(lang, 'fitPageTip')}
      onclick={() => onSetZoomMode('fit-page')}
    >
      <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="5" y="3" width="14" height="18" rx="2" />
        <path d="M9 9h6M9 15h6" />
      </svg>
    </button>
    <button
      type="button"
      class="v-icon-btn"
      title={tr(lang, 'zoomOutTip')}
      aria-label={tr(lang, 'zoomOutTip')}
      onclick={() => onZoomStep(-0.15)}
    >
      −
    </button>
    <span class="zoom-pct">{zoomPercent}%</span>
    <button
      type="button"
      class="v-icon-btn"
      title={tr(lang, 'zoomInTip')}
      aria-label={tr(lang, 'zoomInTip')}
      onclick={() => onZoomStep(0.15)}
    >
      +
    </button>
  </div>

  <!-- Search match stepper when opened from library content search -->
  {#if matchesCount > 1}
    <div class="group">
      <button
        type="button"
        class="v-icon-btn"
        title={lang === 'en' ? 'Previous match' : 'Passaggio precedente'}
        onclick={() => onSelectMatchIndex?.((activeMatchIndex - 1 + matchesCount) % matchesCount)}
      >
        ◀
      </button>
      <span class="match-count">{activeMatchIndex + 1}/{matchesCount}</span>
      <button
        type="button"
        class="v-icon-btn"
        title={lang === 'en' ? 'Next match' : 'Passaggio successivo'}
        onclick={() => onSelectMatchIndex?.((activeMatchIndex + 1) % matchesCount)}
      >
        ▶
      </button>
    </div>
  {/if}

  <!-- Right-aligned discreet tools -->
  <div class="group right-tools">
    <button
      type="button"
      class="v-icon-btn"
      class:active={inkMode}
      title={tr(lang, 'inkModeTip')}
      aria-label={tr(lang, 'inkModeTip')}
      onclick={onToggleInkMode}
    >
      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M17 3a2.85 2.85 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" />
        <path d="m15 5 4 4" />
      </svg>
    </button>

    {#if annotationsCount > 0 || hideAnnotations}
      <button
        type="button"
        class="v-icon-btn"
        class:active={hideAnnotations}
        title={hideAnnotations ? tr(lang, 'showAnnotationsTip') : tr(lang, 'hideAnnotationsTip')}
        aria-label={hideAnnotations ? tr(lang, 'showAnnotationsTip') : tr(lang, 'hideAnnotationsTip')}
        onclick={onToggleHideAnnotations}
      >
        {#if hideAnnotations}
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M9.88 9.88a3 3 0 1 0 4.24 4.24" />
            <path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c7 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68" />
            <path d="M6.61 6.61A13.526 13.526 0 0 0 2 12s3 7 10 7a9.74 9.74 0 0 0 5.39-1.61" />
            <line x1="2" x2="22" y1="2" y2="22" />
          </svg>
        {:else}
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z" />
            <circle cx="12" cy="12" r="3" />
          </svg>
        {/if}
      </button>
    {/if}

    <button
      type="button"
      class="v-icon-btn"
      class:active={snipMode}
      title={tr(lang, 'areaSnipTip')}
      aria-label={tr(lang, 'areaSnipTip')}
      onclick={onToggleSnipMode}
    >
      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M6 2v14a2 2 0 0 0 2 2h14" />
        <path d="M18 22V8a2 2 0 0 0-2-2H2" />
      </svg>
    </button>

    <button
      type="button"
      class="v-icon-btn"
      class:active={findBarOpen}
      title={tr(lang, 'findInDocTip')}
      aria-label={tr(lang, 'findInDocTip')}
      onclick={onToggleFindBar}
    >
      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" aria-hidden="true">
        <circle cx="11" cy="11" r="7" />
        <path d="m20 20-3.5-3.5" />
      </svg>
    </button>

    <div class="view-popover-anchor">
      <button
        type="button"
        class="v-icon-btn"
        class:active={showViewPopover || colorMode !== 'normal' || spreadMode || rotationDeg !== 0}
        title={tr(lang, 'viewOptionsTip')}
        aria-label={tr(lang, 'viewOptionsTip')}
        onclick={onToggleViewPopover}
      >
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <circle cx="12" cy="12" r="4" />
          <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" />
        </svg>
      </button>

      {#if showViewPopover}
        <div class="view-popover" role="dialog" tabindex="-1" aria-label={tr(lang, 'viewOptionsTip')}>
          <div class="vp-row">
            <span class="vp-label">{tr(lang, 'pageColorLabel')}</span>
            <div class="vp-seg">
              <button type="button" class:active={colorMode === 'normal'} onclick={() => onSetColorMode('normal')}>
                {tr(lang, 'colorNormal')}
              </button>
              <button type="button" class:active={colorMode === 'sepia'} onclick={() => onSetColorMode('sepia')}>
                {tr(lang, 'colorSepia')}
              </button>
              <button type="button" class:active={colorMode === 'night'} onclick={() => onSetColorMode('night')}>
                {tr(lang, 'colorNight')}
              </button>
            </div>
          </div>

          <div class="vp-row">
            <span class="vp-label">{tr(lang, 'layoutLabel')}</span>
            <div class="vp-seg">
              <button type="button" class:active={!spreadMode} onclick={() => onSetSpreadMode(false)}>
                {tr(lang, 'onePage')}
              </button>
              <button type="button" class:active={spreadMode} onclick={() => onSetSpreadMode(true)}>
                {tr(lang, 'twoPages')}
              </button>
            </div>
          </div>

          <div class="vp-row">
            <span class="vp-label">{tr(lang, 'rotationLabel')} {rotationDeg ? `(${rotationDeg}°)` : ''}</span>
            <div class="vp-seg">
              <button type="button" class="vp-icon-btn" onclick={() => onRotateBy(-90)}>
                <Icon name="rotate-ccw" size={12} />
                <span>−90°</span>
              </button>
              <button type="button" class="vp-icon-btn" onclick={() => onRotateBy(90)}>
                <Icon name="rotate-cw" size={12} />
                <span>+90°</span>
              </button>
              {#if rotationDeg !== 0}
                <button type="button" onclick={() => onRotateBy(-rotationDeg)}>0°</button>
              {/if}
            </div>
          </div>
        </div>
      {/if}
    </div>

    {#if llmProvider !== 'disabled' && hasDocInfo}
      <button
        type="button"
        class="v-icon-btn"
        class:active={askOpen}
        title={lang === 'en' ? 'Ask this document (LLM)' : 'Chiedi a questo documento (LLM)'}
        aria-label={tr(lang, 'askDocumentTitle')}
        onclick={onToggleAsk}
      >
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="m12 3 1.8 4.2L18 9l-4.2 1.8L12 15l-1.8-4.2L6 9l4.2-1.8z" />
          <path d="M5 17h14M5 21h9" />
        </svg>
      </button>
    {/if}

    {#if canOpenExternal}
      <button
        type="button"
        class="v-icon-btn"
        title={tr(lang, 'openExternalTip')}
        aria-label={tr(lang, 'openExternalTip')}
        onclick={onOpenExternal}
      >
        <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
          <path d="M15 3h6v6" />
          <path d="M10 14 21 3" />
        </svg>
      </button>
    {/if}
  </div>
</div>

<style>
  .viewer-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
  }
  .group {
    display: flex;
    align-items: center;
    gap: 3px;
  }
  .right-tools {
    margin-left: auto;
  }
  .v-icon-btn {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 28px;
    height: 28px;
    padding: 0 6px;
    border-radius: 6px;
    font-weight: 600;
  }
  .mini-count {
    font-size: 9.5px;
    margin-left: 3px;
    opacity: 0.85;
  }
  button.active {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .page-input {
    width: 48px;
    height: 28px;
    text-align: center;
    padding: 2px 4px;
  }
  .pg-total {
    font-size: 12px;
    color: var(--text-muted);
    margin-right: 2px;
  }
  .zoom-pct,
  .match-count {
    font-size: 11.5px;
    min-width: 36px;
    text-align: center;
    color: var(--text-muted);
  }
  .view-popover-anchor {
    position: relative;
  }
  .view-popover {
    position: absolute;
    right: 0;
    top: 34px;
    z-index: 30;
    width: 240px;
    padding: 10px;
    border-radius: 8px;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.24);
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .vp-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .vp-label {
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .vp-seg {
    display: flex;
    gap: 4px;
  }
  .vp-seg button {
    flex: 1;
    font-size: 11px;
    padding: 3px 6px;
    border-radius: 5px;
  }
  .vp-icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
  }
</style>
