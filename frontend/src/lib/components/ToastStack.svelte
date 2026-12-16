<script lang="ts">
  import type { Lang } from '../i18n';
  import Icon from './Icon.svelte';

  export interface ToastItem {
    id: number;
    message: string;
    kind: 'info' | 'success' | 'warn' | 'error';
  }

  interface Props {
    lang?: Lang;
    toasts: ToastItem[];
    onDismiss: (id: number) => void;
    onHoverChange?: (id: number, hovered: boolean) => void;
  }

  let { lang = 'it', toasts, onDismiss, onHoverChange }: Props = $props();

  function iconFor(kind: ToastItem['kind']) {
    switch (kind) {
      case 'success':
        return 'check-circle' as const;
      case 'warn':
        return 'alert-triangle' as const;
      case 'error':
        return 'alert-circle' as const;
      default:
        return 'info' as const;
    }
  }
</script>

{#if toasts.length > 0}
  <div class="toast-stack" role="status" aria-live="polite" aria-atomic="false">
    {#each toasts as toast (toast.id)}
      <div
        class={`toast-card kind-${toast.kind}`}
        role={toast.kind === 'error' ? 'alert' : 'status'}
        onpointerenter={() => onHoverChange?.(toast.id, true)}
        onpointerleave={() => onHoverChange?.(toast.id, false)}
      >
        <span class="toast-icon">
          <Icon name={iconFor(toast.kind)} size={15} />
        </span>
        <span class="toast-msg">{toast.message}</span>
        <button
          type="button"
          class="toast-close"
          aria-label={lang === 'en' ? 'Dismiss notification' : 'Chiudi notifica'}
          onclick={() => onDismiss(toast.id)}
        >
          <Icon name="x" size={12} />
        </button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .toast-stack {
    position: fixed;
    right: 14px;
    bottom: 34px;
    z-index: 120;
    display: flex;
    flex-direction: column;
    gap: 7px;
    max-width: min(380px, calc(100vw - 28px));
    pointer-events: none;
  }

  .toast-card {
    pointer-events: auto;
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 8px 10px 8px 11px;
    border-radius: 9px;
    background: var(--surface-elevated);
    border: 1px solid var(--border);
    border-left: 3px solid var(--accent);
    box-shadow: var(--shadow-md);
    color: var(--text);
    font-size: 12px;
    line-height: 1.38;
    animation: toast-in 0.16s ease-out;
  }

  .toast-card.kind-success {
    border-left-color: var(--success);
  }
  .toast-card.kind-warn {
    border-left-color: var(--warn);
  }
  .toast-card.kind-error {
    border-left-color: var(--danger);
  }

  .toast-icon {
    display: inline-flex;
    align-items: center;
    padding-top: 1px;
    flex-shrink: 0;
    color: var(--accent);
  }
  .toast-card.kind-success .toast-icon {
    color: var(--success);
  }
  .toast-card.kind-warn .toast-icon {
    color: var(--warn);
  }
  .toast-card.kind-error .toast-icon {
    color: var(--danger);
  }

  .toast-msg {
    flex: 1;
    min-width: 0;
    word-break: break-word;
  }

  .toast-close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .toast-close:hover {
    background: var(--bg-muted);
    color: var(--text);
  }

  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }
</style>
