<script lang="ts">
  import { tr, type Lang } from '../i18n';
  import Icon from './Icon.svelte';
  import type { TextNoteFontFamily } from '../types';

  export interface InkColorChoice {
    id: string;
    hex: string;
    labelIt: string;
    labelEn: string;
  }

  const TEXT_FONT_SIZES = [9, 10, 11, 12, 14, 16, 18, 22, 28, 36] as const;

  interface Props {
    lang?: Lang;
    inkTool: 'pen' | 'highlighter' | 'eraser' | 'text';
    inkColor: string;
    inkSize: 'thin' | 'medium' | 'thick';
    textFontFamily?: TextNoteFontFamily;
    textFontSizePt?: number;
    inkTouchScrolls: boolean;
    colors: readonly InkColorChoice[];
    canUndo: boolean;
    canRedo: boolean;
    onSelectTool: (tool: 'pen' | 'highlighter' | 'eraser' | 'text') => void;
    onSelectColor: (color: string) => void;
    onSelectSize: (size: 'thin' | 'medium' | 'thick') => void;
    onSelectFontFamily?: (family: TextNoteFontFamily) => void;
    onChangeFontSizePt?: (sizePt: number) => void;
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
    textFontFamily = 'sans',
    textFontSizePt = 12,
    inkTouchScrolls,
    colors,
    canUndo,
    canRedo,
    onSelectTool,
    onSelectColor,
    onSelectSize,
    onSelectFontFamily,
    onChangeFontSizePt,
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
      <Icon name="pen" size={13} />
      <span>{tr(lang, 'inkPenTool')}</span>
    </button>
    <button
      type="button"
      class:active={inkTool === 'highlighter'}
      onclick={() => onSelectTool('highlighter')}
    >
      <Icon name="highlighter" size={13} />
      <span>{tr(lang, 'inkHighlighterTool')}</span>
    </button>
    <button
      type="button"
      class:active={inkTool === 'text'}
      title={tr(lang, 'inkTextNoteHint')}
      onclick={() => onSelectTool('text')}
    >
      <Icon name="type" size={13} />
      <span>{tr(lang, 'inkTextNoteTool')}</span>
    </button>
    <button
      type="button"
      class:active={inkTool === 'eraser'}
      onclick={() => onSelectTool('eraser')}
    >
      <Icon name="eraser" size={13} />
      <span>{tr(lang, 'inkEraserTool')}</span>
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
    <div class="ink-seg">
      <button
        type="button"
        class:active={textFontFamily === 'sans'}
        onclick={() => onSelectFontFamily?.('sans')}
      >
        {tr(lang, 'fontSans')}
      </button>
      <button
        type="button"
        class:active={textFontFamily === 'serif'}
        style="font-family: Georgia, 'Times New Roman', serif;"
        onclick={() => onSelectFontFamily?.('serif')}
      >
        {tr(lang, 'fontSerif')}
      </button>
      <button
        type="button"
        class:active={textFontFamily === 'mono'}
        style="font-family: ui-monospace, SFMono-Regular, Menlo, monospace;"
        onclick={() => onSelectFontFamily?.('mono')}
      >
        {tr(lang, 'fontMono')}
      </button>
      <button
        type="button"
        class:active={textFontFamily === 'hand'}
        style="font-style: italic;"
        onclick={() => onSelectFontFamily?.('hand')}
      >
        {tr(lang, 'fontHand')}
      </button>
    </div>

    <span class="ink-sep"></span>
    <div class="ink-seg ink-fontsize-group">
      <button
        type="button"
        title={lang === 'en' ? 'Smaller text' : 'Riduci testo'}
        onclick={() => onChangeFontSizePt?.(Math.max(8, Math.round(textFontSizePt - 1)))}
      >
        A−
      </button>
      <select
        class="ink-fontsize-select"
        aria-label={lang === 'en' ? 'Font size' : 'Dimensione testo'}
        value={textFontSizePt}
        onchange={(e) =>
          onChangeFontSizePt?.(Number((e.currentTarget as HTMLSelectElement).value) || 12)}
      >
        {#if !(TEXT_FONT_SIZES as readonly number[]).includes(textFontSizePt)}
          <option value={textFontSizePt}>{textFontSizePt} pt</option>
        {/if}
        {#each TEXT_FONT_SIZES as sz}
          <option value={sz}>{sz} pt</option>
        {/each}
      </select>
      <button
        type="button"
        title={lang === 'en' ? 'Larger text' : 'Ingrandisci testo'}
        onclick={() => onChangeFontSizePt?.(Math.min(36, Math.round(textFontSizePt + 1)))}
      >
        A+
      </button>
    </div>
  {/if}

  <span class="ink-sep"></span>
  <button
    type="button"
    class="ink-mini-btn"
    disabled={!canUndo}
    title={tr(lang, 'inkUndoTip')}
    aria-label={tr(lang, 'inkUndoTip')}
    onclick={onUndo}
  >
    <Icon name="undo" size={13} />
  </button>
  <button
    type="button"
    class="ink-mini-btn"
    disabled={!canRedo}
    title={tr(lang, 'inkRedoTip')}
    aria-label={tr(lang, 'inkRedoTip')}
    onclick={onRedo}
  >
    <Icon name="redo" size={13} />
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
    background: var(--surface-elevated);
    border: 1px solid var(--accent-border);
    box-shadow: var(--shadow-md);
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
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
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
    background: var(--accent-solid);
    color: var(--accent-fg);
    border-color: transparent;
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
  .ink-fontsize-group {
    align-items: center;
  }
  .ink-fontsize-select {
    height: 22px;
    padding: 0 4px;
    font-size: 11px;
    font-weight: 600;
    border: 1px solid var(--border);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text);
  }
</style>
