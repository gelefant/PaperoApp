import { save as saveFileDialog } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import type { Lang } from './i18n';
import type { CollectionView } from './types';
import type { ToastItem } from './components/ToastStack.svelte';

export interface CollectionBibControllerDeps {
  getLang: () => Lang;
  refreshTaxonomy: () => Promise<void>;
  pushToast: (msg: string, kind?: ToastItem['kind']) => void;
}

export function createCollectionBibController(deps: CollectionBibControllerDeps) {
  let modal = $state<CollectionView | null>(null);
  let busy = $state(false);
  let error = $state('');

  async function open(col: CollectionView) {
    error = '';
    modal = col;
  }

  function close() {
    modal = null;
  }

  async function choosePath() {
    const col = modal;
    if (!col) return;
    busy = true;
    error = '';
    try {
      const safeName =
        col.name
          .trim()
          .toLowerCase()
          .replace(/[^a-z0-9_-]+/g, '_')
          .replace(/^_+|_+$/g, '') || `collezione_${col.id}`;
      const chosen = await saveFileDialog({
        defaultPath: col.bib_sync_path || `${safeName}.bib`,
        filters: [{ name: 'BibTeX', extensions: ['bib'] }],
      });
      if (!chosen) return;
      const updated = await api.setCollectionBibSync(col.id, chosen, true);
      modal = updated;
      await deps.refreshTaxonomy();
      const lang = deps.getLang();
      deps.pushToast(
        lang === 'en'
          ? `Linked "${updated.name}" to ${chosen} (Auto-Sync active)`
          : `Collezione «${updated.name}» collegata a ${chosen} (Auto-Sync attivo)`,
        'success'
      );
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function unlink() {
    const col = modal;
    if (!col) return;
    busy = true;
    error = '';
    try {
      const updated = await api.setCollectionBibSync(col.id, null, false);
      modal = updated;
      await deps.refreshTaxonomy();
      const lang = deps.getLang();
      deps.pushToast(
        lang === 'en'
          ? `Unlinked .bib auto-sync for "${updated.name}"`
          : `Auto-Sync .bib scollegato per «${updated.name}»`,
        'info'
      );
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function syncNow(col: CollectionView) {
    busy = true;
    error = '';
    try {
      const [path, count] = await api.syncCollectionBibtexNow(col.id);
      const lang = deps.getLang();
      deps.pushToast(
        lang === 'en'
          ? `Synced ${count} entries from "${col.name}" to ${path}`
          : `Sincronizzate ${count} voci di «${col.name}» in ${path}`,
        'success'
      );
    } catch (e) {
      const msg = String(e);
      error = msg;
      deps.pushToast(msg, 'error');
    } finally {
      busy = false;
    }
  }

  return {
    get modal() {
      return modal;
    },
    get busy() {
      return busy;
    },
    get error() {
      return error;
    },
    open,
    close,
    choosePath,
    unlink,
    syncNow,
  };
}
