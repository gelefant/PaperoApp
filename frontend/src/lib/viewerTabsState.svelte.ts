import type { NormalizedRect, ViewerTab, ViewerTargetPassage } from './types';

export type FocusedViewerPane = 'primary' | 'split';

const SESSION_STORAGE_KEY = 'papero_viewer_session_v1';
const SAVED_SESSIONS_STORAGE_KEY = 'papero_reading_sessions_v1';

let cloneSeq = 1;

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export interface PersistedViewerTab {
  tabId: string;
  fileId: number;
  documentId?: number;
  title: string;
  format: string;
  targetPage: number;
}

export interface PersistedViewerSession {
  tabs: PersistedViewerTab[];
  activeTabId: string | null;
  splitTabId: string | null;
  focusedPane: FocusedViewerPane;
}

export interface SavedReadingSession {
  id: string;
  name: string;
  updatedAt: number;
  tabs: PersistedViewerTab[];
  activeTabId: string | null;
  splitTabId: string | null;
}

export interface CreateViewerTabsOptions {
  /** Whether to auto-load and persist tabs + saved reading sessions to localStorage (default: true). */
  persist?: boolean;
  /** Optional storage override for unit testing. */
  storage?: StorageLike | null;
}

export interface OpenTabParams {
  fileId: number;
  documentId?: number;
  title: string;
  format: string;
  pageOrd?: number;
  highlightRects?: NormalizedRect[];
  matches?: ViewerTargetPassage[];
  activeMatchIndex?: number;
  explicitPageJump?: boolean;
}

export interface CatalogTabInfo {
  file_id: number;
  document_id?: number;
  title?: string;
  format?: string;
}

export function createCloneTab(source: ViewerTab, seq = cloneSeq++): ViewerTab {
  const baseTitle = source.title.replace(/\s+\(\d+\)$/, '');
  return {
    ...source,
    tabId: `tab-${source.fileId}-split-${seq}`,
    title: `${baseTitle} (2)`,
    explicitPageJump: true,
    highlightRects: [],
  };
}

function getDefaultStorage(): StorageLike | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

function bumpCloneSeqFromTabs(tabs: Array<{ tabId: string }>) {
  for (const t of tabs) {
    const m = /-(\d+)$/.exec(t.tabId);
    if (m) {
      const n = Number(m[1]);
      if (Number.isFinite(n) && n >= cloneSeq) {
        cloneSeq = n + 1;
      }
    }
  }
}

function sanitizePersistedTab(raw: unknown): PersistedViewerTab | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Record<string, unknown>;
  const fileId = Number(obj.fileId);
  if (!Number.isInteger(fileId) || fileId <= 0) return null;
  const tabId =
    typeof obj.tabId === 'string' && obj.tabId.trim() ? obj.tabId.trim() : `tab-${fileId}`;
  const title =
    typeof obj.title === 'string' && obj.title.trim() ? obj.title.trim() : `Document #${fileId}`;
  const format = typeof obj.format === 'string' && obj.format.trim() ? obj.format.trim() : 'pdf';
  const rawPage = Number(obj.targetPage);
  const targetPage = Number.isFinite(rawPage) && rawPage >= 1 ? Math.floor(rawPage) : 1;
  const documentId =
    typeof obj.documentId === 'number' && Number.isInteger(obj.documentId) && obj.documentId > 0
      ? obj.documentId
      : undefined;
  return { tabId, fileId, documentId, title, format, targetPage };
}

function hydrateViewerTabs(persisted: PersistedViewerTab[]): ViewerTab[] {
  const seenIds = new Set<string>();
  const out: ViewerTab[] = [];
  for (const p of persisted) {
    let tabId = p.tabId;
    if (seenIds.has(tabId)) {
      tabId = `tab-${p.fileId}-${cloneSeq++}`;
    }
    seenIds.add(tabId);
    out.push({
      tabId,
      fileId: p.fileId,
      documentId: p.documentId,
      title: p.title,
      format: p.format,
      targetPage: p.targetPage,
      explicitPageJump: p.targetPage > 1,
      highlightRects: [],
      matches: [],
      activeMatchIndex: 0,
    });
  }
  bumpCloneSeqFromTabs(out);
  return out;
}

