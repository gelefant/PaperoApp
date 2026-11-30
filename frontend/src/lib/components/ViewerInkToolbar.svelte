<script lang="ts">
  import { tr, type Lang } from '../i18n';

  export interface InkColorChoice {
    id: string;
    hex: string;
    labelIt: string;
    labelEn: string;
  }

  interface Props {
    lang?: Lang;
    inkTool: 'pen' | 'highlighter' | 'eraser' | 'text';
    inkColor: string;
    inkSize: 'thin' | 'medium' | 'thick';
    inkTouchScrolls: boolean;
    colors: readonly InkColorChoice[];
    canUndo: boolean;
    canRedo: boolean;
    onSelectTool: (tool: 'pen' | 'highlighter' | 'eraser' | 'text') => void;
    onSelectColor: (color: string) => void;
    onSelectSize: (size: 'thin' | 'medium' | 'thick') => void;
    onToggleTouchScroll: (checked: boolean) => void;
    onUndo: () => void;
    onRedo: () => void;
    onClose: () => void;
  }

  let {
    lang = 'it',
    inkTool,
    inkColor,
    inkSize,
    inkTouchScrolls,
    colors,
    canUndo,
    canRedo,
    onSelectTool,
    onSelectColor,
    onSelectSize,
    onToggleTouchScroll,
    onUndo,
    onRedo,
    onClose,
  }: Props = $props();
</script>

<div class="ink-toolbar-banner" role="toolbar" aria-label={tr(lang, 'inkModeTip')}>
  <div class="ink-seg">
    <button
      type="button"
      class:active={inkTool === 'pen'}
      onclick={() => onSelectTool('pen')}
    >
      ✎ {tr(lang, 'inkPenTool')}
    </button>
    <button
      type="button"
      class:active={inkTool === 'highlighter'}
      onclick={() => onSelectTool('highlighter')}
    >
      🖍 {tr(lang, 'inkHighlighterTool')}
    </button>
    <button
      type="button"
      class:active={inkTool === 'text'}
      title={tr(lang, 'inkTextNoteHint')}
      onclick={() => onSelectTool('text')}
    >
      T {tr(lang, 'inkTextNoteTool')}
    </button>
    <button
      type="button"
      class:active={inkTool === 'eraser'}
      onclick={() => onSelectTool('eraser')}
    >
      ⌫ {tr(lang, 'inkEraserTool')}
    </button>
  </div>

  {#if inkTool !== 'eraser'}
    <span class="ink-sep"></span>
    <div class="ink-colors">
      {#each colors as c}
        <button
          type="button"
          class="ink-dot"
          class:selected={inkColor === c.id}
          style="background: {c.hex};"
          title={lang === 'en' ? c.labelEn : c.labelIt}
          aria-label={lang === 'en' ? c.labelEn : c.labelIt}
          onclick={() => onSelectColor(c.id)}
        ></button>
      {/each}
    </div>
  {/if}

  {#if inkTool !== 'text'}
    <span class="ink-sep"></span>
    <div class="ink-seg">
      <button type="button" class:active={inkSize === 'thin'} onclick={() => onSelectSize('thin')}>
        {tr(lang, 'inkThin')}
      </button>
      <button type="button" class:active={inkSize === 'medium'} onclick={() => onSelectSize('medium')}>
        {tr(lang, 'inkMedium')}
      </button>
      <button type="button" class:active={inkSize === 'thick'} onclick={() => onSelectSize('thick')}>
        {tr(lang, 'inkThick')}
      </button>
    </div>

    <span class="ink-sep"></span>
    <label class="ink-touch-chk" title={tr(lang, 'inkTouchScrollTip')}>
      <input
        type="checkbox"
        checked={inkTouchScrolls}
        onchange={(e) => onToggleTouchScroll((e.currentTarget as HTMLInputElement).checked)}
      />
      <span>{tr(lang, 'inkTouchScrollLabel')}</span>
    </label>
  {:else}
    <span class="ink-sep"></span>
    <span class="ink-text-hint">{tr(lang, 'inkTextNoteHint')}</span>
  {/if}

  <span class="ink-sep"></span>
  <button
    type="button"
    class="ink-mini-btn"
    disabled={!canUndo}
    title={tr(lang, 'inkUndoTip')}
    onclick={onUndo}
  >
    ↶
  </button>
  <button
    type="button"
    class="ink-mini-btn"
    disabled={!canRedo}
    title={tr(lang, 'inkRedoTip')}
    onclick={onRedo}
  >
    ↷
  </button>
  <button type="button" class="ink-close-btn" onclick={onClose}>
    {tr(lang, 'close')} (Esc)
  </button>
</div>

<style>
  .ink-toolbar-banner {
    position: absolute;
    top: 44px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 30;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 5px 10px;
    border-radius: 10px;
    background: var(--bg-panel);
    border: 1px solid var(--accent);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.24);
    font-size: 11.5px;
    max-width: calc(100% - 24px);
  }
  .ink-seg {
    display: flex;
    gap: 2px;
  }
  .ink-seg button,
  .ink-mini-btn,
  .ink-close-btn {
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    border-radius: 5px;
    padding: 2px 7px;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
  }
  .ink-close-btn {
    border-radius: 999px;
  }
  .ink-seg button.active {
    background: var(--accent);
    color: #ffffff;
    border-color: var(--accent);
  }
  .ink-mini-btn:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .ink-sep {
    width: 1px;
    height: 16px;
    background: var(--border);
  }
  .ink-colors {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .ink-dot {
    width: 15px;
    height: 15px;
    border-radius: 50%;
    border: 2px solid transparent;
    padding: 0;
    cursor: pointer;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.35);
  }
  .ink-dot.selected {
    border-color: var(--text);
    transform: scale(1.15);
  }
  .ink-touch-chk {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    color: var(--text-muted);
    cursor: pointer;
    user-select: none;
  }
  .ink-text-hint {
    font-size: 11px;
    color: var(--text-muted);
  }
</style>
