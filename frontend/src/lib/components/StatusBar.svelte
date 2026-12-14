<script lang="ts">
  import Icon from './Icon.svelte';
  import type { Lang } from '../i18n';
  import type { EmbedProgressStatus } from '../types';

  export interface BackgroundProgress {
    label: string;
    current?: number;
    total?: number;
  }

  interface Props {
    lang?: Lang;
    visibleDocsCount: number;
    totalDocsCount: number;
    rootsCount: number;
    offlineMode?: boolean;
    scanning: boolean;
    scanPaused?: boolean;
    scanProgressText?: string;
    fetchingBulkMeta?: boolean;
    bulkMetaProgress?: BackgroundProgress | null;
    ocrProgress?: BackgroundProgress | null;
    embedProgress?: EmbedProgressStatus | null;
    onControlRescan?: (action: 'pause' | 'resume' | 'cancel') => void;
    onToggleScanPaused?: () => void;
    onCancelBulkMetadata?: () => void;
    onToggleEmbedPaused?: (paused: boolean) => void;
    onOpenCatalogGraph?: () => void;
  }

  let {
    lang = 'it',
    visibleDocsCount,
    totalDocsCount,
    rootsCount,
    offlineMode = false,
    scanning,
    scanPaused = false,
    scanProgressText = '',
    fetchingBulkMeta = false,
    bulkMetaProgress = null,
    ocrProgress = null,
    embedProgress = null,
    onControlRescan,
    onToggleScanPaused,
    onCancelBulkMetadata,
    onToggleEmbedPaused,
    onOpenCatalogGraph,
  }: Props = $props();

  const embedActive = $derived(
    Boolean(
      embedProgress &&
        embedProgress.profile_ready &&
        (embedProgress.pending_files > 0 || embedProgress.running)
    )
  );

  const embedPct = $derived(
    embedProgress && embedProgress.total_files > 0
      ? Math.min(100, Math.round((embedProgress.embedded_files / embedProgress.total_files) * 100))
      : 0
  );

  const bulkPct = $derived(
    bulkMetaProgress && bulkMetaProgress.total && bulkMetaProgress.total > 0
      ? Math.min(100, Math.round(((bulkMetaProgress.current ?? 0) / bulkMetaProgress.total) * 100))
      : null
  );

  const ocrPct = $derived(
    ocrProgress && ocrProgress.total && ocrProgress.total > 0
      ? Math.min(100, Math.round(((ocrProgress.current ?? 0) / ocrProgress.total) * 100))
      : null
  );

  const hasBusyTask = $derived(scanning || fetchingBulkMeta || Boolean(ocrProgress));
</script>

