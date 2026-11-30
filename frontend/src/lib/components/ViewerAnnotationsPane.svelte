<script lang="ts">
  import { tr, type Lang } from '../i18n';
  import { foldMathDiacritics } from '../inDocSearch';
  import type { FileAnnotation, NormalizedRect } from '../types';
  import MathMarkdown from './MathMarkdown.svelte';

  interface Props {
    lang?: Lang;
    currentPage?: number;
    format?: string;
    annotations: FileAnnotation[];
    onJump: (pageOrd: number, rects: NormalizedRect[]) => void;
    onCreatePageNote?: (pageOrd: number, noteMarkdown: string, color: string) => Promise<void>;
    onUpdateNote: (
      id: number,
      noteMarkdown: string,
      color?: string,
      inkTranscript?: string | null
    ) => Promise<void>;
    onRetranscribeInk?: (id: number) => Promise<void>;
    onDelete: (id: number) => Promise<void>;
    onExportMarkdown: () => Promise<void>;
    onExportAnnotatedPdf?: () => Promise<void>;
  }

  let {
    lang = 'it',
    currentPage = 1,
    format = 'pdf',
    annotations,
    onJump,
    onCreatePageNote,
    onUpdateNote,
    onRetranscribeInk,
    onDelete,
    onExportMarkdown,
    onExportAnnotatedPdf,
  }: Props = $props();

  let filterText = $state('');
  let editingId = $state<number | null>(null);
  let draftNote = $state('');
  let draftTranscript = $state('');
  let draftColor = $state('yellow');
  let exporting = $state(false);
  let exportingPdf = $state(false);
  let ocrBusyId = $state<number | null>(null);
  let creatingNote = $state(false);
  let newNoteDraft = $state('');
  let newNoteColor = $state('blue');
  let savingNew = $state(false);

  $effect(() => {
    if (annotations.length === 0 && filterText) {
      filterText = '';
    }
  });

  const filtered = $derived.by(() => {
    const q = foldMathDiacritics(filterText).trim();
    if (!q) return annotations;
    return annotations.filter((a) => {
      const hay = foldMathDiacritics(
        `${a.quoted_text} ${a.note_markdown} ${a.ink_transcript ?? ''} ${a.context_text ?? ''} ${a.kind} p.${a.page_ord}`
      );
      return hay.includes(q);
    });
  });

  function startEdit(a: FileAnnotation) {
    creatingNote = false;
    editingId = a.id;
    draftNote = a.note_markdown;
    draftTranscript = a.ink_transcript ?? '';
    draftColor = a.color;
  }

  async function saveEdit(a: FileAnnotation) {
    await onUpdateNote(
      a.id,
      draftNote,
      draftColor,
      a.kind === 'ink' ? draftTranscript : undefined
    );
    editingId = null;
  }

  async function saveNewNote() {
    if (!onCreatePageNote || savingNew || !newNoteDraft.trim()) return;
    savingNew = true;
    try {
      await onCreatePageNote(currentPage, newNoteDraft.trim(), newNoteColor);
      newNoteDraft = '';
      creatingNote = false;
    } finally {
      savingNew = false;
    }
  }

  async function triggerExport() {
    exporting = true;
    try {
      await onExportMarkdown();
    } finally {
      exporting = false;
    }
  }

  async function triggerExportPdf() {
    if (!onExportAnnotatedPdf || exportingPdf) return;
    exportingPdf = true;
    try {
      await onExportAnnotatedPdf();
    } finally {
      exportingPdf = false;
    }
  }

  async function triggerRetranscribe(id: number) {
    if (!onRetranscribeInk || ocrBusyId !== null) return;
    ocrBusyId = id;
    try {
      await onRetranscribeInk(id);
    } finally {
      ocrBusyId = null;
    }
  }

  function kindLabel(kind: string): string {
    if (kind === 'bookmark') return tr(lang, 'kindBookmark');
    if (kind === 'note') return tr(lang, 'kindNote');
    if (kind === 'snip') return tr(lang, 'kindSnip');
    if (kind === 'ink') return tr(lang, 'kindInk');
    return tr(lang, 'kindHighlight');
  }