function loadPersistedSession(storage: StorageLike | null): PersistedViewerSession | null {
  if (!storage) return null;
  try {
    const raw = storage.getItem(SESSION_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || !Array.isArray(parsed.tabs)) return null;
    const tabs = parsed.tabs
      .map(sanitizePersistedTab)
      .filter((t): t is PersistedViewerTab => t !== null);
    if (tabs.length === 0) {
      return { tabs: [], activeTabId: null, splitTabId: null, focusedPane: 'primary' };
    }
    const idSet = new Set(tabs.map((t) => t.tabId));
    const activeTabId =
      typeof parsed.activeTabId === 'string' && idSet.has(parsed.activeTabId)
        ? parsed.activeTabId
        : tabs[0].tabId;
    const splitTabId =
      typeof parsed.splitTabId === 'string' &&
      idSet.has(parsed.splitTabId) &&
      parsed.splitTabId !== activeTabId &&
      tabs.length >= 2
        ? parsed.splitTabId
        : null;
    const focusedPane: FocusedViewerPane =
      splitTabId && parsed.focusedPane === 'split' ? 'split' : 'primary';
    return { tabs, activeTabId, splitTabId, focusedPane };
  } catch {
    return null;
  }
}

function loadSavedSessions(storage: StorageLike | null): SavedReadingSession[] {
  if (!storage) return [];
  try {
    const raw = storage.getItem(SAVED_SESSIONS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const out: SavedReadingSession[] = [];
    for (const item of parsed) {
      if (!item || typeof item !== 'object') continue;
      const obj = item as Record<string, unknown>;
      const id = typeof obj.id === 'string' && obj.id.trim() ? obj.id.trim() : '';
      const name = typeof obj.name === 'string' && obj.name.trim() ? obj.name.trim() : '';
      if (!id || !name || !Array.isArray(obj.tabs)) continue;
      const tabs = obj.tabs
        .map(sanitizePersistedTab)
        .filter((t): t is PersistedViewerTab => t !== null);
      if (tabs.length === 0) continue;
      const idSet = new Set(tabs.map((t) => t.tabId));
      const activeTabId =
        typeof obj.activeTabId === 'string' && idSet.has(obj.activeTabId)
          ? obj.activeTabId
          : tabs[0].tabId;
      const splitTabId =
        typeof obj.splitTabId === 'string' &&
        idSet.has(obj.splitTabId) &&
        obj.splitTabId !== activeTabId &&
        tabs.length >= 2
          ? obj.splitTabId
          : null;
      const updatedAt =
        typeof obj.updatedAt === 'number' && Number.isFinite(obj.updatedAt)
          ? obj.updatedAt
          : Date.now();
      out.push({ id, name, updatedAt, tabs, activeTabId, splitTabId });
    }
    return out;
  } catch {
    return [];
  }
}

export function createViewerTabsState(options: CreateViewerTabsOptions = {}) {
  const persistEnabled = options.persist !== false;
  const storage = persistEnabled
    ? options.storage !== undefined
      ? options.storage
      : getDefaultStorage()
    : null;

  const restored = loadPersistedSession(storage);
  const initialTabs = restored ? hydrateViewerTabs(restored.tabs) : [];
  const initialActiveId =
    restored?.activeTabId && initialTabs.some((t) => t.tabId === restored.activeTabId)
      ? restored.activeTabId
      : (initialTabs[0]?.tabId ?? null);
  const initialSplitId =
    restored?.splitTabId &&
    restored.splitTabId !== initialActiveId &&
    initialTabs.some((t) => t.tabId === restored.splitTabId)
      ? restored.splitTabId
      : null;

  let tabs = $state<ViewerTab[]>(initialTabs);
  let activeTabId = $state<string | null>(initialActiveId);
  let splitTabId = $state<string | null>(initialSplitId);
  let focusedPane = $state<FocusedViewerPane>(
    initialSplitId && restored?.focusedPane === 'split' ? 'split' : 'primary'
  );
  let savedSessions = $state<SavedReadingSession[]>(loadSavedSessions(storage));

  // Non-reactive per-tab current page tracker so scrolling never re-triggers UnifiedViewer targetPage jumps
  const livePages = new Map<string, number>();
  for (const t of initialTabs) {
    livePages.set(t.tabId, t.targetPage);
  }

  function snapshotTabs(): PersistedViewerTab[] {
    return tabs.map((t) => ({
      tabId: t.tabId,
      fileId: t.fileId,
      documentId: t.documentId,
      title: t.title,
      format: t.format,
      targetPage: Math.max(1, Math.floor(livePages.get(t.tabId) ?? t.targetPage ?? 1)),
    }));
  }

  function persistSession() {
    if (!storage) return;
    try {
      const payload: PersistedViewerSession = {
        tabs: snapshotTabs(),
        activeTabId,
        splitTabId,
        focusedPane,
      };
      storage.setItem(SESSION_STORAGE_KEY, JSON.stringify(payload));
    } catch {
      // Ignore storage quota or private-mode restrictions
    }
  }

  function persistSavedSessions() {
    if (!storage) return;
    try {
      storage.setItem(SAVED_SESSIONS_STORAGE_KEY, JSON.stringify(savedSessions));
    } catch {
      // Ignore storage quota or private-mode restrictions
    }
  }

  function syncLivePageOntoTab(tabId: string) {
    const live = livePages.get(tabId);
    if (!live || live < 1) return;
    tabs = tabs.map((t) =>
      t.tabId === tabId && t.targetPage !== live
        ? { ...t, targetPage: live, explicitPageJump: live > 1, highlightRects: [] }
        : t
    );
  }

  function recordTabPage(tabId: string, pageOrd: number) {
    const clean = Math.max(1, Math.floor(pageOrd));
    if (!tabs.some((t) => t.tabId === tabId)) return;
    if (livePages.get(tabId) === clean) return;
    livePages.set(tabId, clean);
    persistSession();
  }

  function openInPrimary(params: OpenTabParams) {
    const pageOrd = params.pageOrd ?? 1;
    const rects = params.highlightRects ?? [];
    const matches = params.matches ?? [];
    const activeMatchIndex = params.activeMatchIndex ?? 0;
    const explicit = Boolean(params.explicitPageJump) || rects.length > 0 || pageOrd > 1;

    // Prefer updating an existing primary (non-clone) tab for this fileId
    const existing =
      tabs.find((t) => t.fileId === params.fileId && !t.tabId.includes('-split-')) ??
      tabs.find((t) => t.fileId === params.fileId && t.tabId !== splitTabId);

    if (existing) {
      const nextPage = explicit ? pageOrd : (livePages.get(existing.tabId) ?? existing.targetPage);
      tabs = tabs.map((t) =>
        t.tabId === existing.tabId
          ? {
              ...t,
              documentId: params.documentId ?? t.documentId,
              title: params.title || t.title,
              targetPage: nextPage,
              explicitPageJump: explicit,
              highlightRects: rects,
              matches: matches.length ? matches : t.matches,
              activeMatchIndex,
            }
          : t
      );
      livePages.set(existing.tabId, nextPage);
      if (splitTabId === existing.tabId) {
        splitTabId = null;
      }
      activeTabId = existing.tabId;
      focusedPane = 'primary';
      persistSession();
      return;
    }

    const baseId = `tab-${params.fileId}`;
    const tabId = tabs.some((t) => t.tabId === baseId)
      ? `tab-${params.fileId}-${cloneSeq++}`
      : baseId;
    tabs = [
      ...tabs,
      {
        tabId,
        fileId: params.fileId,
        documentId: params.documentId,
        title: params.title,
        format: params.format,
        targetPage: pageOrd,
        explicitPageJump: explicit,
        highlightRects: rects,
        matches,
        activeMatchIndex,
      },
    ];
    livePages.set(tabId, pageOrd);
    activeTabId = tabId;
    focusedPane = 'primary';
    persistSession();
  }

  function openInSplit(params: OpenTabParams) {
    const pageOrd = params.pageOrd ?? 1;
    const rects = params.highlightRects ?? [];
    const matches = params.matches ?? [];
    const activeMatchIndex = params.activeMatchIndex ?? 0;
    const explicit = Boolean(params.explicitPageJump) || rects.length > 0 || pageOrd > 1;

    if (!activeTabId || tabs.length === 0) {
      openInPrimary(params);
      return;
    }

    // Reuse an existing non-primary tab for this file if present
    const existingOther = tabs.find(
      (t) => t.fileId === params.fileId && t.tabId !== activeTabId
    );
    if (existingOther) {
      const nextPage = explicit
        ? pageOrd
        : (livePages.get(existingOther.tabId) ?? existingOther.targetPage);
      tabs = tabs.map((t) =>
        t.tabId === existingOther.tabId
          ? {
              ...t,
              documentId: params.documentId ?? t.documentId,
              title: params.title || t.title,
              targetPage: nextPage,
              explicitPageJump: explicit,
              highlightRects: rects,
              matches: matches.length ? matches : t.matches,
              activeMatchIndex,
            }
          : t
      );
      livePages.set(existingOther.tabId, nextPage);
      splitTabId = existingOther.tabId;
      focusedPane = 'split';
      persistSession();
      return;
    }

    // If same file as active primary tab, create a split clone tab
    const isSameAsPrimary = tabs.find((t) => t.tabId === activeTabId)?.fileId === params.fileId;
    const tabId = isSameAsPrimary
      ? `tab-${params.fileId}-split-${cloneSeq++}`
      : `tab-${params.fileId}`;
    const finalTabId = tabs.some((t) => t.tabId === tabId)
      ? `tab-${params.fileId}-split-${cloneSeq++}`
      : tabId;

    const newTab: ViewerTab = {
      tabId: finalTabId,
      fileId: params.fileId,
      documentId: params.documentId,
      title: isSameAsPrimary ? `${params.title} (2)` : params.title,
      format: params.format,
      targetPage: pageOrd,
      explicitPageJump: explicit,
      highlightRects: rects,
      matches,
      activeMatchIndex,
    };
    tabs = [...tabs, newTab];
    livePages.set(finalTabId, pageOrd);
    splitTabId = finalTabId;
    focusedPane = 'split';
    persistSession();
  }

  function duplicateTabToSplit(sourceTabId?: string | null) {
    const targetId = sourceTabId ?? activeTabId;
    if (!targetId) return;
    const source = tabs.find((t) => t.tabId === targetId);
    if (!source) return;
    const livePage = livePages.get(source.tabId) ?? source.targetPage;
    const clone = createCloneTab({ ...source, targetPage: livePage });
    tabs = [...tabs, clone];
    livePages.set(clone.tabId, livePage);
    if (!activeTabId) {
      activeTabId = source.tabId;
    }
    splitTabId = clone.tabId;
    focusedPane = 'split';
    persistSession();
  }

  function selectTab(tabId: string) {
    if (!tabs.some((t) => t.tabId === tabId)) return;
    syncLivePageOntoTab(tabId);
    if (splitTabId === tabId && activeTabId && activeTabId !== tabId) {
      const prevPrimary = activeTabId;
      syncLivePageOntoTab(prevPrimary);
      activeTabId = tabId;
      splitTabId = prevPrimary;
      focusedPane = 'primary';
      persistSession();
      return;
    }
    activeTabId = tabId;
    focusedPane = 'primary';
    persistSession();
  }

  function setSplitTab(tabId: string | null) {
    if (tabId) {
      syncLivePageOntoTab(tabId);
    }
    splitTabId = tabId && tabId !== activeTabId && tabs.some((t) => t.tabId === tabId) ? tabId : null;
    focusedPane = splitTabId ? 'split' : 'primary';
    persistSession();
  }

  function closeTab(tabId: string) {
    livePages.delete(tabId);
    tabs = tabs.filter((t) => t.tabId !== tabId);
    if (activeTabId === tabId) {
      const nextPrimary = tabs.find((t) => t.tabId !== splitTabId) ?? tabs[0] ?? null;
      activeTabId = nextPrimary?.tabId ?? null;
      if (activeTabId) syncLivePageOntoTab(activeTabId);
      if (activeTabId && splitTabId === activeTabId) {
        splitTabId = null;
      }
    }
    if (splitTabId === tabId || tabs.length < 2) {
      splitTabId = null;
      focusedPane = 'primary';
    }
    persistSession();
  }

  function closeAllTabs() {
    if (tabs.length === 0) return;
    livePages.clear();
    tabs = [];
    activeTabId = null;
    splitTabId = null;
    focusedPane = 'primary';
    persistSession();
  }

  function closeFocusedTab(): boolean {
    if (tabs.length === 0) return false;
    const targetId =
      focusedPane === 'split' && splitTabId && tabs.some((t) => t.tabId === splitTabId)
        ? splitTabId
        : (activeTabId ?? tabs[tabs.length - 1]?.tabId ?? null);
    if (!targetId) return false;
    closeTab(targetId);
    return true;
  }

  function selectMatchIndex(tabId: string, idx: number) {
    tabs = tabs.map((t) => {
      if (t.tabId !== tabId || !t.matches[idx]) return t;
      const m = t.matches[idx];
      livePages.set(tabId, m.page_ord);
      return {
        ...t,
        activeMatchIndex: idx,
        targetPage: m.page_ord,
        explicitPageJump: true,
        highlightRects: m.bboxes,
      };
    });
    persistSession();
  }

  function pruneRemovedFiles(validFileIds: { has: (fileId: number) => boolean }) {
    if (tabs.length === 0) return;
    const remaining = tabs.filter((t) => validFileIds.has(t.fileId));
    if (remaining.length !== tabs.length) {
      const keptIds = new Set(remaining.map((t) => t.tabId));
      for (const k of Array.from(livePages.keys())) {
        if (!keptIds.has(k)) livePages.delete(k);
      }
      tabs = remaining;
      if (!remaining.some((t) => t.tabId === activeTabId)) {
        activeTabId = remaining[0]?.tabId ?? null;
      }
      if (
        !remaining.some((t) => t.tabId === splitTabId) ||
        splitTabId === activeTabId ||
        remaining.length < 2
      ) {
        splitTabId = null;
        focusedPane = 'primary';
      }
      persistSession();
    }
  }

  /**
   * Reconciles persisted tabs against the live catalog after startup / rescan:
   * prunes files deleted from the library and refreshes titles/documentIds.
   */
  function reconcileWithCatalog(catalogDocs: CatalogTabInfo[]) {
    if (tabs.length === 0) return;
    const byFile = new Map<number, CatalogTabInfo>();
    for (const d of catalogDocs) {
      byFile.set(d.file_id, d);
    }
    pruneRemovedFiles(byFile);
    let updated = false;
    tabs = tabs.map((t) => {
      const info = byFile.get(t.fileId);
      if (!info) return t;
      const isClone = t.tabId.includes('-split-');
      const nextTitle = info.title
        ? isClone
          ? `${info.title} (2)`
          : info.title
        : t.title;
      const nextDocId = info.document_id ?? t.documentId;
      const nextFormat = info.format ?? t.format;
      if (nextTitle !== t.title || nextDocId !== t.documentId || nextFormat !== t.format) {
        updated = true;
        return { ...t, title: nextTitle, documentId: nextDocId, format: nextFormat };
      }
      return t;
    });
    if (updated) {
      persistSession();
    }
  }

  // ---- Named reading workspaces ("Sessioni di lavoro") ----

  function saveCurrentSession(rawName: string): SavedReadingSession | null {
    const name = rawName.trim();
    if (!name || tabs.length === 0) return null;
    const session: SavedReadingSession = {
      id: `ws-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      name,
      updatedAt: Date.now(),
      tabs: snapshotTabs(),
      activeTabId,
      splitTabId,
    };
    savedSessions = [session, ...savedSessions];
    persistSavedSessions();
    return session;
  }

  function overwriteSavedSession(sessionId: string): boolean {
    if (tabs.length === 0) return false;
    const exists = savedSessions.some((s) => s.id === sessionId);
    if (!exists) return false;
    const snap = snapshotTabs();
    savedSessions = savedSessions.map((s) =>
      s.id === sessionId
        ? {
            ...s,
            updatedAt: Date.now(),
            tabs: snap,
            activeTabId,
            splitTabId,
          }
        : s
    );
    persistSavedSessions();
    return true;
  }

  function renameSavedSession(sessionId: string, rawName: string): boolean {
    const name = rawName.trim();
    if (!name) return false;
    if (!savedSessions.some((s) => s.id === sessionId)) return false;
    savedSessions = savedSessions.map((s) => (s.id === sessionId ? { ...s, name } : s));
    persistSavedSessions();
    return true;
  }

  function deleteSavedSession(sessionId: string): boolean {
    const next = savedSessions.filter((s) => s.id !== sessionId);
    if (next.length === savedSessions.length) return false;
    savedSessions = next;
    persistSavedSessions();
    return true;
  }

  function loadSavedSession(
    sessionId: string,
    validFileIds?: { has: (fileId: number) => boolean }
  ): { loaded: number; skipped: number } | null {
    const found = savedSessions.find((s) => s.id === sessionId);
    if (!found) return null;
    const filtered = validFileIds
      ? found.tabs.filter((t) => validFileIds.has(t.fileId))
      : found.tabs;
    const skipped = found.tabs.length - filtered.length;
    const hydrated = hydrateViewerTabs(filtered);
    livePages.clear();
    for (const t of hydrated) {
      livePages.set(t.tabId, t.targetPage);
    }
    tabs = hydrated;
    activeTabId =
      found.activeTabId && hydrated.some((t) => t.tabId === found.activeTabId)
        ? found.activeTabId
        : (hydrated[0]?.tabId ?? null);
    splitTabId =
      found.splitTabId &&
      found.splitTabId !== activeTabId &&
      hydrated.some((t) => t.tabId === found.splitTabId) &&
      hydrated.length >= 2
        ? found.splitTabId
        : null;
    focusedPane = 'primary';
    persistSession();
    return { loaded: hydrated.length, skipped };
  }

  return {
    get tabs() {
      return tabs;
    },
    get activeTabId() {
      return activeTabId;
    },
    get splitTabId() {
      return splitTabId;
    },
    get focusedPane() {
      return focusedPane;
    },
    set focusedPane(pane: FocusedViewerPane) {
      focusedPane = pane;
      persistSession();
    },
    get savedSessions() {
      return savedSessions;
    },
    openInPrimary,
    openInSplit,
    duplicateTabToSplit,
    selectTab,
    setSplitTab,
    closeTab,
    closeAllTabs,
    closeFocusedTab,
    selectMatchIndex,
    recordTabPage,
    pruneRemovedFiles,
    reconcileWithCatalog,
    saveCurrentSession,
    overwriteSavedSession,
    renameSavedSession,
    deleteSavedSession,
    loadSavedSession,
  };
}
