<script lang="ts">
  import { tr, type Lang } from '../i18n';
  import type { CitationLinkItem, LlmProvider, ViewerTab } from '../types';
  import type { FocusedViewerPane, SavedReadingSession } from '../viewerTabsState.svelte';
  import UnifiedViewer from './UnifiedViewer.svelte';
  import Icon from './Icon.svelte';

  interface Props {
    lang?: Lang;
    tabs: ViewerTab[];
    activeTabId: string | null;
    splitTabId?: string | null;
    focusedPane?: FocusedViewerPane;
    zenMode?: boolean;
    llmProvider?: LlmProvider;
    savedSessions?: SavedReadingSession[];
    onSelectTab: (tabId: string) => void;
    onCloseTab: (tabId: string) => void;
    onSetSplitTab?: (tabId: string | null) => void;
    onDuplicateTabToSplit?: (tabId?: string) => void;
    onFocusPane?: (pane: FocusedViewerPane) => void;
    onToggleZen?: () => void;
    onSelectMatchIndex: (tabId: string, idx: number) => void;
    onTabPageChange?: (tabId: string, pageOrd: number) => void;
    onSaveSession?: (name: string) => void;
    onLoadSession?: (sessionId: string) => void;
    onOverwriteSession?: (sessionId: string) => void;
    onRenameSession?: (sessionId: string, name: string) => void;
    onDeleteSession?: (sessionId: string) => void;
    onOpenExternal: (fileId: number, pageOrd: number) => void;
    onOpenLibraryDoc?: (doc: CitationLinkItem, inSplit: boolean) => void;
    onConsentAccepted?: (provider: LlmProvider) => void;
    onAnnotationsChanged?: () => void;
    onStatusMessage?: (msg: string) => void;
  }

  let {
    lang = 'it',
    tabs,
    activeTabId,
    splitTabId = null,
    focusedPane = 'primary',
    zenMode = false,
    llmProvider = 'disabled',
    savedSessions = [],
    onSelectTab,
    onCloseTab,
    onSetSplitTab,
    onDuplicateTabToSplit,
    onFocusPane,
    onToggleZen,
    onSelectMatchIndex,
    onTabPageChange,
    onSaveSession,
    onLoadSession,
    onOverwriteSession,
    onRenameSession,
    onDeleteSession,
    onOpenExternal,
    onOpenLibraryDoc,
    onConsentAccepted,
    onAnnotationsChanged,
    onStatusMessage,
  }: Props = $props();

  const activeTab = $derived(tabs.find((t) => t.tabId === activeTabId) ?? null);
  const effectiveSplitTab = $derived(
    splitTabId && splitTabId !== activeTabId
      ? (tabs.find((t) => t.tabId === splitTabId) ?? null)
      : null
  );

  let sessionsOpen = $state(false);
  let newSessionName = $state('');
  let renamingId = $state<string | null>(null);
  let renamingName = $state('');

  function toggleSplitMode() {
    if (effectiveSplitTab) {
      onSetSplitTab?.(null);
      return;
    }
    const other = tabs.find((t) => t.tabId !== activeTabId);
    if (other && onSetSplitTab) {
      onSetSplitTab(other.tabId);
      return;
    }
    if (activeTabId && onDuplicateTabToSplit) {
      onDuplicateTabToSplit(activeTabId);
    }
  }

  function submitNewSession(e: Event) {
    e.preventDefault();
    const trimmed = newSessionName.trim();
    if (!trimmed || !onSaveSession) return;
    onSaveSession(trimmed);
    newSessionName = '';
  }

  function submitRenameSession(e: Event, id: string) {
    e.preventDefault();
    const trimmed = renamingName.trim();
    if (trimmed && onRenameSession) {
      onRenameSession(id, trimmed);
    }
    renamingId = null;
  }

  function closeSessionsPopover() {
    if (sessionsOpen) {
      sessionsOpen = false;
      renamingId = null;
    }
  }
</script>

<svelte:window
  onclick={closeSessionsPopover}
  onkeydown={(e) => {
    if (e.key === 'Escape') closeSessionsPopover();
  }}
/>

