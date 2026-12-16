import type { ToastItem } from './components/ToastStack.svelte';

export interface ToastController {
  readonly items: ToastItem[];
  push(message: string, kind?: ToastItem['kind'], durationMs?: number): void;
  dismiss(id: number): void;
  setHover(id: number, hovered: boolean): void;
  destroy(): void;
}

export function createToastState(): ToastController {
  let toasts = $state<ToastItem[]>([]);
  let nextToastId = 1;
  const toastTimers = new Map<number, ReturnType<typeof setTimeout>>();

  function dismiss(id: number) {
    const t = toastTimers.get(id);
    if (t) {
      clearTimeout(t);
      toastTimers.delete(id);
    }
    toasts = toasts.filter((item) => item.id !== id);
  }

  function scheduleDismiss(id: number, ms: number) {
    const prev = toastTimers.get(id);
    if (prev) clearTimeout(prev);
    const timer = setTimeout(() => {
      toastTimers.delete(id);
      toasts = toasts.filter((item) => item.id !== id);
    }, ms);
    toastTimers.set(id, timer);
  }

  function setHover(id: number, hovered: boolean) {
    if (hovered) {
      const prev = toastTimers.get(id);
      if (prev) {
        clearTimeout(prev);
        toastTimers.delete(id);
      }
    } else {
      const found = toasts.find((t) => t.id === id);
      if (found) {
        scheduleDismiss(id, found.kind === 'error' ? 3500 : 2200);
      }
    }
  }

  function push(message: string, kind: ToastItem['kind'] = 'info', durationMs?: number) {
    const trimmed = message.trim();
    if (!trimmed) return;
    // Deduplicate consecutive identical messages by refreshing timer
    const existing = toasts.find((t) => t.message === trimmed && t.kind === kind);
    const ms = durationMs ?? (kind === 'error' ? 6200 : kind === 'warn' ? 4600 : 3600);
    if (existing) {
      scheduleDismiss(existing.id, ms);
      return;
    }
    const id = nextToastId++;
    toasts = [...toasts.slice(-3), { id, message: trimmed, kind }];
    scheduleDismiss(id, ms);
  }

  function destroy() {
    for (const timer of toastTimers.values()) clearTimeout(timer);
    toastTimers.clear();
  }

  return {
    get items() {
      return toasts;
    },
    push,
    dismiss,
    setHover,
    destroy,
  };
}
