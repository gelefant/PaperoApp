import { describe, expect, it } from 'vitest';
import { clampPaneWidth } from './layoutState.svelte';
import {
  createCloneTab,
  createViewerTabsState,
  type StorageLike,
} from './viewerTabsState.svelte';
import type { ViewerTab } from './types';

function createMemoryStorage(): StorageLike {
  const map = new Map<string, string>();
  return {
    getItem(key) {
      return map.get(key) ?? null;
    },
    setItem(key, value) {
      map.set(key, value);
    },
  };
}

describe('layoutState & viewerTabsState helpers', () => {
  it('clamps resizable pane widths within ergonomic bounds', () => {
    expect(clampPaneWidth('sidebar', 90)).toBe(180);
    expect(clampPaneWidth('sidebar', 600)).toBe(420);
    expect(clampPaneWidth('catalog', 200)).toBe(250);
    expect(clampPaneWidth('catalog', 380)).toBe(380);
    expect(clampPaneWidth('inspector', 999)).toBe(560);
  });

  it('creates an independent clone tab for same-document side-by-side split view', () => {
    const base: ViewerTab = {
      tabId: 'tab-42',
      fileId: 42,
      documentId: 7,
      title: 'Algebraic Geometry',
      format: 'pdf',
      targetPage: 19,
      explicitPageJump: false,
      highlightRects: [{ x: 0.1, y: 0.2, w: 0.5, h: 0.04 }],
      matches: [],
      activeMatchIndex: 0,
    };
    const clone = createCloneTab(base, 99);
    expect(clone.tabId).toBe('tab-42-split-99');
    expect(clone.fileId).toBe(42);
    expect(clone.title).toBe('Algebraic Geometry (2)');
    expect(clone.targetPage).toBe(19);
    expect(clone.explicitPageJump).toBe(true);
    expect(clone.highlightRects).toEqual([]);
  });

  it('closeFocusedTab closes the split pane tab when focused, otherwise the primary tab', () => {
    const state = createViewerTabsState({ persist: false });
    expect(state.closeFocusedTab()).toBe(false);

    state.openInPrimary({ fileId: 10, title: 'Paper A', format: 'pdf' });
    state.openInSplit({ fileId: 20, title: 'Paper B', format: 'djvu' });
    expect(state.tabs).toHaveLength(2);
    expect(state.focusedPane).toBe('split');

    // Focused pane is split -> closes Paper B first
    expect(state.closeFocusedTab()).toBe(true);
    expect(state.tabs).toHaveLength(1);
    expect(state.tabs[0].fileId).toBe(10);
    expect(state.splitTabId).toBeNull();
    expect(state.focusedPane).toBe('primary');

    // Next closeFocusedTab closes Paper A
    expect(state.closeFocusedTab()).toBe(true);
    expect(state.tabs).toHaveLength(0);
    expect(state.activeTabId).toBeNull();
  });

  it('persists and restores open tabs, active tab, split view, and live page positions across restarts', () => {
    const storage = createMemoryStorage();
    const s1 = createViewerTabsState({ persist: true, storage });
    s1.openInPrimary({ fileId: 101, documentId: 1, title: 'Rudin', format: 'pdf', pageOrd: 5 });
    s1.openInSplit({ fileId: 202, documentId: 2, title: 'Hatcher', format: 'djvu', pageOrd: 12 });
    const primaryId = s1.activeTabId!;
    const splitId = s1.splitTabId!;
    s1.recordTabPage(primaryId, 47);
    s1.recordTabPage(splitId, 88);

    // Simulate cold restart with the same storage
    const s2 = createViewerTabsState({ persist: true, storage });
    expect(s2.tabs).toHaveLength(2);
    expect(s2.activeTabId).toBe(primaryId);
    expect(s2.splitTabId).toBe(splitId);
    expect(s2.focusedPane).toBe('split');
    expect(s2.tabs.find((t) => t.tabId === primaryId)?.targetPage).toBe(47);
    expect(s2.tabs.find((t) => t.tabId === splitId)?.targetPage).toBe(88);

    // Reconciling with catalog prunes missing files and updates renamed titles
    s2.reconcileWithCatalog([{ file_id: 101, document_id: 1, title: 'Rudin (3rd ed.)', format: 'pdf' }]);
    expect(s2.tabs).toHaveLength(1);
    expect(s2.tabs[0].title).toBe('Rudin (3rd ed.)');
    expect(s2.splitTabId).toBeNull();
  });

  it('supports saving, renaming, updating, loading, and deleting named reading sessions', () => {
    const storage = createMemoryStorage();
    const state = createViewerTabsState({ persist: true, storage });
    state.openInPrimary({ fileId: 10, title: 'Serre FAC', format: 'pdf', pageOrd: 14 });
    state.openInSplit({ fileId: 20, title: 'Grothendieck Tohoku', format: 'pdf', pageOrd: 33 });

    const saved = state.saveCurrentSession('Sheaf Cohomology');
    expect(saved).not.toBeNull();
    expect(state.savedSessions).toHaveLength(1);
    expect(state.savedSessions[0].tabs).toHaveLength(2);
    expect(state.savedSessions[0].splitTabId).toBe(state.splitTabId);

    expect(state.renameSavedSession(saved!.id, 'Sheaves & Tohoku')).toBe(true);
    expect(state.savedSessions[0].name).toBe('Sheaves & Tohoku');

    state.closeAllTabs();
    expect(state.tabs).toHaveLength(0);

    // Reload session filtering against valid files (simulate file 20 removed)
    const report = state.loadSavedSession(saved!.id, new Set([10]));
    expect(report).toEqual({ loaded: 1, skipped: 1 });
    expect(state.tabs).toHaveLength(1);
    expect(state.tabs[0].fileId).toBe(10);
    expect(state.tabs[0].targetPage).toBe(14);
    expect(state.splitTabId).toBeNull();

    // Verify saved sessions survive restart
    const restarted = createViewerTabsState({ persist: true, storage });
    expect(restarted.savedSessions).toHaveLength(1);
    expect(restarted.savedSessions[0].name).toBe('Sheaves & Tohoku');

    expect(restarted.deleteSavedSession(saved!.id)).toBe(true);
    expect(restarted.savedSessions).toHaveLength(0);
  });
});
