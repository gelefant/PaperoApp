import { open as openFileDialog, save as saveFileDialog } from '@tauri-apps/plugin-dialog';
import { api } from './api';
import { formatBackupSuccessMsg } from './appHelpers';
import type { Lang } from './i18n';
import type { BackupReport, UiSettingsPayload } from './types';
import type { ToastItem } from './components/ToastStack.svelte';

export interface BackupControllerDeps {
  getLang: () => Lang;
  getSettings: () => UiSettingsPayload | null;
  setSettings: (next: UiSettingsPayload) => void;
  pushToast: (msg: string, kind?: ToastItem['kind']) => void;
}

export function createBackupController(deps: BackupControllerDeps) {
  let busy = $state(false);
  let dialogOpen = false;
  let notice = $state('');
  let error = $state('');

  async function runAction(action: () => Promise<void>) {
    busy = true;
    error = '';
    try {
      await action();
    } catch (e) {
      const msg = String(e);
      error = msg;
      deps.pushToast(msg, 'error');
    } finally {
      busy = false;
    }
  }

  async function pickSavePath(): Promise<string | null> {
    const filters = [{ name: 'Papero Backup', extensions: ['papero-backup'] }];
    const preferred = deps.getSettings()?.backup_path?.trim();
    if (preferred) {
      try {
        return await saveFileDialog({ defaultPath: preferred, filters });
      } catch {
        // Fallback to default filename if stored backup path parent no longer exists
      }
    }
    return await saveFileDialog({
      defaultPath: 'papero-library.papero-backup',
      filters,
    });
  }

  async function createBackup() {
    if (busy || dialogOpen) return;
    error = '';
    dialogOpen = true;
    let outPath: string | null = null;
    try {
      outPath = await pickSavePath();
    } catch (e) {
      const msg = String(e);
      error = msg;
      deps.pushToast(msg, 'error');
      return;
    } finally {
      dialogOpen = false;
    }
    if (!outPath) return;
    await runAction(async () => {
      const rep = await api.createBackup(outPath);
      deps.setSettings(await api.getUiSettings());
      const msg = formatBackupSuccessMsg(deps.getLang(), rep, true);
      notice = msg;
      deps.pushToast(msg, 'success');
    });
  }

  async function updateBackupNow() {
    if (busy || dialogOpen) return;
    await runAction(async () => {
      const rep = await api.updateBackupNow();
      deps.setSettings(await api.getUiSettings());
      const msg = formatBackupSuccessMsg(deps.getLang(), rep, false);
      notice = msg;
      deps.pushToast(msg, 'success');
    });
  }

  async function restoreBackup() {
    if (busy || dialogOpen) return;
    error = '';
    dialogOpen = true;
    let selected: string | string[] | null = null;
    try {
      selected = await openFileDialog({
        multiple: false,
        filters: [{ name: 'Papero Backup', extensions: ['papero-backup'] }],
      });
    } catch (e) {
      const msg = String(e);
      error = msg;
      deps.pushToast(msg, 'error');
      return;
    } finally {
      dialogOpen = false;
    }
    if (typeof selected !== 'string' || !selected) return;
    busy = true;
    error = '';
    try {
      const rep = await api.restoreBackup(selected);
      const lang = deps.getLang();
      const msg =
        lang === 'en'
          ? `Backup verified (${rep.files_restored} files). Restarting Papero to complete restore…`
          : `Backup verificato (${rep.files_restored} file). Riavvio di Papero per completare il ripristino…`;
      notice = msg;
      deps.pushToast(msg, 'success');
    } catch (e) {
      const msg = String(e);
      error = msg;
      deps.pushToast(msg, 'error');
      busy = false;
    }
  }

  async function onBackupUpdatedEvent(rep: BackupReport) {
    try {
      deps.setSettings(await api.getUiSettings());
      const kb = Math.max(1, Math.round(rep.total_bytes / 1024));
      const lang = deps.getLang();
      const msg =
        lang === 'en'
          ? `Backup updated (${rep.files_count} files, ${kb} KB) at ${rep.archive_path}`
          : `Backup aggiornato (${rep.files_count} file, ${kb} KB) in ${rep.archive_path}`;
      notice = msg;
      error = '';
      deps.pushToast(msg, 'success');
    } catch {
      // Ignore transient refresh race
    }
  }

  return {
    get busy() {
      return busy;
    },
    get notice() {
      return notice;
    },
    get error() {
      return error;
    },
    createBackup,
    updateBackupNow,
    restoreBackup,
    onBackupUpdatedEvent,
  };
}