<div class="tabs-wrapper">
  {#if tabs.length === 0}
    <div class="empty-viewer">
      <div class="empty-viewer-inner">
        <p class="empty-hint-text">{tr(lang, 'emptyViewerHint')}</p>
        {#if savedSessions.length > 0 && onLoadSession}
          <div class="empty-sessions-box">
            <span class="empty-sessions-label">
              <Icon name="layers" size={13} />
              <span>{lang === 'en' ? 'Saved reading sessions' : 'Sessioni di lavoro salvate'}</span>
            </span>
            <div class="empty-sessions-chips">
              {#each savedSessions as sess (sess.id)}
                <button
                  type="button"
                  class="session-chip"
                  title={sess.tabs.map((t) => t.title).join(' · ')}
                  onclick={() => onLoadSession(sess.id)}
                >
                  <span class="session-chip-name">{sess.name}</span>
                  <span class="session-chip-meta">
                    {sess.tabs.length}
                    {#if sess.splitTabId}
                      · <Icon name="columns" size={11} />
                    {/if}
                  </span>
                </button>
              {/each}
            </div>
          </div>
        {/if}
      </div>
    </div>
  {:else}
    <div class="tab-bar">
      <div class="tab-list">
        {#each tabs as tab (tab.tabId)}
          {@const isPrimary = tab.tabId === activeTabId}
          {@const isSecondary = effectiveSplitTab?.tabId === tab.tabId}
          <div class="tab" class:active={isPrimary} class:split-active={isSecondary}>
            <button
              type="button"
              class="tab-label"
              onclick={() => onSelectTab(tab.tabId)}
              oncontextmenu={(e) => {
                if (tab.tabId === activeTabId && onDuplicateTabToSplit) {
                  e.preventDefault();
                  onDuplicateTabToSplit(tab.tabId);
                } else if (onSetSplitTab && tab.tabId !== activeTabId) {
                  e.preventDefault();
                  onSetSplitTab(isSecondary ? null : tab.tabId);
                }
              }}
              title={tab.tabId === activeTabId
                ? `${tab.title} (${tr(lang, 'duplicateSplitTip')})`
                : `${tab.title} (${tr(lang, 'splitRightBadgeTip')})`}
            >
              {#if isSecondary}
                <span class="split-badge" title={tr(lang, 'splitRightBadgeTip')}>
                  <Icon name="columns" size={12} />
                </span>
              {/if}
              <span class="tab-title-text">{tab.title}</span>
            </button>
            <button
              type="button"
              class="tab-close"
              title={tr(lang, 'closeTab')}
              aria-label={tr(lang, 'closeTab')}
              onclick={() => onCloseTab(tab.tabId)}
            >
              <Icon name="x" size={12} />
            </button>
          </div>
        {/each}
      </div>

      <div class="tab-bar-tools">
        {#if onSaveSession || onLoadSession}
          <div class="sessions-wrap">
            <button
              type="button"
              class="tb-tool-btn sessions-btn"
              class:active={sessionsOpen}
              title={lang === 'en'
                ? 'Reading sessions (save or restore open tabs & split view)'
                : 'Sessioni di lavoro (salva o ripristina schede aperte e vista affiancata)'}
              aria-label={lang === 'en' ? 'Reading sessions' : 'Sessioni di lavoro'}
              aria-expanded={sessionsOpen}
              onclick={(e) => {
                e.stopPropagation();
                sessionsOpen = !sessionsOpen;
              }}
            >
              <Icon name="layers" size={14} />
              {#if savedSessions.length > 0}
                <span class="sess-count">{savedSessions.length}</span>
              {/if}
            </button>
            {#if sessionsOpen}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div
                class="sessions-popover"
                role="dialog"
                tabindex="-1"
                aria-label={lang === 'en' ? 'Reading sessions' : 'Sessioni di lavoro'}
                onclick={(e) => e.stopPropagation()}
              >
                <div class="sp-head">
                  <strong>{lang === 'en' ? 'Reading sessions' : 'Sessioni di lavoro'}</strong>
                  <span class="sp-sub">
                    {tabs.length}
                    {lang === 'en' ? 'open' : 'aperte'}{#if effectiveSplitTab}
                      · {lang === 'en' ? 'split' : 'affiancata'}
                    {/if}
                  </span>
                </div>
                {#if onSaveSession}
                  <form class="sp-form" onsubmit={submitNewSession}>
                    <input
                      type="text"
                      placeholder={lang === 'en' ? 'Save current tabs as…' : 'Salva sessione corrente come…'}
                      bind:value={newSessionName}
                    />
                    <button type="submit" class="sp-save-btn" disabled={!newSessionName.trim()}>
                      {tr(lang, 'save')}
                    </button>
                  </form>
                {/if}
                {#if savedSessions.length === 0}
                  <p class="sp-empty">
                    {lang === 'en'
                      ? 'No saved sessions yet. Your active tabs are still auto-restored on restart.'
                      : 'Nessuna sessione salvata. Le schede aperte vengono comunque ripristinate al riavvio.'}
                  </p>
                {:else}
                  <ul class="sp-list">
                    {#each savedSessions as sess (sess.id)}
                      <li class="sp-item">
                        {#if renamingId === sess.id}
                          <form
                            class="sp-rename-form"
                            onsubmit={(e) => submitRenameSession(e, sess.id)}
                          >
                            <input
                              type="text"
                              bind:value={renamingName}
                              onkeydown={(e) => e.key === 'Escape' && (renamingId = null)}
                            />
                            <button type="submit" class="sp-mini-btn accent">OK</button>
                          </form>
                        {:else}
                          <button
                            type="button"
                            class="sp-load-btn"
                            title={sess.tabs.map((t) => `${t.title} (p.${t.targetPage})`).join('\n')}
                            onclick={() => {
                              sessionsOpen = false;
                              onLoadSession?.(sess.id);
                            }}
                          >
                            <span class="sp-item-name">{sess.name}</span>
                            <span class="sp-item-meta">
                              {sess.tabs.length} {lang === 'en' ? 'tabs' : 'schede'}
                              {#if sess.splitTabId}
                                · {lang === 'en' ? 'split' : 'affiancata'}
                              {/if}
                            </span>
                          </button>
                          <div class="sp-item-actions">
                            {#if onOverwriteSession}
                              <button
                                type="button"
                                class="sp-icon-btn"
                                title={lang === 'en'
                                  ? 'Overwrite with current open tabs'
                                  : 'Aggiorna con le schede aperte attuali'}
                                aria-label={lang === 'en' ? 'Update session' : 'Aggiorna sessione'}
                                onclick={() => onOverwriteSession(sess.id)}
                              >
                                <Icon name="refresh" size={12} />
                              </button>
                            {/if}
                            {#if onRenameSession}
                              <button
                                type="button"
                                class="sp-icon-btn"
                                title={lang === 'en' ? 'Rename session' : 'Rinomina sessione'}
                                aria-label={lang === 'en' ? 'Rename session' : 'Rinomina sessione'}
                                onclick={() => {
                                  renamingId = sess.id;
                                  renamingName = sess.name;
                                }}
                              >
                                <Icon name="edit" size={12} />
                              </button>
                            {/if}
                            {#if onDeleteSession}
                              <button
                                type="button"
                                class="sp-icon-btn danger"
                                title={lang === 'en' ? 'Delete session' : 'Elimina sessione'}
                                aria-label={lang === 'en' ? 'Delete session' : 'Elimina sessione'}
                                onclick={() => onDeleteSession(sess.id)}
                              >
                                <Icon name="trash" size={12} />
                              </button>
                            {/if}
                          </div>
                        {/if}
                      </li>
                    {/each}
                  </ul>
                {/if}
              </div>
            {/if}
          </div>
        {/if}

        {#if activeTab && onDuplicateTabToSplit && tabs.length >= 2}
          <button
            type="button"
            class="tb-tool-btn"
            title={tr(lang, 'duplicateSplitTip')}
            aria-label={tr(lang, 'duplicateSplitTip')}
            onclick={() => onDuplicateTabToSplit?.(activeTab.tabId)}
          >
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <rect x="8" y="8" width="12" height="12" rx="2" />
              <path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" />
              <path d="M14 11v6M11 14h6" />
            </svg>
          </button>
        {/if}
        {#if tabs.length >= 1 && (onSetSplitTab || onDuplicateTabToSplit)}
          <button
            type="button"
            class="tb-tool-btn"
            class:active={Boolean(effectiveSplitTab)}
            title={effectiveSplitTab
              ? tr(lang, 'splitToggleCloseTip')
              : tr(lang, 'splitToggleOpenTip')}
            aria-label={tr(lang, 'splitToggleOpenTip')}
            onclick={toggleSplitMode}
          >
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <rect x="3" y="4" width="18" height="16" rx="2" />
              <path d="M12 4v16" />
            </svg>
          </button>
        {/if}
        {#if onToggleZen}
          <button
            type="button"
            class="tb-tool-btn"
            class:active={zenMode}
            title={tr(lang, 'zenModeTip')}
            aria-label={tr(lang, 'zenModeTip')}
            onclick={onToggleZen}
          >
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              {#if zenMode}
                <path d="M8 3v3a2 2 0 0 1-2 2H3m18 0h-3a2 2 0 0 1-2-2V3m0 18v-3a2 2 0 0 1 2-2h3M3 16h3a2 2 0 0 1 2 2v3" />
              {:else}
                <path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7" />
              {/if}
            </svg>
          </button>
        {/if}
      </div>
    </div>

    {#if activeTab}
      <div class="viewer-panes" class:split={Boolean(effectiveSplitTab)}>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="viewer-pane"
          class:pane-focused={Boolean(effectiveSplitTab) && focusedPane === 'primary'}
          onpointerdown={() => onFocusPane?.('primary')}
        >
          {#key activeTab.tabId}
            <UnifiedViewer
              {lang}
              fileId={activeTab.fileId}
              targetPage={activeTab.targetPage}
              explicitPageJump={Boolean(activeTab.explicitPageJump)}
              highlightRects={activeTab.highlightRects}
              matches={activeTab.matches}
              activeMatchIndex={activeTab.activeMatchIndex}
              isKeyboardActive={!effectiveSplitTab || focusedPane === 'primary'}
              {llmProvider}
              onSelectMatchIndex={(idx) => onSelectMatchIndex(activeTab.tabId, idx)}
              onPageChange={(pg) => onTabPageChange?.(activeTab.tabId, pg)}
              {onOpenExternal}
              {onOpenLibraryDoc}
              {onConsentAccepted}
              {onAnnotationsChanged}
              {onStatusMessage}
            />
          {/key}
        </div>

        {#if effectiveSplitTab}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="viewer-pane split-right"
            class:pane-focused={focusedPane === 'split'}
            onpointerdown={() => onFocusPane?.('split')}
          >
            <div class="split-pane-head">
              <span class="split-pane-title" title={effectiveSplitTab.title}>
                {effectiveSplitTab.title}
              </span>
              <button
                type="button"
                class="split-pane-close"
                title={tr(lang, 'closeSplitPaneTip')}
                aria-label={tr(lang, 'closeSplitPaneTip')}
                onclick={() => onSetSplitTab?.(null)}
              >
                <Icon name="x" size={12} />
              </button>
            </div>
            <div class="split-pane-body">
              {#key effectiveSplitTab.tabId}
                <UnifiedViewer
                  {lang}
                  fileId={effectiveSplitTab.fileId}
                  targetPage={effectiveSplitTab.targetPage}
                  explicitPageJump={Boolean(effectiveSplitTab.explicitPageJump)}
                  highlightRects={effectiveSplitTab.highlightRects}
                  matches={effectiveSplitTab.matches}
                  activeMatchIndex={effectiveSplitTab.activeMatchIndex}
                  isKeyboardActive={focusedPane === 'split'}
                  {llmProvider}
                  onSelectMatchIndex={(idx) => onSelectMatchIndex(effectiveSplitTab.tabId, idx)}
                  onPageChange={(pg) => onTabPageChange?.(effectiveSplitTab.tabId, pg)}
                  {onOpenExternal}
                  {onOpenLibraryDoc}
                  {onConsentAccepted}
                  {onAnnotationsChanged}
                  {onStatusMessage}
                />
              {/key}
            </div>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .tabs-wrapper {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
  }
  .empty-viewer {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
    padding: 24px;
    text-align: center;
  }
  .empty-viewer-inner {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
    max-width: 440px;
  }
  .empty-hint-text {
    margin: 0;
    line-height: 1.45;
  }
  .empty-sessions-box {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    width: 100%;
  }
  .empty-sessions-label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--text-muted);
  }
  .empty-sessions-chips {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
  }
  .session-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 11.5px;
    font-weight: 500;
    cursor: pointer;
  }
  .session-chip:hover {
    border-color: var(--accent);
    color: var(--accent);
    background: var(--accent-soft);
  }
  .session-chip-meta {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 10px;
    color: var(--text-muted);
  }
  .tab-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 4px 8px 0;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
  }
  .tab-list {
    display: flex;
    gap: 2px;
    overflow-x: auto;
    min-width: 0;
    flex: 1;
  }
  .tab-bar-tools {
    display: flex;
    align-items: center;
    gap: 3px;
    padding-bottom: 3px;
    flex-shrink: 0;
  }
  .sessions-wrap {
    position: relative;
  }
  .sessions-btn {
    width: auto !important;
    padding: 0 5px !important;
    gap: 3px;
  }
  .sess-count {
    font-size: 10px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .sessions-popover {
    position: absolute;
    top: calc(100% + 5px);
    right: 0;
    z-index: 200;
    width: 280px;
    padding: 10px;
    border-radius: 9px;
    background: var(--surface-elevated);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-md);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sp-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
  }
  .sp-sub {
    font-size: 10.5px;
    color: var(--text-muted);
  }
  .sp-form,
  .sp-rename-form {
    display: flex;
    gap: 5px;
  }
  .sp-form input,
  .sp-rename-form input {
    flex: 1;
    min-width: 0;
    font-size: 11.5px;
    padding: 4px 7px;
  }
  .sp-save-btn,
  .sp-mini-btn {
    font-size: 11px;
    font-weight: 600;
    padding: 3px 8px;
    border-radius: 5px;
    border: 1px solid var(--accent);
    background: var(--accent-soft);
    color: var(--accent);
    cursor: pointer;
    flex-shrink: 0;
  }
  .sp-save-btn:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .sp-empty {
    margin: 0;
    font-size: 11px;
    color: var(--text-muted);
    line-height: 1.4;
  }
  .sp-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
    max-height: 220px;
    overflow-y: auto;
  }
  .sp-item {
    display: flex;
    align-items: center;
    gap: 4px;
    border-radius: 6px;
    padding: 3px 4px;
  }
  .sp-item:hover {
    background: var(--bg-muted);
  }
  .sp-load-btn {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    text-align: left;
    padding: 2px 4px;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .sp-item-name {
    font-size: 12px;
    font-weight: 600;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sp-item-meta {
    font-size: 10px;
    color: var(--text-muted);
  }
  .sp-item-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }
  .sp-icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .sp-icon-btn:hover {
    background: var(--bg-panel);
    color: var(--text);
  }
  .sp-icon-btn.danger:hover {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .tb-tool-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .tb-tool-btn:hover {
    background: var(--bg-muted);
    color: var(--text);
  }
  .tb-tool-btn.active {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }
  .tab {
    display: flex;
    align-items: center;
    border: 1px solid transparent;
    border-bottom: none;
    border-radius: 6px 6px 0 0;
    background: var(--bg-muted);
    max-width: 240px;
    min-width: 0;
  }
  .tab.active {
    background: var(--bg);
    border-color: var(--border);
  }
  .tab.split-active {
    background: var(--bg);
    border-color: var(--accent);
    opacity: 0.92;
  }
  .tab-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    padding: 5px 8px;
    overflow: hidden;
  }
  .tab-title-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .split-badge {
    font-size: 11px;
    color: var(--accent);
    flex-shrink: 0;
  }
  .tab-close {
    border: none;
    background: transparent;
    padding: 4px 6px;
    font-size: 14px;
    color: var(--text-muted);
    flex-shrink: 0;
  }
  .viewer-panes {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow: hidden;
  }
  .viewer-pane {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    border-top: 2px solid transparent;
  }
  .viewer-pane.pane-focused {
    border-top-color: var(--accent);
  }
  .viewer-pane.split-right {
    border-left: 2px solid var(--border);
  }
  .split-pane-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 3px 8px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    font-size: 11px;
    color: var(--text-muted);
  }
  .split-pane-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
    color: var(--text);
  }
  .split-pane-close {
    border: none;
    background: transparent;
    color: var(--text-muted);
    padding: 0 4px;
    font-size: 14px;
    cursor: pointer;
  }
  .split-pane-body {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
</style>
