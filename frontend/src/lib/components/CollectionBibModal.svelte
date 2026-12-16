<script lang="ts">
  import { tr, type Lang } from '../i18n';
  import type { CollectionView } from '../types';

  interface Props {
    lang: Lang;
    collection: CollectionView;
    busy: boolean;
    error: string;
    onUnlink: () => void;
    onSyncNow: (col: CollectionView) => void;
    onChoosePath: () => void;
    onClose: () => void;
  }

  let {
    lang,
    collection,
    busy,
    error,
    onUnlink,
    onSyncNow,
    onChoosePath,
    onClose,
  }: Props = $props();
</script>

<div
  class="modal-backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={lang === 'en' ? 'Collection .bib Auto-Sync' : 'Sincronizzazione .bib collezione'}
>
  <div class="modal-dialog">
    <h3>
      {lang === 'en'
        ? `Dedicated .bib file — ${collection.name}`
        : `File .bib dedicato — ${collection.name}`}
    </h3>
    <p>
      {lang === 'en'
        ? 'Papero keeps this external .bib file automatically synced whenever you add/remove documents from this collection or edit their metadata (strictly outside source folders).'
        : 'Papero mantiene sincronizzato automaticamente questo file .bib esterno ogni volta che aggiungi/rimuovi documenti da questa collezione o modifichi i loro metadati (sempre fuori dalle cartelle sorgente).'}
    </p>
    {#if collection.bib_sync_enabled && collection.bib_sync_path}
      <p class="modal-path">
        {collection.bib_sync_path}
      </p>
    {:else}
      <p class="modal-note">
        {lang === 'en'
          ? 'No .bib file linked to this collection yet.'
          : 'Nessun file .bib ancora associato a questa collezione.'}
      </p>
    {/if}
    {#if error}
      <div class="modal-warn">{error}</div>
    {/if}
    <div class="modal-actions">
      {#if collection.bib_sync_enabled && collection.bib_sync_path}
        <button type="button" disabled={busy} onclick={onUnlink}>
          {lang === 'en' ? 'Unlink' : 'Scollega'}
        </button>
        <button type="button" disabled={busy} onclick={() => onSyncNow(collection)}>
          {lang === 'en' ? 'Sync now' : 'Sincronizza ora'}
        </button>
      {/if}
      <button type="button" class="primary" disabled={busy} onclick={onChoosePath}>
        {collection.bib_sync_path
          ? lang === 'en'
            ? 'Change .bib file…'
            : 'Cambia file .bib…'
          : lang === 'en'
            ? 'Create / Choose .bib file…'
            : 'Crea / Scegli file .bib…'}
      </button>
      <button type="button" onclick={onClose}>
        {tr(lang, 'close')}
      </button>
    </div>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(15, 23, 42, 0.58);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 70;
    padding: 16px;
  }
  .modal-dialog {
    width: min(520px, 100%);
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 16px 18px;
    box-shadow: 0 20px 55px rgba(0, 0, 0, 0.38);
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 13px;
  }
  .modal-dialog h3 {
    margin: 0;
    font-size: 16px;
  }
  .modal-dialog p {
    margin: 0;
    line-height: 1.5;
  }
  .modal-path {
    font-size: 12px;
    color: var(--accent);
    font-weight: 600;
    word-break: break-all;
  }
  .modal-warn {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--warn-soft);
    border: 1px solid var(--warn-border);
    color: var(--warn-text);
    font-size: 12px;
    line-height: 1.45;
  }
  .modal-note {
    font-size: 12px;
    color: var(--text-muted);
  }
  .modal-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
</style>
