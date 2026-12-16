<script lang="ts">
  import type { Lang } from '../i18n';

  interface Props {
    lang: Lang;
    onResolve: (action: 'save' | 'discard' | 'cancel') => void;
  }

  let { lang, onResolve }: Props = $props();
</script>

<div
  class="unsaved-backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={lang === 'en' ? 'Unsaved Metadata Changes' : 'Modifiche Metadati Non Salvate'}
>
  <div class="unsaved-dialog">
    <h3>
      {lang === 'en'
        ? 'Unsaved changes in the Metadata Inspector'
        : 'Modifiche non salvate nell’Ispettore Metadati'}
    </h3>
    <p>
      {lang === 'en'
        ? 'You have unsaved edits on the current document. Save them before switching, or discard them?'
        : 'Ci sono modifiche non ancora salvate sul documento corrente. Vuoi salvarle prima di cambiare documento o scartarle?'}
    </p>
    <div class="unsaved-actions">
      <button type="button" onclick={() => onResolve('cancel')}>
        {lang === 'en' ? 'Cancel' : 'Annulla'}
      </button>
      <button type="button" onclick={() => onResolve('discard')}>
        {lang === 'en' ? 'Discard changes' : 'Scarta modifiche'}
      </button>
      <button type="button" class="primary" onclick={() => onResolve('save')}>
        {lang === 'en' ? 'Save & switch' : 'Salva e cambia'}
      </button>
    </div>
  </div>
</div>

<style>
  .unsaved-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(15, 23, 42, 0.58);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 70;
    padding: 16px;
  }
  .unsaved-dialog {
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
  .unsaved-dialog h3 {
    margin: 0;
    font-size: 16px;
  }
  .unsaved-dialog p {
    margin: 0;
    line-height: 1.5;
  }
  .unsaved-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
</style>
