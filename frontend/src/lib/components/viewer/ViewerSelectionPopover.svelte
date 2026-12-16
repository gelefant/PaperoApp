<script lang="ts">
  import { tr, type Lang } from '../../i18n';
  import type { LlmProvider } from '../../types';
  import type { SelectionPopoverState } from './viewerTypes';

  interface Props {
    lang: Lang;
    popover: SelectionPopoverState;
    llmProvider: LlmProvider;
    onHighlight: (color: 'yellow' | 'green' | 'blue' | 'pink') => void;
    onStartNote: () => void;
    onSaveNote: (color: 'yellow' | 'green' | 'blue' | 'pink', noteMarkdown: string) => void;
    onCancel: () => void;
    onAskSelection: () => void;
  }

  let {
    lang,
    popover = $bindable(),
    llmProvider,
    onHighlight,
    onStartNote,
    onSaveNote,
    onCancel,
    onAskSelection,
  }: Props = $props();
</script>

<div
  class="selection-popover"
  style="left: {popover.x}px; top: {popover.y}px;"
  role="toolbar"
  aria-label={lang === 'en' ? 'Text selection actions' : 'Azioni selezione testo'}
>
  {#if !popover.addingNote}
    <button
      type="button"
      class="sel-dot dot-yellow"
      title={lang === 'en' ? 'Highlight yellow' : 'Evidenzia giallo'}
      onclick={() => onHighlight('yellow')}
    ></button>
    <button
      type="button"
      class="sel-dot dot-green"
      title={lang === 'en' ? 'Highlight green' : 'Evidenzia verde'}
      onclick={() => onHighlight('green')}
    ></button>
    <button
      type="button"
      class="sel-dot dot-blue"
      title={lang === 'en' ? 'Highlight blue' : 'Evidenzia blu'}
      onclick={() => onHighlight('blue')}
    ></button>
    <button
      type="button"
      class="sel-dot dot-pink"
      title={lang === 'en' ? 'Highlight pink' : 'Evidenzia rosa'}
      onclick={() => onHighlight('pink')}
    ></button>
    <span class="sel-sep"></span>
    <button type="button" class="sel-action" onclick={onStartNote}>
      {tr(lang, 'kindNote')}
    </button>
    {#if llmProvider !== 'disabled'}
      <button type="button" class="sel-action accent" onclick={onAskSelection}>
        {tr(lang, 'askSendBtn')}
      </button>
    {/if}
  {:else}
    <div class="sel-note-box">
      <textarea
        rows="2"
        placeholder={lang === 'en' ? 'Note (Markdown / LaTeX $...$)…' : 'Nota (Markdown / LaTeX $...$)…'}
        bind:value={popover.noteDraft}
      ></textarea>
      <div class="sel-note-actions">
        <button type="button" class="sel-action" onclick={onCancel}>
          {tr(lang, 'cancel')}
        </button>
        <button
          type="button"
          class="sel-action accent"
          onclick={() => onSaveNote(popover.noteColor, popover.noteDraft)}
        >
          {lang === 'en' ? 'Save note' : 'Salva nota'}
        </button>
      </div>
    </div>
  {/if}
</div>

<style>
  .selection-popover {
    position: absolute;
    z-index: 28;
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 5px 8px;
    border-radius: 8px;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
  }
  .sel-dot {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 1.5px solid rgba(0, 0, 0, 0.15);
    padding: 0;
    cursor: pointer;
  }
  .dot-yellow {
    background: #facc15;
  }
  .dot-green {
    background: #4ade80;
  }
  .dot-blue {
    background: #60a5fa;
  }
  .dot-pink {
    background: #f472b6;
  }
  .sel-sep {
    width: 1px;
    height: 16px;
    background: var(--border);
  }
  .sel-action {
    font-size: 11.5px;
    padding: 2px 7px;
    border-radius: 5px;
    font-weight: 600;
  }
  .sel-action.accent {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .sel-note-box {
    display: flex;
    flex-direction: column;
    gap: 5px;
    width: 230px;
  }
  .sel-note-box textarea {
    width: 100%;
    font-size: 11.5px;
    padding: 5px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    box-sizing: border-box;
    font-family: inherit;
  }
  .sel-note-actions {
    display: flex;
    justify-content: flex-end;
    gap: 5px;
  }
</style>
