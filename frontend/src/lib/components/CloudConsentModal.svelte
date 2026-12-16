<script lang="ts">
  import type { Lang } from '../i18n';
  import type { CloudConsentState } from '../llmController.svelte';

  interface Props {
    lang: Lang;
    modal: CloudConsentState;
    onCancel: () => void;
    onConfirm: () => void;
  }

  let { lang, modal, onCancel, onConfirm }: Props = $props();
</script>

<div
  class="consent-backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={lang === 'en' ? 'Cloud LLM Privacy Confirmation' : 'Conferma Privacy Invio LLM Cloud'}
>
  <div class="consent-dialog">
    <h3>
      {lang === 'en'
        ? `First transmission to ${modal.provider.toUpperCase()}`
        : `Primo invio verso ${modal.provider.toUpperCase()}`}
    </h3>
    <p>
      {lang === 'en'
        ? `Papero is about to send ONLY your search query and ${modal.preview.passages_included} retrieved passage snippet(s) (~${modal.preview.estimated_input_tokens} estimated input tokens) to ${modal.provider} (model: ${modal.preview.model ?? '-'}). Full PDF/DjVu files are NEVER uploaded.`
        : `Papero sta per inviare ESCLUSIVAMENTE la tua query e ${modal.preview.passages_included} passaggi estratti (~${modal.preview.estimated_input_tokens} token stimati) a ${modal.provider} (modello: ${modal.preview.model ?? '-'}). I file PDF/DjVu interi NON vengono mai inviati.`}
    </p>
    {#if modal.preview.passages_excluded_cloud > 0}
      <p class="consent-excl">
        {lang === 'en'
          ? `${modal.preview.passages_excluded_cloud} passage(s) from excluded documents/folders were removed before transmission.`
          : `${modal.preview.passages_excluded_cloud} passaggi provenienti da documenti o cartelle esclusi sono già stati rimossi prima dell'invio.`}
      </p>
    {/if}
    {#if modal.provider === 'gemini'}
      <div class="consent-warn">
        <strong>
          {lang === 'en'
            ? 'Important Google Gemini Free Tier Notice:'
            : 'Avviso importante per Google Gemini (Piano Gratuito):'}
        </strong>
        {lang === 'en'
          ? ' Under Google Gemini API Unpaid/Free Tier terms, submitted prompts and outputs may be reviewed and used to improve Google products. On a Paid billing project, API inputs are not used for model training.'
          : ' Nel piano gratuito (Unpaid) della Gemini API, prompt e risposte possono essere revisionati e usati da Google per migliorare i prodotti. Nei progetti con fatturazione attiva (Paid Tier) gli input API non vengono usati per addestramento.'}
      </div>
    {:else}
      <p class="consent-note">
        {lang === 'en'
          ? 'Under commercial API terms, inputs sent via API are not used to train models by default (unlike consumer web plans).'
          : 'Secondo le policy API commerciali, gli input inviati tramite API non vengono usati per addestramento per impostazione predefinita.'}
      </p>
    {/if}
    <div class="consent-actions">
      <button type="button" onclick={onCancel}>
        {lang === 'en' ? 'Cancel' : 'Annulla'}
      </button>
      <button type="button" class="primary" onclick={onConfirm}>
        {lang === 'en' ? 'I understand, send query' : 'Ho capito, invia ora'}
      </button>
    </div>
  </div>
</div>

<style>
  .consent-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(15, 23, 42, 0.58);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 70;
    padding: 16px;
  }
  .consent-dialog {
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
  .consent-dialog h3 {
    margin: 0;
    font-size: 16px;
  }
  .consent-dialog p {
    margin: 0;
    line-height: 1.5;
  }
  .consent-excl {
    font-size: 12px;
    color: var(--accent);
    font-weight: 600;
  }
  .consent-warn {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--warn-soft);
    border: 1px solid var(--warn-border);
    color: var(--warn-text);
    font-size: 12px;
    line-height: 1.45;
  }
  .consent-note {
    font-size: 12px;
    color: var(--text-muted);
  }
  .consent-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
</style>