<footer class="status-bar" aria-label={lang === 'en' ? 'Status bar' : 'Barra di stato'}>
  <div class="sb-left">
    {#if scanning}
      <div class="task-seg">
        <span class="pulse-dot" class:paused={scanPaused}></span>
        <span class="task-text" title={scanProgressText}>
          {scanProgressText || (lang === 'en' ? 'Scanning folders…' : 'Scansione cartelle…')}
        </span>
        <span class="mini-track indeterminate">
          <span class="mini-fill"></span>
        </span>
        {#if onToggleScanPaused}
          <button
            type="button"
            class="sb-ctrl"
            title={scanPaused
              ? lang === 'en'
                ? 'Resume scan'
                : 'Riprendi scansione'
              : lang === 'en'
                ? 'Pause scan'
                : 'Metti in pausa scansione'}
            aria-label={scanPaused ? 'Resume scan' : 'Pause scan'}
            onclick={onToggleScanPaused}
          >
            <Icon name={scanPaused ? 'play' : 'pause'} size={10} />
          </button>
        {/if}
        {#if onControlRescan}
          <button
            type="button"
            class="sb-ctrl danger"
            title={lang === 'en' ? 'Cancel scan' : 'Annulla scansione'}
            aria-label="Cancel scan"
            onclick={() => onControlRescan('cancel')}
          >
            <Icon name="stop" size={10} />
          </button>
        {/if}
      </div>
    {/if}

    {#if fetchingBulkMeta}
      <div class="task-seg">
        <span class="pulse-dot"></span>
        <span class="task-text" title={bulkMetaProgress?.label ?? ''}>
          {bulkMetaProgress?.label ||
            (lang === 'en' ? 'Fetching bibliographic metadata…' : 'Aggiornamento metadati…')}
        </span>
        <span class="mini-track" class:indeterminate={bulkPct === null}>
          <span class="mini-fill" style={bulkPct !== null ? `width:${bulkPct}%` : ''}></span>
        </span>
        {#if onCancelBulkMetadata}
          <button
            type="button"
            class="sb-ctrl danger"
            title={lang === 'en' ? 'Stop metadata scan' : 'Interrompi scansione metadati'}
            aria-label="Stop metadata scan"
            onclick={onCancelBulkMetadata}
          >
            <Icon name="stop" size={10} />
          </button>
        {/if}
      </div>
    {/if}

    {#if ocrProgress}
      <div class="task-seg">
        <span class="pulse-dot"></span>
        <span class="task-text" title={ocrProgress.label}>{ocrProgress.label}</span>
        <span class="mini-track" class:indeterminate={ocrPct === null}>
          <span class="mini-fill" style={ocrPct !== null ? `width:${ocrPct}%` : ''}></span>
        </span>
      </div>
    {/if}

    {#if embedActive && embedProgress}
      <div
        class="task-seg"
        class:paused-seg={embedProgress.paused}
        title={lang === 'en'
          ? `Background ML embedding (${embedProgress.profile}): ${embedProgress.embedded_files}/${embedProgress.total_files} files${embedProgress.paused ? ' (paused)' : ''}`
          : `Indicizzazione vettoriale ML (${embedProgress.profile}): ${embedProgress.embedded_files}/${embedProgress.total_files} file${embedProgress.paused ? ' (in pausa)' : ''}`}
      >
        <span class="pulse-dot" class:paused={embedProgress.paused}></span>
        <span class="task-text mono-num">
          ML {embedProgress.embedded_files}/{embedProgress.total_files}
        </span>
        <span class="mini-track">
          <span
            class="mini-fill"
            class:paused={embedProgress.paused}
            style={`width:${embedPct}%`}
          ></span>
        </span>
        {#if onToggleEmbedPaused}
          <button
            type="button"
            class="sb-ctrl"
            title={embedProgress.user_paused
              ? lang === 'en'
                ? 'Resume background ML embedding'
                : 'Riprendi indicizzazione ML'
              : lang === 'en'
                ? 'Pause background ML embedding'
                : 'Metti in pausa indicizzazione ML'}
            aria-label={embedProgress.user_paused ? 'Resume ML embedding' : 'Pause ML embedding'}
            onclick={() => onToggleEmbedPaused(!embedProgress.user_paused)}
          >
            <Icon name={embedProgress.user_paused ? 'play' : 'pause'} size={10} />
          </button>
        {/if}
      </div>
    {/if}

    {#if !hasBusyTask && !embedActive}
      <span class="idle-summary">
        {#if visibleDocsCount !== totalDocsCount}
          <strong>{visibleDocsCount}</strong> / {totalDocsCount}
        {:else}
          <strong>{totalDocsCount}</strong>
        {/if}
        {lang === 'en'
          ? totalDocsCount === 1
            ? 'document'
            : 'documents'
          : totalDocsCount === 1
            ? 'documento'
            : 'documenti'}
        · {rootsCount}
        {lang === 'en'
          ? rootsCount === 1
            ? 'folder'
            : 'folders'
          : rootsCount === 1
            ? 'cartella'
            : 'cartelle'}
      </span>
    {/if}
  </div>

  <div class="sb-right">
    {#if offlineMode}
      <span class="sb-pill warn">
        {lang === 'en' ? 'Offline mode' : 'Modalità offline'}
      </span>
    {/if}
    {#if onOpenCatalogGraph && totalDocsCount > 0}
      <button
        type="button"
        class="sb-link-btn"
        title={lang === 'en'
          ? 'Generate citation graph for the entire catalog'
          : 'Genera il grafo delle citazioni di tutto il catalogo'}
        onclick={onOpenCatalogGraph}
      >
        <Icon name="graph" size={12} />
        <span>{lang === 'en' ? 'Catalog Graph' : 'Grafo catalogo'}</span>
      </button>
    {/if}
  </div>
</footer>

<style>
  .status-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 25px;
    padding: 0 12px;
    background: var(--bg-panel);
    border-top: 1px solid var(--border);
    font-size: 11px;
    color: var(--text-muted);
    flex-shrink: 0;
    user-select: none;
  }

  .sb-left {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    flex: 1;
    overflow: hidden;
  }

  .sb-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .idle-summary {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
  }

  .idle-summary strong {
    color: var(--text);
    font-weight: 600;
  }

  .task-seg {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 520px;
  }

  .task-seg.paused-seg .task-text {
    color: var(--warn-text);
  }

  .pulse-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
    flex-shrink: 0;
    animation: sb-pulse 1.5s ease-in-out infinite;
  }

  .pulse-dot.paused {
    background: var(--warn);
    animation: none;
  }

  @keyframes sb-pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.3;
    }
  }

  .task-text {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text);
    font-weight: 500;
  }

  .mono-num {
    font-variant-numeric: tabular-nums;
  }

  .mini-track {
    position: relative;
    width: 68px;
    height: 4px;
    border-radius: 999px;
    background: var(--bg-muted);
    overflow: hidden;
    flex-shrink: 0;
  }

  .mini-fill {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
    transition: width 0.25s ease;
  }

  .mini-fill.paused {
    background: var(--warn);
  }

  .mini-track.indeterminate .mini-fill {
    width: 40%;
    animation: sb-slide 1.2s ease-in-out infinite;
  }

  @keyframes sb-slide {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(260%);
    }
  }

  .sb-ctrl {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg-muted);
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .sb-ctrl:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .sb-ctrl.danger:hover {
    border-color: var(--danger);
    color: var(--danger);
    background: var(--danger-soft);
  }

  .sb-pill.warn {
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--warn-soft);
    color: var(--warn-text);
    border: 1px solid var(--warn-border);
    font-size: 10px;
    font-weight: 600;
  }

  .sb-link-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 19px;
    padding: 0 7px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 500;
  }

  .sb-link-btn:hover {
    background: var(--accent-soft);
    color: var(--accent);
  }
</style>
