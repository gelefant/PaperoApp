<script lang="ts">
  import { tr, type Lang } from '../i18n';
  import { foldMathDiacritics } from '../inDocSearch';
  import type { FileStatementItem, NormalizedRect } from '../types';

  interface Props {
    lang?: Lang;
    statements: FileStatementItem[];
    loading?: boolean;
    onJump: (pageOrd: number, rects: NormalizedRect[]) => void;
  }

  let { lang = 'it', statements, loading = false, onJump }: Props = $props();

  type KindFilter = 'all' | 'result' | 'definition' | 'remark' | 'example' | 'conjecture';

  let filterText = $state('');
  let kindFilter = $state<KindFilter>('all');

  function bucketOf(kind: string): Exclude<KindFilter, 'all'> {
    const k = kind.toLowerCase();
    if (k === 'definition' || k === 'notation') return 'definition';
    if (k === 'remark' || k === 'note') return 'remark';
    if (k === 'example' || k === 'exercise') return 'example';
    if (k === 'conjecture' || k === 'question' || k === 'problem') return 'conjecture';
    return 'result'; // theorem, lemma, proposition, corollary, claim, fact, axiom
  }

  const counts = $derived.by(() => {
    const c = { all: statements.length, result: 0, definition: 0, remark: 0, example: 0, conjecture: 0 };
    for (const s of statements) c[bucketOf(s.statement_kind)]++;
    return c;
  });

  const filtered = $derived.by(() => {
    const q = foldMathDiacritics(filterText).trim();
    return statements.filter((s) => {
      if (kindFilter !== 'all' && bucketOf(s.statement_kind) !== kindFilter) return false;
      if (!q) return true;
      const hay = foldMathDiacritics(
        `${s.statement_label} ${s.statement_kind} ${s.snippet} p.${s.page_ord} ${s.printed_label ?? ''}`
      );
      return hay.includes(q);
    });
  });

  function badgeClass(kind: string): string {
    const b = bucketOf(kind);
    if (b === 'definition') return 'st-def';
    if (b === 'remark') return 'st-rem';
    if (b === 'example') return 'st-ex';
    if (b === 'conjecture') return 'st-conj';
    return 'st-res';
  }
</script>

<div class="stmt-pane">
  {#if statements.length > 0}
    <div class="stmt-head">
      <input
        type="search"
        class="stmt-filter"
        placeholder={tr(lang, 'statementsFilterPlaceholder')}
        bind:value={filterText}
      />
      <div class="stmt-pills">
        <button
          type="button"
          class="st-pill"
          class:active={kindFilter === 'all'}
          onclick={() => (kindFilter = 'all')}
        >
          {lang === 'en' ? 'All' : 'Tutti'} ({counts.all})
        </button>
        {#if counts.result > 0}
          <button
            type="button"
            class="st-pill"
            class:active={kindFilter === 'result'}
            onclick={() => (kindFilter = 'result')}
          >
            {lang === 'en' ? 'Thm/Lem' : 'Teor/Lem'} ({counts.result})
          </button>
        {/if}
        {#if counts.definition > 0}
          <button
            type="button"
            class="st-pill"
            class:active={kindFilter === 'definition'}
            onclick={() => (kindFilter = 'definition')}
          >
            Def ({counts.definition})
          </button>
        {/if}
        {#if counts.remark > 0}
          <button
            type="button"
            class="st-pill"
            class:active={kindFilter === 'remark'}
            onclick={() => (kindFilter = 'remark')}
          >
            {lang === 'en' ? 'Rem' : 'Oss'} ({counts.remark})
          </button>
        {/if}
        {#if counts.example > 0}
          <button
            type="button"
            class="st-pill"
            class:active={kindFilter === 'example'}
            onclick={() => (kindFilter = 'example')}
          >
            {lang === 'en' ? 'Ex' : 'Es'} ({counts.example})
          </button>
        {/if}
        {#if counts.conjecture > 0}
          <button
            type="button"
            class="st-pill"
            class:active={kindFilter === 'conjecture'}
            onclick={() => (kindFilter = 'conjecture')}
          >
            {lang === 'en' ? 'Conj' : 'Cong'} ({counts.conjecture})
          </button>
        {/if}
      </div>
    </div>
  {/if}

  {#if loading}
    <div class="stmt-empty">{tr(lang, 'loadingDocumentMsg')}</div>
  {:else if filtered.length === 0}
    <div class="stmt-empty">
      {statements.length === 0
        ? tr(lang, 'noStatementsMsg')
        : tr(lang, 'noMatchingStatementsMsg')}
    </div>
  {:else}
    <div class="stmt-list">
      {#each filtered as st, idx (`${st.passage_id}-${idx}`)}
        <button
          type="button"
          class="stmt-card"
          onclick={() => onJump(st.page_ord, st.bboxes)}
        >
          <div class="stmt-card-top">
            <span class={`stmt-label ${badgeClass(st.statement_kind)}`}>{st.statement_label}</span>
            <span class="stmt-pg">
              p. {st.printed_label ? `${st.printed_label}` : st.page_ord}
            </span>
          </div>
          <div class="stmt-snip">{st.snippet}</div>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .stmt-pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
  }
  .stmt-head {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--border);
  }
  .stmt-filter {
    width: 100%;
    padding: 4px 7px;
    font-size: 11.5px;
    border: 1px solid var(--border);
    border-radius: 5px;
    background: var(--bg);
    color: var(--text);
    box-sizing: border-box;
  }
  .stmt-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .st-pill {
    font-size: 10px;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text-muted);
    cursor: pointer;
  }
  .st-pill.active {
    background: var(--accent-solid);
    color: var(--accent-fg);
    border-color: transparent;
  }
  .stmt-empty {
    padding: 16px 10px;
    font-size: 12px;
    color: var(--text-muted);
    text-align: center;
    line-height: 1.45;
  }
  .stmt-list {
    flex: 1;
    overflow-y: auto;
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .stmt-card {
    text-align: left;
    border: 1px solid var(--border);
    background: var(--bg);
    border-radius: 6px;
    padding: 6px 8px;
    cursor: pointer;
    color: var(--text);
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .stmt-card:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .stmt-card-top {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 6px;
  }
  .stmt-label {
    font-size: 11.5px;
    font-weight: 700;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stmt-label.st-res {
    color: var(--accent);
  }
  .stmt-label.st-def {
    color: var(--success);
  }
  .stmt-label.st-rem {
    color: var(--warn);
  }
  .stmt-label.st-ex {
    color: var(--violet);
  }
  .stmt-label.st-conj {
    color: var(--danger);
  }
  .stmt-pg {
    font-size: 10.5px;
    color: var(--text-muted);
    flex-shrink: 0;
  }
  .stmt-snip {
    font-size: 11px;
    color: var(--text-muted);
    line-height: 1.38;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
</style>