</script>

<div class="ann-pane">
  <div class="ann-head">
    {#if onCreatePageNote}
      <button
        type="button"
        class="add-note-btn"
        class:active={creatingNote}
        title={tr(lang, 'addTypedNoteTip')}
        onclick={() => {
          editingId = null;
          creatingNote = !creatingNote;
        }}
      >
        {tr(lang, 'addTypedNoteBtn')}
      </button>
    {/if}
    {#if annotations.length > 0}
      <input
        type="search"
        class="ann-filter"
        placeholder={tr(lang, 'filterNotesPlaceholder')}
        bind:value={filterText}
      />
      <button
        type="button"
        class="exp-btn"
        disabled={exporting}
        title={tr(lang, 'exportNotesMdTip')}
        onclick={triggerExport}
      >
        .md
      </button>
      {#if format === 'pdf' && onExportAnnotatedPdf}
        <button
          type="button"
          class="exp-btn"
          disabled={exportingPdf}
          title={tr(lang, 'exportAnnotatedPdfTip')}
          onclick={triggerExportPdf}
        >
          {exportingPdf ? '…' : tr(lang, 'exportAnnotatedPdfBtn')}
        </button>
      {/if}
    {/if}
  </div>

  {#if creatingNote && onCreatePageNote}
    <div class="ann-card color-{newNoteColor} new-note-box">
      <div class="ann-card-head">
        <span class="ann-kind">{tr(lang, 'typedNoteComposerTitle')} · p. {currentPage}</span>
      </div>
      <div class="ann-editor">
        <textarea
          rows="3"
          placeholder={tr(lang, 'snipNotePlaceholder')}
          bind:value={newNoteDraft}
          onkeydown={(e) => {
            if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
              e.preventDefault();
              void saveNewNote();
            } else if (e.key === 'Escape') {
              creatingNote = false;
            }
          }}
        ></textarea>
        {#if newNoteDraft.includes('$') || newNoteDraft.includes('\\')}
          <div class="ann-live-preview">
            <MathMarkdown text={newNoteDraft} compact={true} />
          </div>
        {/if}
        <div class="ann-edit-bar">
          <div class="color-dots">
            {#each ['blue', 'yellow', 'green', 'pink', 'red', 'ink'] as c}
              <button
                type="button"
                class="cdot dot-{c}"
                class:selected={newNoteColor === c}
                aria-label={c}
                onclick={() => (newNoteColor = c)}
              ></button>
            {/each}
          </div>
          <div class="edit-btns">
            <button type="button" class="mini" onclick={() => (creatingNote = false)}>
              {tr(lang, 'cancel')}
            </button>
            <button
              type="button"
              class="mini primary"
              disabled={savingNew || !newNoteDraft.trim()}
              onclick={() => void saveNewNote()}
            >
              {tr(lang, 'save')}
            </button>
          </div>
        </div>
      </div>
    </div>
  {/if}

  {#if filtered.length === 0}
    <div class="ann-empty">
      {annotations.length === 0
        ? tr(lang, 'emptyAnnotationsMsg')
        : tr(lang, 'noMatchingAnnotationsMsg')}
    </div>
  {:else}
    <div class="ann-list">
      {#each filtered as a (a.id)}
        <div class="ann-card color-{a.color}">
          <div class="ann-card-head">
            <button
              type="button"
              class="ann-jump-btn"
              onclick={() => onJump(a.page_ord, a.rects)}
            >
              <span class="ann-kind">{kindLabel(a.kind)}</span>
              <span class="ann-pg">p. {a.page_ord}</span>
            </button>
            <div class="ann-card-actions">
              {#if a.kind === 'ink' && onRetranscribeInk}
                <button
                  type="button"
                  class="tiny-act"
                  disabled={ocrBusyId === a.id}
                  title={tr(lang, 'rerunInkOcrTip')}
                  onclick={() => void triggerRetranscribe(a.id)}
                >
                  {ocrBusyId === a.id ? '…' : '↻'}
                </button>
              {/if}
              <button
                type="button"
                class="tiny-act"
                title={lang === 'en' ? 'Edit note' : 'Modifica nota'}
                onclick={() => startEdit(a)}
              >
                ✎
              </button>
              <button
                type="button"
                class="tiny-act danger"
                title={lang === 'en' ? 'Delete' : 'Elimina'}
                onclick={() => onDelete(a.id)}
              >
                ×
              </button>
            </div>
          </div>

          {#if a.image_data_url}
            <button
              type="button"
              class="ann-snip-thumb-btn"
              onclick={() => onJump(a.page_ord, a.rects)}
            >
              <img
                src={a.image_data_url}
                alt={a.kind === 'ink' ? `Nota a mano p. ${a.page_ord}` : `Snip p. ${a.page_ord}`}
                class="ann-snip-thumb"
              />
            </button>
          {/if}

          {#if a.quoted_text}
            <button
              type="button"
              class="ann-quote"
              onclick={() => onJump(a.page_ord, a.rects)}
            >
              “{a.quoted_text.slice(0, 180)}{a.quoted_text.length > 180 ? '…' : ''}”
            </button>
          {/if}

          {#if editingId === a.id}
            <div class="ann-editor">
              {#if a.kind === 'ink'}
                <label class="ann-edit-lbl">
                  <span>{tr(lang, 'inkTranscriptLabel')}</span>
                  <input
                    type="text"
                    class="ann-transcript-input"
                    placeholder={tr(lang, 'inkTranscriptPlaceholder')}
                    bind:value={draftTranscript}
                  />
                </label>
              {/if}
              <textarea
                rows="3"
                placeholder={tr(lang, 'snipNotePlaceholder')}
                bind:value={draftNote}
                onkeydown={(e) => {
                  if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
                    e.preventDefault();
                    void saveEdit(a);
                  } else if (e.key === 'Escape') {
                    editingId = null;
                  }
                }}
              ></textarea>
              <div class="ann-edit-bar">
                <div class="color-dots">
                  {#each a.kind === 'ink' || a.kind === 'note' ? ['ink', 'red', 'blue', 'green', 'pink', 'yellow'] : ['yellow', 'green', 'blue', 'pink'] as c}
                    <button
                      type="button"
                      class="cdot dot-{c}"
                      class:selected={draftColor === c}
                      aria-label={c}
                      onclick={() => (draftColor = c)}
                    ></button>
                  {/each}
                </div>
                <div class="edit-btns">
                  <button type="button" class="mini" onclick={() => (editingId = null)}>
                    {tr(lang, 'cancel')}
                  </button>
                  <button type="button" class="mini primary" onclick={() => saveEdit(a)}>
                    {tr(lang, 'save')}
                  </button>
                </div>
              </div>
            </div>
          {:else}
            {#if a.ink_transcript?.trim()}
              <div class="ann-transcript">
                <span class="ann-meta-tag">OCR</span>
                <span>{a.ink_transcript.trim()}</span>
              </div>
            {/if}
            {#if a.note_markdown}
              <div class="ann-note">
                <MathMarkdown text={a.note_markdown} compact={true} />
              </div>
            {/if}
            {#if a.context_text?.trim() && !a.quoted_text}
              <button
                type="button"
                class="ann-context"
                onclick={() => onJump(a.page_ord, a.rects)}
              >
                {tr(lang, 'inkContextLabel')}: {a.context_text.slice(0, 140)}{a.context_text.length > 140 ? '…' : ''}
              </button>
            {/if}
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .ann-pane {
    display: flex;
    flex-direction: column;
    gap: 6px;
    height: 100%;
  }
  .ann-head {
    display: flex;
    gap: 4px;
    align-items: center;
  }
  .add-note-btn {
    padding: 3px 7px;
    font-size: 11px;
    font-weight: 600;
    border-radius: 5px;
    border: 1px solid var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
    cursor: pointer;
    flex-shrink: 0;
  }
  .add-note-btn.active {
    background: var(--accent);
    color: #ffffff;
  }
  .ann-filter {
    flex: 1;
    min-width: 0;
    font-size: 11.5px;
    padding: 3px 6px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
  }
  .exp-btn {
    padding: 3px 7px;
    font-size: 11px;
    font-weight: 600;
    border-radius: 5px;
    flex-shrink: 0;
  }
  .new-note-box {
    border-color: var(--accent);
  }
  .ann-live-preview {
    padding: 4px 6px;
    border-radius: 4px;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    font-size: 11.5px;
  }
  .ann-empty {
    padding: 10px 4px;
    font-size: 11.5px;
    color: var(--text-muted);
    line-height: 1.45;
  }
  .ann-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ann-card {
    border: 1px solid var(--border);
    border-left-width: 3px;
    border-radius: 6px;
    padding: 6px 7px;
    background: var(--bg);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .ann-card.color-yellow {
    border-left-color: #eab308;
  }
  .ann-card.color-green {
    border-left-color: #22c55e;
  }
  .ann-card.color-blue {
    border-left-color: #3b82f6;
  }
  .ann-card.color-pink {
    border-left-color: #ec4899;
  }
  .ann-card.color-ink {
    border-left-color: #475569;
  }
  .ann-card.color-red {
    border-left-color: #dc2626;
  }
  .ann-card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
  }
  .ann-jump-btn {
    border: none;
    background: transparent;
    padding: 0;
    display: flex;
    align-items: center;
    gap: 5px;
    cursor: pointer;
    color: var(--text);
  }
  .ann-kind {
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  .ann-pg {
    font-size: 11px;
    font-weight: 700;
    color: var(--accent);
  }
  .ann-card-actions {
    display: flex;
    gap: 2px;
  }
  .tiny-act {
    border: none;
    background: transparent;
    color: var(--text-muted);
    font-size: 12px;
    padding: 0 4px;
    cursor: pointer;
  }
  .tiny-act:hover {
    color: var(--text);
  }
  .tiny-act.danger:hover {
    color: var(--danger);
  }
  .ann-snip-thumb-btn {
    border: 1px solid var(--border);
    border-radius: 4px;
    background: #ffffff;
    padding: 3px;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    max-height: 110px;
    overflow: hidden;
  }
  .ann-snip-thumb {
    max-width: 100%;
    max-height: 100px;
    object-fit: contain;
    display: block;
  }
  .ann-quote {
    border: none;
    background: transparent;
    text-align: left;
    padding: 0;
    font-size: 11px;
    font-style: italic;
    color: var(--text-muted);
    line-height: 1.35;
    cursor: pointer;
  }
  .ann-transcript {
    font-size: 11.5px;
    color: var(--text);
    line-height: 1.38;
    display: flex;
    align-items: baseline;
    gap: 5px;
  }
  .ann-meta-tag {
    font-size: 9px;
    font-weight: 700;
    padding: 0 4px;
    border-radius: 3px;
    background: var(--accent-soft);
    color: var(--accent);
    flex-shrink: 0;
  }
  .ann-context {
    border: none;
    background: transparent;
    text-align: left;
    padding: 0;
    font-size: 10.5px;
    color: var(--text-muted);
    line-height: 1.32;
    cursor: pointer;
  }
  .ann-note {
    padding-top: 2px;
  }
  .ann-editor {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .ann-edit-lbl {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 10.5px;
    color: var(--text-muted);
  }
  .ann-transcript-input {
    width: 100%;
    font-size: 11.5px;
    padding: 4px 5px;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    box-sizing: border-box;
  }
  .ann-editor textarea {
    width: 100%;
    font-size: 11.5px;
    padding: 5px;
    border-radius: 4px;
    border: 1px solid var(--accent);
    background: var(--bg-panel);
    color: var(--text);
    box-sizing: border-box;
    font-family: inherit;
  }
  .ann-edit-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
  }
  .color-dots {
    display: flex;
    gap: 4px;
  }
  .cdot {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 1.5px solid transparent;
    padding: 0;
    cursor: pointer;
  }
  .cdot.selected {
    border-color: var(--text);
  }
  .dot-ink {
    background: #1e293b;
  }
  .dot-red {
    background: #dc2626;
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
  .edit-btns {
    display: flex;
    gap: 4px;
  }
  .mini {
    font-size: 10.5px;
    padding: 2px 6px;
    border-radius: 4px;
  }
</style>
