import { api } from './api';
import type {
  ContentSearchDocResult,
  LlmAnswerResult,
  LlmPromptPreview,
  LlmProvider,
  UiSettingsPayload,
} from './types';

export interface CloudConsentState {
  provider: LlmProvider;
  preview: LlmPromptPreview;
}

export interface LlmControllerDeps {
  getSettings: () => UiSettingsPayload | null;
  setSettings: (next: UiSettingsPayload) => void;
  getSearchResults: () => ContentSearchDocResult[] | null;
  getQuery: () => string;
  getCommittedQuery: () => string;
}

export function createLlmController(deps: LlmControllerDeps) {
  let preview = $state<LlmPromptPreview | null>(null);
  let answer = $state<LlmAnswerResult | null>(null);
  let streamText = $state('');
  let loading = $state(false);
  let error = $state('');
  let cloudConsentModal = $state<CloudConsentState | null>(null);

  let streamSeq = 0;
  let destroyed = false;

  function reset() {
    streamSeq++;
    answer = null;
    streamText = '';
    error = '';
    preview = null;
    cloudConsentModal = null;
    loading = false;
  }

  async function refreshPreview(): Promise<LlmPromptPreview | null> {
    const settings = deps.getSettings();
    const results = deps.getSearchResults();
    const q = deps.getQuery().trim();
    if (!settings || settings.llm_provider === 'disabled' || !results || results.length === 0 || !q) {
      preview = null;
      return null;
    }
    try {
      const p = await api.previewLlmPrompt(q, results);
      if (!destroyed) preview = p;
      return p;
    } catch {
      if (!destroyed) preview = null;
      return null;
    }
  }

  async function executeGenerate() {
    const results = deps.getSearchResults();
    const activeQ = (deps.getCommittedQuery() || deps.getQuery()).trim();
    if (!results || results.length === 0 || !activeQ) return;
    const seq = ++streamSeq;
    loading = true;
    error = '';
    answer = null;
    streamText = '';
    let pendingDelta = '';
    let deltaRaf: number | null = null;
    const flushDelta = () => {
      deltaRaf = null;
      if (destroyed || seq !== streamSeq) return;
      if (pendingDelta) {
        streamText += pendingDelta;
        pendingDelta = '';
      }
    };
    try {
      const ans = await api.generateLlmAnswerStream(activeQ, results, (ev) => {
        if (destroyed || seq !== streamSeq) return;
        if (ev.event === 'delta') {
          pendingDelta += ev.text;
          if (deltaRaf === null) {
            deltaRaf = requestAnimationFrame(flushDelta);
          }
        } else if (ev.event === 'done') {
          if (deltaRaf !== null) cancelAnimationFrame(deltaRaf);
          flushDelta();
          answer = ev.result;
        } else if (ev.event === 'error') {
          if (deltaRaf !== null) cancelAnimationFrame(deltaRaf);
          flushDelta();
          error = ev.message;
        }
      });
      if (destroyed || seq !== streamSeq) return;
      if (deltaRaf !== null) cancelAnimationFrame(deltaRaf);
      flushDelta();
      answer = ans;
    } catch (e) {
      if (!destroyed && seq === streamSeq) {
        error = String(e);
      }
    } finally {
      if (deltaRaf !== null) cancelAnimationFrame(deltaRaf);
      if (!destroyed && seq === streamSeq) {
        loading = false;
      }
    }
  }

  async function generateAnswer() {
    const results = deps.getSearchResults();
    const q = deps.getQuery().trim();
    if (!results || results.length === 0 || !q) return;
    error = '';
    const p = await refreshPreview();
    if (p?.requires_cloud_consent) {
      cloudConsentModal = { provider: p.provider, preview: p };
      return;
    }
    await executeGenerate();
  }

  async function confirmCloudConsent() {
    const modal = cloudConsentModal;
    if (!modal) return;
    await api.acceptLlmCloudConsent(modal.provider);
    const cur = deps.getSettings();
    if (cur) {
      if (modal.provider === 'anthropic') {
        deps.setSettings({ ...cur, llm_consent_anthropic: true });
      } else if (modal.provider === 'openai') {
        deps.setSettings({ ...cur, llm_consent_openai: true });
      } else if (modal.provider === 'gemini') {
        deps.setSettings({ ...cur, llm_consent_gemini: true });
      }
    }
    cloudConsentModal = null;
    await refreshPreview();
    await executeGenerate();
  }

  function dismissCloudConsent() {
    cloudConsentModal = null;
  }

  function destroy() {
    destroyed = true;
    streamSeq++;
  }

  return {
    get preview() {
      return preview;
    },
    get answer() {
      return answer;
    },
    get streamText() {
      return streamText;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get cloudConsentModal() {
      return cloudConsentModal;
    },
    reset,
    refreshPreview,
    generateAnswer,
    confirmCloudConsent,
    dismissCloudConsent,
    destroy,
  };
}
