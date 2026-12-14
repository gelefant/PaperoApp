<script lang="ts">
  import { untrack } from 'svelte';
  import { api } from '../api';
  import { tr, type Lang } from '../i18n';
  import { hasMathDelimiters } from '../katexLoader';
  import Icon from './Icon.svelte';
  import type {
    CollectionView,
    DocumentMetadataView,
    DocumentRelationsView,
    ManualMetadataEdit,
    ReadingStatus,
    ResolveOutcome,
    SmartPasteApplyResult,
    TopicClusterView,
  } from '../types';
  import {
    buildManualMetadataEditPayload,
    clearUnlockedFields,
    computeNextLocksOnTouch,
    formatAuthorsForInput,
    hasInspectorFormDiff,
    hasNonEmptyUnlockedFields,
    normalizeInputText,
    type InspectorFormFields,
  } from '../inspectorUtils';
  import MathMarkdown from './MathMarkdown.svelte';

  interface Props {
    lang?: Lang;
    meta: DocumentMetadataView | null;
    selectedFileId?: number | null;
    clusters?: TopicClusterView[];
    collections?: CollectionView[];
    loading: boolean;
    fetchingOnline: boolean;
    lastFetchMessage: string;
    onSave: (edit: ManualMetadataEdit, lockedFields?: string[]) => Promise<void>;
    onFlushSave?: (edit: ManualMetadataEdit, lockedFields?: string[]) => Promise<void>;
    onSaveAndFetch?: (
      edit: ManualMetadataEdit,
      lockedFields: string[],
      overwriteQueryFields?: boolean
    ) => Promise<ResolveOutcome | void>;
    onFetchMetadata: (documentId: number) => Promise<ResolveOutcome | void>;
    onCancelFetch?: () => void;
    onToggleVerified?: (documentId: number, verified: boolean, advanceNext?: boolean) => Promise<void>;
    hasNextUnverified?: boolean;
    onConfirmCandidate: (
      documentId: number,
      candidateId: number,
      overwriteQueryFields?: boolean
    ) => Promise<void>;
    onDismissCandidate: (candidateId: number) => Promise<void>;
    onCopyBibtex: (documentId: number) => Promise<string>;
    onCopyCiteCommand?: (documentId: number) => Promise<string>;
    onApplySmartPaste?: (documentId: number, rawInput: string) => Promise<SmartPasteApplyResult | void>;
    onSetReadingStatus?: (documentId: number, status: ReadingStatus) => Promise<void>;
    onSetStarred?: (documentId: number, starred: boolean) => Promise<void>;
    onAddToCollection?: (collectionId: number, documentId: number) => Promise<void>;
    onRemoveFromCollection?: (collectionId: number, documentId: number) => Promise<void>;
    onSelectRelatedDoc?: (documentId: number) => void;
    onImportAltFormula?: (fileId: number, markdownText: string) => Promise<void>;
    onRunOcr?: (fileId: number) => Promise<void>;
    onConfirmMsc?: (documentId: number, mscCode: string | null) => Promise<void>;
    onRejectMsc?: (documentId: number) => Promise<void>;
    onSetCluster?: (documentId: number, clusterId: number) => Promise<void>;
    onRemoveCluster?: (documentId: number, clusterId: number) => Promise<void>;
    onAddTag?: (documentId: number, tagName: string) => Promise<void>;
    onRemoveTag?: (documentId: number, tagName: string) => Promise<void>;
    onOpenInViewer?: () => void;
    onClose: () => void;
  }

  let {
    lang = 'it',
    meta,
    selectedFileId = null,
    clusters = [],
    collections = [],
    loading,
    fetchingOnline,
    lastFetchMessage,
    onSave,
    onFlushSave,
    onSaveAndFetch,
    onFetchMetadata,
    onCancelFetch,
    onToggleVerified,
    hasNextUnverified = false,
    onConfirmCandidate,
    onDismissCandidate,
    onCopyBibtex,
    onCopyCiteCommand,
    onApplySmartPaste,
    onSetReadingStatus,
    onSetStarred,
    onAddToCollection,
    onRemoveFromCollection,
    onSelectRelatedDoc,
    onImportAltFormula,
    onRunOcr,
    onConfirmMsc,
    onRejectMsc,
    onSetCluster,
    onRemoveCluster,
    onAddTag,
    onRemoveTag,
    onOpenInViewer,
    onClose,
  }: Props = $props();

  let newTagInput = $state('');
  let smartPasteInput = $state('');
  let smartPasteBusy = $state(false);
  let relations = $state.raw<DocumentRelationsView | null>(null);
  let relationsReqSeq = 0;

  let workType = $state('article');
  let title = $state('');
  let authorsText = $state('');
  let yearStr = $state('');
  let journalAbbrev = $state('');
  let journalFull = $state('');
  let booktitle = $state('');
  let series = $state('');
  let volume = $state('');
  let issueNumber = $state('');
  let pages = $state('');
  let edition = $state('');
  let publisher = $state('');
  let address = $state('');
  let doi = $state('');
  let arxivId = $state('');
  let mrNumber = $state('');
  let mrReviewer = $state('');
  let zblNumber = $state('');
  let isbn = $state('');
  let issn = $state('');
  let url = $state('');
  let mscPrimary = $state('');
  let mscSecondaryText = $state('');
  let abstractText = $state('');
  let citationKeyOverride = $state('');
  let tagsText = $state('');
  let excludeFromCloud = $state(false);
  let lockedFields = $state<string[]>([]);
  let locksModified = $state(false);
  let touched = $state<string[]>([]);
  let overwriteQueryFields = $state(true);
  let lastDocId: number | null = null;
  let bibPreview = $state('');
  let copyFeedback = $state('');
  let altFormulaFeedback = $state('');
  let saveFeedback = $state('');
  let saveError = $state('');
  let altFileInput: HTMLInputElement | undefined = $state();
  let saving = $state(false);
  const currentCluster = $derived(
    meta ? (clusters.find((c) => c.document_ids.includes(meta.document_id)) ?? null) : null
  );

  const ANCHOR_LABELS = $derived<Record<string, string>>({
    title: lang === 'en' ? 'Title' : 'Titolo',
    authors: lang === 'en' ? 'Authors' : 'Autori',
    year: lang === 'en' ? 'Year' : 'Anno',
    doi: 'DOI',
    arxiv_id: 'arXiv',
    mr_number: 'MR',
    zbl_number: 'Zbl',
    isbn: 'ISBN',
  });

  const PRIMARY_ANCHOR_KEYS = [
    'title',
    'authors',
    'doi',
    'arxiv_id',
    'mr_number',
    'zbl_number',
    'isbn',
  ];

  const activeLockedAnchors = $derived(
    Object.keys(ANCHOR_LABELS).filter((k) => lockedFields.includes(k))
  );

  async function handleAltFormulaSelected(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || selectedFileId === null || !onImportAltFormula) return;
    const text = await file.text();
    await onImportAltFormula(selectedFileId, text);
    altFormulaFeedback =
      lang === 'en'
        ? `Imported formula text (${file.name}) for hybrid search.`
        : `Importato testo formule (${file.name}) per ricerca ibrida.`;
  }

  $effect(() => {
    if (!meta) {
      untrack(() => {
        lastDocId = null;
      });
      return;
    }
    const nextLocked = meta.manual_locked_fields.filter(
      (f) => f !== 'tags' && f !== 'exclude_from_cloud_llm'
    );
    const isDocSwitch = meta.document_id !== lastDocId;
    const hasUnsavedEdits = untrack(
      () => !isDocSwitch && (touched.length > 0 || locksModified)
    );

    if (!hasUnsavedEdits) {
      workType = meta.work_type || 'article';
      title = meta.title || '';
      authorsText = formatAuthorsForInput(meta.authors);
      yearStr = meta.year !== null && meta.year !== undefined ? String(meta.year) : '';
      journalAbbrev = meta.journal_abbrev ?? '';
      journalFull = meta.journal_full ?? '';
      booktitle = meta.booktitle ?? '';
      series = meta.series ?? '';
      volume = meta.volume ?? '';
      issueNumber = meta.issue_number ?? '';
      pages = meta.pages ?? '';
      edition = meta.edition ?? '';
      publisher = meta.publisher ?? '';
      address = meta.address ?? '';
      doi = meta.doi ?? '';
      arxivId = meta.arxiv_id ?? '';
      mrNumber = meta.mr_number ?? '';
      mrReviewer = meta.mr_reviewer ?? '';
      zblNumber = meta.zbl_number ?? '';
      isbn = meta.isbn ?? '';
      issn = meta.issn ?? '';
      url = meta.url ?? '';
      mscPrimary = meta.msc_primary ?? '';
      mscSecondaryText = meta.msc_secondary.join(', ');
      abstractText = meta.abstract_text ?? '';
      citationKeyOverride = meta.citation_key_override ?? '';
      tagsText = meta.tags.join(', ');
      excludeFromCloud = meta.exclude_from_cloud_llm;
      lockedFields = nextLocked;
      locksModified = false;
      touched = [];
    } else {
      if (!touched.includes('tags')) {
        tagsText = meta.tags.join(', ');
      }
      if (!touched.includes('exclude_from_cloud_llm')) {
        excludeFromCloud = meta.exclude_from_cloud_llm;
      }
      if (!touched.includes('msc_primary')) {
        mscPrimary = meta.msc_primary ?? '';
      }
    }

    if (isDocSwitch) {
      lastDocId = meta.document_id;
      overwriteQueryFields = !nextLocked.includes('title') && !nextLocked.includes('authors');
      saveFeedback = '';
      saveError = '';
      altFormulaFeedback = '';
      copyFeedback = '';
      smartPasteInput = '';
      relations = null;
      const req = ++relationsReqSeq;
      const targetDocId = meta.document_id;
      void api
        .getDocumentRelations(targetDocId)
        .then((rel) => {
          if (req === relationsReqSeq) relations = rel;
        })
        .catch(() => {});
    } else if (!hasUnsavedEdits && (nextLocked.includes('title') || nextLocked.includes('authors'))) {
      overwriteQueryFields = false;
    }
    bibPreview = meta.raw_mrlookup_bibtex ?? '';
  });

  function touch(field: string, currentValue?: string | number | null) {
    saveFeedback = '';
    saveError = '';
    if (!touched.includes(field)) {
      touched = [...touched, field];
    }
    const next = computeNextLocksOnTouch(
      lockedFields,
      field,
      overwriteQueryFields,
      currentValue
    );
    lockedFields = next.lockedFields;
    if (next.modified) {
      locksModified = true;
    }
  }

  function isLocked(field: string): boolean {
    return lockedFields.includes(field);
  }

  function toggleLock(field: string) {
    saveFeedback = '';
    saveError = '';
    if (lockedFields.includes(field)) {
      lockedFields = lockedFields.filter((f) => f !== field);
    } else {
      lockedFields = [...lockedFields, field];
      if (field === 'title' || field === 'authors') {
        overwriteQueryFields = false;
      }
    }
    locksModified = true;
  }

  function handleOverwriteToggle() {
    if (overwriteQueryFields) {
      const next = lockedFields.filter((f) => f !== 'title' && f !== 'authors');
      if (next.length !== lockedFields.length) {
        lockedFields = next;
        locksModified = true;
      }
    } else {
      const next = [...lockedFields];
      let changed = false;
      if (title.trim() && !next.includes('title')) {
        next.push('title');
        changed = true;
      }
      if (authorsText.trim() && !next.includes('authors')) {
        next.push('authors');
        changed = true;
      }
      if (changed) {
        lockedFields = next;
        locksModified = true;
      }
    }
  }

  function unlockAllFields() {
    saveFeedback = '';
    saveError = '';
    lockedFields = [];
    locksModified = true;
  }

  function getFormFields(): InspectorFormFields {
    return {
      workType,
      title,
      authorsText,
      yearStr,
      journalAbbrev,
      journalFull,
      booktitle,
      series,
      volume,
      issueNumber,
      pages,
      edition,
      publisher,
      address,
      doi,
      arxivId,
      mrNumber,
      mrReviewer,
      zblNumber,
      isbn,
      issn,
      url,
      mscPrimary,
      mscSecondaryText,
      abstractText,
      citationKeyOverride,
      tagsText,
      excludeFromCloud,
      touched,
    };
  }

  const hasClearableUnlocked = $derived(
    meta !== null && hasNonEmptyUnlockedFields(getFormFields(), lockedFields)
  );

  function handleClearUnlockedFields() {
    if (!meta) return;
    const { next, clearedFields } = clearUnlockedFields(getFormFields(), lockedFields);
    if (clearedFields.length === 0) return;
    authorsText = next.authorsText;
    yearStr = String(next.yearStr ?? '');
    journalAbbrev = next.journalAbbrev;
    journalFull = next.journalFull;
    booktitle = next.booktitle;
    series = next.series;
    volume = next.volume;
    issueNumber = next.issueNumber;
    pages = next.pages;
    edition = next.edition;
    publisher = next.publisher;
    address = next.address;
    doi = next.doi;
    arxivId = next.arxivId;
    mrNumber = next.mrNumber;
    mrReviewer = next.mrReviewer;
    zblNumber = next.zblNumber;
    isbn = next.isbn;
    issn = next.issn;
    url = next.url;
    mscPrimary = next.mscPrimary;
    mscSecondaryText = next.mscSecondaryText;
    abstractText = next.abstractText;
    touched = next.touched;
    saveError = '';
    saveFeedback =
      lang === 'en'
        ? `Cleared ${clearedFields.length} unlocked field(s): press Save (⌘S) or ✓ to confirm.`
        : `Svuotati ${clearedFields.length} campi non bloccati: premi Salva (⌘S) o ✓ per confermare.`;
  }

  function buildEditPayload(allowEmptyTitle = false): ManualMetadataEdit | null {
    if (!meta) return null;
    const res = buildManualMetadataEditPayload(meta, getFormFields(), allowEmptyTitle);
    if (!res.ok) {
      saveError = res.error;
      return null;
    }
    return res.payload;
  }

  function hasUnsavedFormDiff(): boolean {
    if (!meta) return false;
    return hasInspectorFormDiff(meta, getFormFields(), locksModified);
  }

  export function hasUnsavedChanges(): boolean {
    return hasUnsavedFormDiff();
  }

  function computeEffectiveSaveLocks(): string[] {
    const saveLocks = [...lockedFields];
    const titleChanged =
      touched.includes('title') || (meta !== null && title.trim() !== (meta.title ?? '').trim());
    const authorsChanged =
      touched.includes('authors') ||
      (meta !== null && authorsText.trim() !== formatAuthorsForInput(meta.authors).trim());
    if (titleChanged && title.trim() && !saveLocks.includes('title')) {
      saveLocks.push('title');
    }
    if (authorsChanged && authorsText.trim() && !saveLocks.includes('authors')) {
      saveLocks.push('authors');
    }
    return saveLocks;
  }

  export async function savePendingIfForDoc(docId: number): Promise<boolean> {
    if (!meta || meta.document_id !== docId) return true;
    if (!hasUnsavedFormDiff()) return true;
    saveError = '';
    const payload = buildEditPayload(false);
    if (!payload) return false;
    const saveLocks = computeEffectiveSaveLocks();
    await (onFlushSave ?? onSave)(payload, saveLocks);
    lockedFields = saveLocks;
    if (saveLocks.includes('title') || saveLocks.includes('authors')) {
      overwriteQueryFields = false;
    }
    touched = [];
    locksModified = false;
    return true;
  }

  export async function triggerSave(): Promise<boolean> {
    if (!meta || saving) return false;
    saveError = '';
    saveFeedback = '';
    const payload = buildEditPayload(false);
    if (!payload) return false;
    if (fetchingOnline && onCancelFetch) {
      onCancelFetch();
    }
    const saveLocks = computeEffectiveSaveLocks();
    saving = true;
    try {
      await onSave(payload, saveLocks);
      lockedFields = saveLocks;
      if (saveLocks.includes('title') || saveLocks.includes('authors')) {
        overwriteQueryFields = false;
      }
      touched = [];
      locksModified = false;
      saveFeedback = lang === 'en' ? 'Metadata saved.' : 'Metadati salvati.';
      return true;
    } catch (err) {
      saveError =
        lang === 'en'
          ? `Failed saving metadata: ${String(err)}`
          : `Errore salvataggio metadati: ${String(err)}`;
      return false;
    } finally {
      saving = false;
    }
  }

  async function handleSave(e: Event) {
    e.preventDefault();
    await triggerSave();
  }

  async function handleGuidedFetchClick() {
    if (!meta) return;
    saveError = '';
    saveFeedback = '';
    const cleanedYear = normalizeInputText(yearStr);
    let nextLocks = [...lockedFields];
    if (overwriteQueryFields) {
      nextLocks = nextLocks.filter((f) => f !== 'title' && f !== 'authors');
      if (cleanedYear && touched.includes('year') && !nextLocks.includes('year')) {
        nextLocks.push('year');
      }
    } else {
      const hasPrimaryAnchor = nextLocks.some((f) => PRIMARY_ANCHOR_KEYS.includes(f));
      if (!hasPrimaryAnchor) {
        if (title.trim()) nextLocks.push('title');
        if (authorsText.trim()) nextLocks.push('authors');
        if (cleanedYear && touched.includes('year')) nextLocks.push('year');
      }
    }
    const payload = buildEditPayload(true);
    if (!payload) return;
    lockedFields = nextLocks;
    saving = true;
    try {
      if (onSaveAndFetch) {
        await onSaveAndFetch(payload, nextLocks, overwriteQueryFields);
      } else {
        await onSave(payload, nextLocks);
        await onFetchMetadata(meta.document_id);
      }
      touched = [];
      locksModified = false;
    } catch (err) {
      saveError =
        lang === 'en'
          ? `Metadata save/lookup error: ${String(err)}`
          : `Errore salvataggio/ricerca metadati: ${String(err)}`;
    } finally {
      saving = false;
    }
  }

  async function handleTopFetchClick() {
    if (!meta) return;
    saveError = '';
    saveFeedback = '';
    const docId = meta.document_id;
    if (hasUnsavedFormDiff()) {
      const payload = buildEditPayload(false);
      if (!payload) return;
      const saveLocks = computeEffectiveSaveLocks();
      try {
        await onSave(payload, saveLocks);
      } catch (err) {
        saveError =
          lang === 'en'
            ? `Failed saving metadata: ${String(err)}`
            : `Errore salvataggio metadati: ${String(err)}`;
        return;
      }
      lockedFields = saveLocks;
      if (saveLocks.includes('title') || saveLocks.includes('authors')) {
        overwriteQueryFields = false;
      }
      touched = [];
      locksModified = false;
    }
    await onFetchMetadata(docId);
  }

  async function handleToggleVerifiedClick(advanceNext = false) {
    if (!meta || !onToggleVerified) return;
    saveError = '';
    saveFeedback = '';
    const docId = meta.document_id;
    const nextState = advanceNext ? true : !meta.metadata_verified;
    saving = true;
    try {
      await onToggleVerified(docId, nextState, advanceNext);
    } catch (err) {
      saveError =
        lang === 'en'
          ? `Failed confirming metadata: ${String(err)}`
          : `Errore conferma metadati: ${String(err)}`;
    } finally {
      saving = false;
    }
  }

  async function handleCopyBibtexClick() {
    if (!meta) return;
    const bib = await onCopyBibtex(meta.document_id);
    bibPreview = bib;
    try {
      await navigator.clipboard.writeText(bib);
      copyFeedback = lang === 'en' ? 'BibTeX copied!' : 'BibTeX copiato!';
    } catch {
      copyFeedback =
        lang === 'en'
          ? 'BibTeX generated (select and copy below)'
          : 'BibTeX generato (seleziona e copia qui sotto)';
    }
  }

  async function handleCopyCiteClick() {
    if (!meta) return;
    try {
      const cmd = onCopyCiteCommand
        ? await onCopyCiteCommand(meta.document_id)
        : (await api.getDocumentCiteKey(meta.document_id)).cite_command;
      await navigator.clipboard.writeText(cmd);
      copyFeedback = lang === 'en' ? `Copied ${cmd}` : `Copiato ${cmd}`;
    } catch (e) {
      saveError =
        lang === 'en' ? `Error copying \\cite: ${String(e)}` : `Errore copia \\cite: ${String(e)}`;
    }
  }

  async function handleSmartPasteSubmit(e?: Event) {
    e?.preventDefault();
    if (!meta || !onApplySmartPaste || !smartPasteInput.trim() || smartPasteBusy) return;
    smartPasteBusy = true;
    saveError = '';
    saveFeedback = '';
    try {
      touched = [];
      locksModified = false;
      const res = await onApplySmartPaste(meta.document_id, smartPasteInput.trim());
      smartPasteInput = '';
      if (res?.summary) {
        saveFeedback = res.summary;
      }
    } catch (err) {
      saveError = String(err);
    } finally {
      smartPasteBusy = false;
    }
  }

  async function handleApplyPublishedNotice() {
    if (!meta || !onApplySmartPaste || !relations?.published_notice) return;
    const pub = relations.published_notice;
    const raw = pub.doi ? `https://doi.org/${pub.doi}` : pub.mr_number ? `MR${pub.mr_number}` : '';
    if (!raw) return;
    smartPasteInput = raw;
    await handleSmartPasteSubmit();
  }

  const docCollections = $derived(
    meta ? collections.filter((c) => (meta.collection_ids ?? []).includes(c.id)) : []
  );
  const availableCollections = $derived(
    meta ? collections.filter((c) => !(meta.collection_ids ?? []).includes(c.id)) : []
  );
  const totalRelationsCount = $derived(
    (relations?.similar.length ?? 0) +
      (relations?.cites.length ?? 0) +
      (relations?.cited_by.length ?? 0)
  );
</script>

<aside class="inspector">
  <div class="inspector-header">
    <strong>{tr(lang, 'inspectorTitle')}</strong>
    <button type="button" class="close-btn" onclick={onClose} title={tr(lang, 'close')} aria-label={tr(lang, 'close')}>
      <Icon name="x" size={14} />
    </button>
  </div>

  {#if loading}
    <div class="status-msg">{lang === 'en' ? 'Loading metadata…' : 'Caricamento metadati…'}</div>
  {:else if !meta}
    <div class="status-msg">
      {lang === 'en'
        ? 'Select a document from the catalog to inspect or edit its metadata.'
        : 'Seleziona un documento dalla lista per visualizzare o modificare i metadati.'}
    </div>
  {:else}
    <div class="action-bar">
      {#if selectedFileId !== null && onOpenInViewer}
        <button type="button" onclick={onOpenInViewer}>
          {tr(lang, 'openInViewerBtn')}
        </button>
      {/if}
      <button
        type="button"
        class="primary"
        disabled={fetchingOnline || saving || meta.metadata_verified}
        onclick={handleTopFetchClick}
        title={meta.metadata_verified
          ? lang === 'en'
            ? 'Verified metadata: uncheck ✓ before running online lookup'
            : 'Metadati confermati: rimuovi la spunta ✓ prima di avviare la ricerca online'
          : lang === 'en'
            ? 'Lookup/update metadata respecting locked fields'
            : 'Cerca/aggiorna metadati rispettando i campi bloccati'}
      >
        {fetchingOnline ? tr(lang, 'searchingBtn') : tr(lang, 'refreshMetadataBtn')}
      </button>
      {#if fetchingOnline && onCancelFetch}
        <button
          type="button"
          class="mini-no"
          onclick={onCancelFetch}
          title={lang === 'en' ? 'Cancel active online lookup' : 'Interrompi subito la ricerca online in corso'}
        >
          <Icon name="x" size={12} />
          <span>{tr(lang, 'stopBtn')}</span>
        </button>
      {/if}
      <button type="button" onclick={handleCopyBibtexClick}>
        {tr(lang, 'copyBibtexBtn')}
      </button>
      <button
        type="button"
        title={lang === 'en' ? 'Copy disambiguated \\cite{key} to clipboard' : 'Copia subito \\cite{chiave} negli appunti'}
        onclick={handleCopyCiteClick}
      >
        {tr(lang, 'copyCiteBtn')}
      </button>
      {#if selectedFileId !== null && onImportAltFormula}
        <button
          type="button"
          title={lang === 'en'
            ? 'Import LaTeX/Markdown text generated by Nougat or Marker without modifying your source folder'
            : 'Importa testo LaTeX/Markdown generato da Nougat o Marker senza modificare la cartella sorgente'}
          onclick={() => altFileInput?.click()}
        >
          {lang === 'en' ? 'Import LaTeX (.mmd/.md)' : 'Importa LaTeX (.mmd/.md)'}
        </button>
        <input
          bind:this={altFileInput}
          type="file"
          accept=".mmd,.md,.tex"
          style="display:none"
          onchange={handleAltFormulaSelected}
        />
      {/if}
      {#if selectedFileId !== null && onRunOcr}
        <button
          type="button"
          title={lang === 'en'
            ? 'Run Tesseract OCR on scanned files (original file is never modified)'
            : 'Esegui OCR con Tesseract su file scansionati (originale mai modificato)'}
          onclick={() => onRunOcr(selectedFileId)}
        >
          {lang === 'en' ? 'Run OCR' : 'Esegui OCR'}
        </button>
      {/if}
    </div>

    {#if saveError}
      <div class="error-notice" role="alert">{saveError}</div>
    {/if}
    {#if saveFeedback}
      <div class="notice">{saveFeedback}</div>
    {/if}
    {#if lastFetchMessage}
      <div class="notice">{lastFetchMessage}</div>
    {/if}
    {#if copyFeedback}
      <div class="notice">{copyFeedback}</div>
    {/if}
    {#if altFormulaFeedback}
      <div class="notice">{altFormulaFeedback}</div>
    {/if}

    <!-- Smart Paste: DOI / arXiv / MR / ISBN / URL / BibTeX (NO thumbnails!) -->
    {#if onApplySmartPaste}
      <form class="smart-paste-bar" onsubmit={handleSmartPasteSubmit}>
        <input
          type="text"
          class="smart-paste-input"
          placeholder={tr(lang, 'smartPastePlaceholder')}
          disabled={smartPasteBusy || fetchingOnline}
          bind:value={smartPasteInput}
        />
        <button
          type="submit"
          class="smart-paste-btn"
          disabled={smartPasteBusy || fetchingOnline || !smartPasteInput.trim()}
        >
          {smartPasteBusy ? '…' : lang === 'en' ? 'Apply' : 'Applica'}
        </button>
      </form>
    {/if}

    <!-- Reading status & Star -->
    {#if onSetReadingStatus || onSetStarred}
      <div class="reading-row">
        {#if onSetReadingStatus}
          <select
            class="reading-select"
            aria-label={lang === 'en' ? 'Reading status' : 'Stato lettura'}
            value={meta.reading_status ?? 'unread'}
            onchange={(e) =>
              onSetReadingStatus(
                meta.document_id,
                (e.currentTarget as HTMLSelectElement).value as ReadingStatus
              )}
          >
            <option value="unread">{tr(lang, 'statusUnread')}</option>
            <option value="reading">{tr(lang, 'statusReading')}</option>
            <option value="read">{tr(lang, 'statusRead')}</option>
          </select>
        {/if}
        {#if onSetStarred}
          <button
            type="button"
            class="star-toggle-btn"
            class:starred={Boolean(meta.is_starred)}
            onclick={() => onSetStarred(meta.document_id, !meta.is_starred)}
          >
            <Icon name={meta.is_starred ? 'star-filled' : 'star'} size={13} />
            <span>
              {meta.is_starred
                ? lang === 'en'
                  ? 'Starred'
                  : 'Preferito'
                : lang === 'en'
                  ? 'Star'
                  : 'Preferito'}
            </span>
          </button>
        {/if}
      </div>
    {/if}

    <!-- Preprint published version badge -->
    {#if relations?.published_notice}
      <div class="pub-notice-banner">
        <div class="pub-notice-text">
          <strong>{tr(lang, 'preprintPublishedTitle')}:</strong>
          {#if relations.published_notice.journal}{relations.published_notice.journal}{/if}
          {#if relations.published_notice.year} ({relations.published_notice.year}){/if}
          {#if relations.published_notice.doi} · DOI {relations.published_notice.doi}{/if}
          {#if relations.published_notice.mr_number} · MR{relations.published_notice.mr_number}{/if}
        </div>
        {#if onApplySmartPaste && (relations.published_notice.doi || relations.published_notice.mr_number)}
          <button
            type="button"
            class="mini-ok"
            disabled={smartPasteBusy}
            onclick={handleApplyPublishedNotice}
          >
            {lang === 'en' ? 'Update' : 'Aggiorna'}
          </button>
        {/if}
      </div>
    {/if}

    <!-- Collections assignment -->
    {#if collections.length > 0 && onAddToCollection && onRemoveFromCollection}
      <div class="tax-box">
        <span class="tax-label">{tr(lang, 'collectionsSection')}</span>
        {#if docCollections.length > 0}
          <div class="tag-chips">
            {#each docCollections as c (c.id)}
              <span class="tag-chip">
                {c.name}
                <button
                  type="button"
                  aria-label={lang === 'en'
                    ? `Remove from collection ${c.name}`
                    : `Rimuovi da collezione ${c.name}`}
                  onclick={() => onRemoveFromCollection(c.id, meta.document_id)}
                >
                  ×
                </button>
              </span>
            {/each}
          </div>
        {/if}
        {#if availableCollections.length > 0}
          <select
            value=""
            onchange={async (e) => {
              const cid = Number((e.currentTarget as HTMLSelectElement).value);
              (e.currentTarget as HTMLSelectElement).value = '';
              if (cid > 0) await onAddToCollection(cid, meta.document_id);
            }}
          >
            <option value="">
              {lang === 'en' ? '+ Add to collection…' : '+ Aggiungi a collezione…'}
            </option>
            {#each availableCollections as c (c.id)}
              <option value={String(c.id)}>{c.name}</option>
            {/each}
          </select>
        {/if}
      </div>
    {/if}

    {#if meta.msc_primary && meta.msc_primary_status === 'proposed' && onConfirmMsc && onRejectMsc}
      <div class="proposal-banner">
        <span>
          {lang === 'en' ? 'Proposed MSC (k-NN):' : 'Proposta MSC (k-NN):'}
          <strong>{meta.msc_primary}</strong>
        </span>
        <div class="prop-actions">
          <button
            type="button"
            class="mini-ok"
            onclick={() => onConfirmMsc(meta.document_id, meta.msc_primary)}
          >
            {lang === 'en' ? 'Confirm' : 'Conferma'}
          </button>
          <button
            type="button"
            class="mini-no"
            onclick={() => onRejectMsc(meta.document_id)}
          >
            {lang === 'en' ? 'Reject' : 'Rifiuta'}
          </button>
        </div>
      </div>
    {/if}

    {#if clusters.length > 0 && onSetCluster && onRemoveCluster}
      <div class="tax-box">
        <span class="tax-label">{tr(lang, 'clustersSection')}</span>
        <select
          value={currentCluster ? String(currentCluster.id) : ''}
          onchange={async (e) => {
            const val = (e.currentTarget as HTMLSelectElement).value;
            if (!val) {
              if (currentCluster) {
                await onRemoveCluster(meta.document_id, currentCluster.id);
              }
            } else {
              await onSetCluster(meta.document_id, Number(val));
            }
          }}
        >
          <option value="">{lang === 'en' ? '— No cluster —' : '— Nessun gruppo —'}</option>
          {#each clusters as cl (cl.id)}
            <option value={String(cl.id)}>{cl.label} ({cl.document_count})</option>
          {/each}
        </select>
      </div>
    {/if}

    {#if onAddTag && onRemoveTag}
      <div class="tax-box">
        <span class="tax-label">{lang === 'en' ? 'Quick Tags' : 'Tag rapidi'}</span>
        <div class="tag-chips">
          {#each meta.tags as t (t)}
            <span class="tag-chip">
              #{t}
              <button
                type="button"
                aria-label={lang === 'en' ? `Remove tag ${t}` : `Rimuovi tag ${t}`}
                onclick={() => onRemoveTag(meta.document_id, t)}
              >
                ×
              </button>
            </span>
          {/each}
        </div>
        <div class="tag-add-row">
          <input
            type="text"
            placeholder={lang === 'en' ? 'New tag…' : 'Nuovo tag…'}
            bind:value={newTagInput}
            onkeydown={async (e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                const name = newTagInput.trim();
                if (name) {
                  await onAddTag(meta.document_id, name);
                  newTagInput = '';
                }
              }
            }}
          />
          <button
            type="button"
            onclick={async () => {
              const name = newTagInput.trim();
              if (name) {
                await onAddTag(meta.document_id, name);
                newTagInput = '';
              }
            }}
          >
            + Tag
          </button>
        </div>
      </div>
    {/if}

    {#if onToggleVerified}
      <div class="verify-banner" class:verified={meta.metadata_verified}>
        <button
          type="button"
          class="verify-main-btn"
          class:verified={meta.metadata_verified}
          disabled={saving}
          onclick={() => handleToggleVerifiedClick(false)}
          title={meta.metadata_verified
            ? lang === 'en'
              ? 'Click to remove metadata verification check'
              : 'Clicca per rimuovere il check di controllo metadati'
            : lang === 'en'
              ? 'Save edits and mark metadata as checked and verified'
              : 'Salva eventuali modifiche e segna subito i metadati come controllati e corretti'}
        >
          <span class="verify-box">
            {#if meta.metadata_verified}
              <Icon name="check" size={11} strokeWidth={2.5} />
            {/if}
          </span>
          <span>
            {meta.metadata_verified
              ? lang === 'en'
                ? 'Metadata checked & verified'
                : 'Metadati controllati e corretti'
              : lang === 'en'
                ? 'Mark metadata as checked'
                : 'Segna metadati come controllati'}
          </span>
        </button>
        {#if !meta.metadata_verified && hasNextUnverified}
          <button
            type="button"
            class="verify-next-btn"
            disabled={saving}
            onclick={() => handleToggleVerifiedClick(true)}
            title={lang === 'en'
              ? 'Mark this document as verified and advance to the next unchecked item'
              : 'Segna questo documento come controllato e passa subito al prossimo non checkato'}
          >
            <Icon name="check" size={12} strokeWidth={2.3} />
            <span>{lang === 'en' ? '+ Next →' : '+ Prossimo →'}</span>
          </button>
        {/if}
      </div>
      {#if meta.metadata_verified}
        <div class="verify-lock-note">
          <Icon name="lock" size={12} />
          <span>
            {lang === 'en'
              ? 'Metadata verified: automatic lookups will not modify it (uncheck to search again).'
              : 'Metadati confermati: la ricerca automatica non li modificherà (rimuovi la spunta per cercare di nuovo).'}
          </span>
        </div>
      {/if}
    {/if}

    <div class="source-row">
      <span>
        {lang === 'en' ? 'Source:' : 'Fonte:'}
        <strong>{meta.metadata_source ?? (lang === 'en' ? 'local/heuristic' : 'locale/euristica')}</strong>
      </span>
      <div class="lock-summary">
        {#if lockedFields.length > 0}
          <span class="lock-pill" title={lockedFields.join(', ')}>
            <Icon name="lock" size={11} />
            <span>
              {lockedFields.length}
              {lang === 'en' ? 'locked' : lockedFields.length === 1 ? 'bloccato' : 'bloccati'}
            </span>
          </span>
          <button
            type="button"
            class="unlock-all-btn"
            onclick={unlockAllFields}
            title={lang === 'en'
              ? 'Unlock all fields so online lookup can update them'
              : 'Sblocca tutti i campi per consentirne la sovrascrittura'}
          >
            {lang === 'en' ? 'Unlock all' : 'Sblocca tutti'}
          </button>
        {/if}
        {#if hasClearableUnlocked}
          <button
            type="button"
            class="unlock-all-btn clear-unlocked-btn"
            onclick={handleClearUnlockedFields}
            title={lang === 'en'
              ? 'Clear all unlocked fields while keeping locked fields intact'
              : 'Svuota tutti i campi non bloccati lasciando intatti i campi bloccati'}
          >
            {lang === 'en' ? 'Clear unlocked' : 'Pulisci non bloccati'}
          </button>
        {/if}
      </div>
    </div>

    {#if meta.metadata_license_note || meta.metadata_source === 'zbmath'}
      <div class="license-banner">
        {meta.metadata_license_note ?? 'Metadata via zbMATH Open (CC-BY-SA 4.0)'}
      </div>
    {/if}

    {#if meta.pending_candidates.length > 0}
      <section class="candidates-box">
        <div class="cand-box-header">
          <strong>
            {lang === 'en'
              ? `Ambiguous candidates (${meta.pending_candidates.length})`
              : `Candidati ambigui (${meta.pending_candidates.length})`}
          </strong>
          <button
            type="button"
            class="mini-no"
            disabled={saving}
            onclick={() => handleToggleVerifiedClick(false)}
            title={lang === 'en'
              ? 'Dismiss these candidates, keep your Title/Authors, and mark metadata verified'
              : 'Ignora questi candidati errati, mantieni il tuo Titolo/Autore e segna i metadati come controllati'}
          >
            <Icon name="check" size={12} />
            <span>{lang === 'en' ? 'Keep my data' : 'Tieni i miei dati'}</span>
          </button>
        </div>
        {#each meta.pending_candidates as cand (cand.id)}
          {@const venue =
            cand.record.booktitle || cand.record.journal_abbrev || cand.record.journal_full}
          {@const typeLabel =
            cand.record.work_type === 'inproceedings'
              ? lang === 'en'
                ? 'Proceedings'
                : 'Atti'
              : cand.record.work_type === 'incollection'
                ? lang === 'en'
                  ? 'Chapter'
                  : 'Capitolo'
                : cand.record.work_type === 'book'
                  ? lang === 'en'
                    ? 'Book'
                    : 'Libro'
                  : cand.record.work_type === 'phdthesis'
                    ? lang === 'en'
                      ? 'Thesis'
                      : 'Tesi'
                    : cand.record.work_type === 'misc'
                      ? 'Preprint'
                      : lang === 'en'
                        ? 'Article'
                        : 'Articolo'}
          <div class="cand-card">
            <div class="cand-head">
              <span class="cand-source">{cand.source} · {typeLabel}</span>
              <span class="cand-score">{Math.round(cand.match_score * 100)}%</span>
            </div>
            <div class="cand-title">{cand.record.title}</div>
            <div class="cand-sub">
              {cand.record.authors.map((a) => a.family_name).join(', ')}
              {#if cand.record.year} · {cand.record.year}{/if}
              {#if venue} · {venue}{/if}
              {#if cand.record.pages} · pp. {cand.record.pages}{/if}
              {#if cand.record.mr_number} · MR{cand.record.mr_number}{/if}
              {#if cand.record.doi} · DOI {cand.record.doi}{/if}
            </div>
            <div class="cand-actions">
              <button
                type="button"
                class="primary"
                onclick={() => {
                  touched = [];
                  locksModified = false;
                  onConfirmCandidate(meta.document_id, cand.id, overwriteQueryFields);
                }}
              >
                {lang === 'en' ? 'Confirm' : 'Conferma'}
              </button>
              <button type="button" onclick={() => onDismissCandidate(cand.id)}>
                {lang === 'en' ? 'Dismiss' : 'Ignora'}
              </button>
            </div>
          </div>
        {/each}
      </section>
    {/if}

    {#snippet fieldHead(label: string, field: string)}
      <div class="field-head">
        <span class="field-label">{label}</span>
        <button
          type="button"
          class="lock-toggle"
          class:locked={isLocked(field)}
          onclick={() => toggleLock(field)}
          title={isLocked(field)
            ? lang === 'en'
              ? 'Locked field: will not be overwritten by lookups. Click to unlock.'
              : 'Campo bloccato: non verrà sovrascritto dalla ricerca. Clicca per sbloccare.'
            : lang === 'en'
              ? 'Unlocked field: may be filled by automatic lookup. Click to lock.'
              : 'Campo libero: verrà compilato dalla ricerca automatica. Clicca per bloccare.'}
        >
          <Icon name={isLocked(field) ? 'lock' : 'unlock'} size={12} />
        </button>
      </div>
    {/snippet}

    <form class="fields-form" onsubmit={handleSave}>
      <div class="field-group">
        {@render fieldHead(lang === 'en' ? 'Type' : 'Tipo', 'work_type')}
        <select bind:value={workType} onchange={() => touch('work_type', workType)}>
          <option value="article">{lang === 'en' ? 'Article (@article)' : 'Articolo (@article)'}</option>
          <option value="book">{lang === 'en' ? 'Book (@book)' : 'Libro (@book)'}</option>
          <option value="incollection">
            {lang === 'en' ? 'Chapter / Collection (@incollection)' : 'Capitolo / Raccolta (@incollection)'}
          </option>
          <option value="inproceedings">{lang === 'en' ? 'Proceedings (@inproceedings)' : 'Atti (@inproceedings)'}</option>
          <option value="phdthesis">{lang === 'en' ? 'PhD Thesis (@phdthesis)' : 'Tesi (@phdthesis)'}</option>
          <option value="misc">{lang === 'en' ? 'Other / Preprint (@misc)' : 'Altro / Preprint (@misc)'}</option>
        </select>
      </div>

      <div class="field-group">
        {@render fieldHead(lang === 'en' ? 'Title' : 'Titolo', 'title')}
        <textarea rows="2" bind:value={title} oninput={() => touch('title', title)}></textarea>
      </div>

      <div class="field-group">
        {@render fieldHead(
          lang === 'en' ? 'Authors (Family, Given; …)' : 'Autori (Cognome, Nome; …)',
          'authors'
        )}
        <input type="text" bind:value={authorsText} oninput={() => touch('authors', authorsText)} />
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Year' : 'Anno', 'year')}
          <input
            type="text"
            inputmode="numeric"
            placeholder={lang === 'en' ? 'e.g. 2002' : 'es. 2002'}
            bind:value={yearStr}
            oninput={() => touch('year', yearStr)}
          />
        </div>
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Pages' : 'Pagine', 'pages')}
          <input
            type="text"
            placeholder={lang === 'en' ? 'e.g. 577--685' : 'es. 577--685'}
            bind:value={pages}
            oninput={() => touch('pages', pages)}
          />
        </div>
      </div>

      <div class="guided-box">
        <div class="guided-info">
          {#if overwriteQueryFields}
            <span>
              {#if lang === 'en'}
                Enter words from the <strong>Title</strong> (even partial or without subtitle) and/or <strong>Authors</strong>: Papero will fetch the complete official record online.
              {:else}
                Scrivi parole del <strong>Titolo</strong> (anche parziali o senza sottotitolo) e/o <strong>Autori</strong>: Papero cercherà il record completo online.
              {/if}
            </span>
          {:else if activeLockedAnchors.length > 0}
            <span>
              {lang === 'en' ? 'Locked guide:' : 'Guida bloccata:'}
              <strong>{activeLockedAnchors.map((k) => ANCHOR_LABELS[k]).join(', ')}</strong>
            </span>
          {:else}
            <span>
              {#if lang === 'en'}
                Enter <strong>Title</strong> and/or <strong>Authors</strong> above: they will be locked and the remaining fields fetched online.
              {:else}
                Scrivi <strong>Titolo</strong> e/o <strong>Autori</strong> qui sopra: verranno bloccati e il resto sarà cercato online.
              {/if}
            </span>
          {/if}
        </div>
        <label class="guided-overwrite-row">
          <input
            type="checkbox"
            bind:checked={overwriteQueryFields}
            onchange={handleOverwriteToggle}
          />
          <span>
            {lang === 'en'
              ? 'Also overwrite Title & Authors with official metadata found'
              : 'Sovrascrivi anche Titolo e Autori con i dati ufficiali trovati'}
          </span>
        </label>
        <button
          type="button"
          class="guided-btn"
          disabled={saving || fetchingOnline || meta.metadata_verified || (!title.trim() && !authorsText.trim() && activeLockedAnchors.length === 0)}
          onclick={handleGuidedFetchClick}
          title={lang === 'en'
            ? 'Search by title keywords and/or author; when checked above, also updates Title, Authors, and official BibTeX'
            : "Cerca per parole contenute nel titolo (anche senza sottotitolo o con ':' / '-') e/o per autore; se la spunta sopra è attiva aggiorna anche titolo, autori e BibTeX ufficiale"}
        >
          {#if fetchingOnline}
            <span>{lang === 'en' ? 'Searching…' : 'Ricerca in corso…'}</span>
          {:else}
            <Icon name="search" size={13} />
            <span>
              {overwriteQueryFields
                ? lang === 'en'
                  ? 'Search by title/author'
                  : 'Cerca per titolo/autore'
                : lang === 'en'
                  ? 'Lock & fetch remaining'
                  : 'Blocca e cerca il resto'}
            </span>
          {/if}
        </button>
      </div>

      <div class="field-group">
        {@render fieldHead(lang === 'en' ? 'Journal (abbrev.)' : 'Rivista (abbrev.)', 'journal_abbrev')}
        <input type="text" bind:value={journalAbbrev} oninput={() => touch('journal_abbrev', journalAbbrev)} />
      </div>

      <div class="field-group">
        {@render fieldHead(lang === 'en' ? 'Journal (full)' : 'Rivista (estesa)', 'journal_full')}
        <input type="text" bind:value={journalFull} oninput={() => touch('journal_full', journalFull)} />
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead('Volume', 'volume')}
          <input type="text" bind:value={volume} oninput={() => touch('volume', volume)} />
        </div>
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Issue / Number' : 'Numero / Issue', 'issue_number')}
          <input type="text" bind:value={issueNumber} oninput={() => touch('issue_number', issueNumber)} />
        </div>
      </div>

      <div class="field-group">
        {@render fieldHead('Booktitle', 'booktitle')}
        <input type="text" bind:value={booktitle} oninput={() => touch('booktitle', booktitle)} />
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Series' : 'Serie', 'series')}
          <input type="text" bind:value={series} oninput={() => touch('series', series)} />
        </div>
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Edition' : 'Edizione', 'edition')}
          <input type="text" bind:value={edition} oninput={() => touch('edition', edition)} />
        </div>
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Publisher' : 'Editore', 'publisher')}
          <input type="text" bind:value={publisher} oninput={() => touch('publisher', publisher)} />
        </div>
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'City / Address' : 'Città / Indirizzo', 'address')}
          <input
            type="text"
            placeholder={lang === 'en' ? 'e.g. New York' : 'es. New York'}
            bind:value={address}
            oninput={() => touch('address', address)}
          />
        </div>
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead('DOI', 'doi')}
          <input type="text" bind:value={doi} oninput={() => touch('doi', doi)} />
        </div>
        <div class="field-group">
          {@render fieldHead('arXiv ID', 'arxiv_id')}
          <input type="text" bind:value={arxivId} oninput={() => touch('arxiv_id', arxivId)} />
        </div>
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead('MR Number', 'mr_number')}
          <input type="text" bind:value={mrNumber} oninput={() => touch('mr_number', mrNumber)} />
        </div>
        <div class="field-group">
          {@render fieldHead('zbMATH (Zbl)', 'zbl_number')}
          <input type="text" bind:value={zblNumber} oninput={() => touch('zbl_number', zblNumber)} />
        </div>
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead('ISBN', 'isbn')}
          <input type="text" bind:value={isbn} oninput={() => touch('isbn', isbn)} />
        </div>
        <div class="field-group">
          {@render fieldHead('ISSN', 'issn')}
          <input type="text" bind:value={issn} oninput={() => touch('issn', issn)} />
        </div>
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Primary MSC' : 'MSC Primaria', 'msc_primary')}
          <input
            type="text"
            placeholder={lang === 'en' ? 'e.g. 14A20' : 'es. 14A20'}
            bind:value={mscPrimary}
            oninput={() => touch('msc_primary', mscPrimary)}
          />
        </div>
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'Secondary MSC' : 'MSC Secondarie', 'msc_secondary')}
          <input type="text" bind:value={mscSecondaryText} oninput={() => touch('msc_secondary', mscSecondaryText)} />
        </div>
      </div>

      <div class="two-col">
        <div class="field-group">
          {@render fieldHead(lang === 'en' ? 'MR Reviewer' : 'Recensore MR', 'mr_reviewer')}
          <input type="text" bind:value={mrReviewer} oninput={() => touch('mr_reviewer', mrReviewer)} />
        </div>
        <div class="field-group">
          {@render fieldHead('URL', 'url')}
          <input type="text" bind:value={url} oninput={() => touch('url', url)} />
        </div>
      </div>

      <label>
        <span>{tr(lang, 'citationKeyOverrideLabel')}</span>
        <input
          type="text"
          placeholder={tr(lang, 'citationKeyOverridePlaceholder')}
          bind:value={citationKeyOverride}
          oninput={() => touch('citation_key_override', citationKeyOverride)}
        />
      </label>

      <label>
        <span>{lang === 'en' ? 'Tags (comma-separated)' : 'Tag (separati da virgola)'}</span>
        <input type="text" bind:value={tagsText} oninput={() => touch('tags')} />
      </label>

      <div class="field-group">
        {@render fieldHead('Abstract', 'abstract_text')}
        <textarea rows="3" bind:value={abstractText} oninput={() => touch('abstract_text', abstractText)}></textarea>
        {#if abstractText.trim() && hasMathDelimiters(abstractText)}
          <div class="abstract-katex-preview">
            <MathMarkdown text={abstractText} compact={true} />
          </div>
        {/if}
      </div>

      <label class="check-row">
        <input
          type="checkbox"
          bind:checked={excludeFromCloud}
          onchange={() => touch('exclude_from_cloud_llm')}
        />
        <span>
          {lang === 'en'
            ? 'Exclude document from cloud LLM services'
            : 'Escludi documento da servizi LLM cloud'}
        </span>
      </label>

      {#if saveError}
        <div class="error-notice" role="alert">{saveError}</div>
      {/if}
      {#if saveFeedback}
        <div class="notice">{saveFeedback}</div>
      {/if}

      <div class="bottom-actions">
        <button
          type="submit"
          class="primary save-btn"
          disabled={saving}
          title={lang === 'en' ? 'Save metadata (⌘S / Ctrl+S)' : 'Salva metadati (⌘S / Ctrl+S)'}
        >
          {saving
            ? lang === 'en'
              ? 'Saving…'
              : 'Salvataggio…'
            : touched.length > 0 || locksModified
              ? lang === 'en'
                ? 'Save edits & locks'
                : 'Salva modifiche e blocchi'
              : lang === 'en'
                ? 'Save metadata'
                : 'Salva metadati'}
        </button>
        <button
          type="button"
          class="save-btn icon-label-btn"
          disabled={
            saving ||
            fetchingOnline ||
            meta.metadata_verified ||
            (!title.trim() && !authorsText.trim() && activeLockedAnchors.length === 0)
          }
          onclick={handleGuidedFetchClick}
          title={meta.metadata_verified
            ? lang === 'en'
              ? 'Metadata verified: uncheck before searching online'
              : 'Metadati confermati: rimuovi la spunta prima di cercare online'
            : overwriteQueryFields
              ? lang === 'en'
                ? 'Search by title/author and overwrite with official metadata'
                : 'Cerca per parole del titolo e/o autore e sovrascrivi anche titolo e autori con i dati ufficiali'
              : lang === 'en'
                ? 'Save locked fields, clear remaining, and fetch online'
                : 'Salva i campi bloccati, azzera i restanti e cerca online'}
        >
          <Icon name="search" size={13} />
          <span>
            {overwriteQueryFields
              ? lang === 'en'
                ? 'Search by title/author'
                : 'Cerca per titolo/autore'
              : lang === 'en'
                ? 'Lock & fetch remaining'
                : 'Blocca e cerca il resto'}
          </span>
        </button>
      </div>
    </form>

    {#if relations && totalRelationsCount > 0}
      <details class="rel-details">
        <summary class="rel-summary">
          <span>{tr(lang, 'relatedDocsSection')}</span>
          <span class="rel-count">{totalRelationsCount}</span>
        </summary>
        <div class="rel-body">
          {#if relations.similar.length > 0}
            <div class="rel-group">
              <div class="rel-subhead">{tr(lang, 'similarInLibrary')}</div>
              {#each relations.similar as sim (sim.document_id)}
                <button
                  type="button"
                  class="rel-item"
                  onclick={() => onSelectRelatedDoc?.(sim.document_id)}
                >
                  <span class="rel-item-title">{sim.title}</span>
                  <span class="rel-item-meta">
                    {sim.authors_summary || '—'}{#if sim.year} · {sim.year}{/if} · {Math.round(sim.similarity * 100)}%
                  </span>
                </button>
              {/each}
            </div>
          {/if}
          {#if relations.cites.length > 0}
            <div class="rel-group">
              <div class="rel-subhead">{tr(lang, 'citesInLibrary')}</div>
              {#each relations.cites as c (c.document_id)}
                <button
                  type="button"
                  class="rel-item"
                  onclick={() => onSelectRelatedDoc?.(c.document_id)}
                >
                  <span class="rel-item-title">{c.title}</span>
                  <span class="rel-item-meta">{c.authors_summary || '—'}{#if c.year} · {c.year}{/if}</span>
                </button>
              {/each}
            </div>
          {/if}
          {#if relations.cited_by.length > 0}
            <div class="rel-group">
              <div class="rel-subhead">{tr(lang, 'citedByInLibrary')}</div>
              {#each relations.cited_by as cb (cb.document_id)}
                <button
                  type="button"
                  class="rel-item"
                  onclick={() => onSelectRelatedDoc?.(cb.document_id)}
                >
                  <span class="rel-item-title">{cb.title}</span>
                  <span class="rel-item-meta">{cb.authors_summary || '—'}{#if cb.year} · {cb.year}{/if}</span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </details>
    {/if}

    {#if bibPreview}
      <div class="bib-box">
        <div class="bib-label">{lang === 'en' ? 'BibTeX Preview' : 'Anteprima BibTeX'}</div>
        <pre>{bibPreview}</pre>
      </div>
    {/if}
  {/if}
</aside>

<style>
  .inspector {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow-x: hidden;
    overflow-y: auto;
    padding: 10px 12px;
    background: var(--bg-panel);
    border-left: 1px solid var(--border);
    gap: 8px;
    font-size: 12px;
    min-width: 0;
  }
  .inspector-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .close-btn {
    padding: 2px 7px;
  }
  .action-bar {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .verify-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 5px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-muted);
  }
  .verify-banner.verified {
    border-color: var(--success-border);
    background: var(--success-soft);
  }
  .verify-lock-note {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    font-size: 11px;
    color: var(--success-text);
    background: var(--success-soft);
    border: 1px solid var(--success-border);
    border-radius: 5px;
    padding: 5px 8px;
    line-height: 1.35;
  }
  .verify-main-btn {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    border: none;
    background: transparent;
    color: var(--text);
    font-size: 12px;
    font-weight: 600;
    padding: 2px 2px;
    cursor: pointer;
    text-align: left;
  }
  .verify-main-btn.verified {
    color: var(--success-text);
  }
  .verify-box {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 17px;
    height: 17px;
    border-radius: 4px;
    border: 1.5px solid var(--text-muted);
    background: var(--bg-panel);
    color: #ffffff;
    flex-shrink: 0;
  }
  .verify-main-btn:hover .verify-box {
    border-color: var(--success);
  }
  .verify-main-btn.verified .verify-box {
    border-color: var(--success);
    background: var(--success);
  }
  .verify-next-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    font-weight: 600;
    padding: 3px 8px;
    border-radius: 5px;
    border: 1px solid var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
    cursor: pointer;
    white-space: nowrap;
    flex-shrink: 0;
  }
  .verify-next-btn:hover:not(:disabled) {
    background: var(--success);
    color: #ffffff;
  }
  .source-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 11px;
    color: var(--text-muted);
  }
  .lock-summary {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .lock-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    background: var(--bg-muted);
    padding: 1px 6px;
    border-radius: 4px;
    font-size: 10px;
  }
  .unlock-all-btn {
    border: 1px solid var(--border);
    background: transparent;
    color: var(--text-muted);
    border-radius: 4px;
    padding: 1px 6px;
    font-size: 10px;
    cursor: pointer;
  }
  .unlock-all-btn:hover {
    color: var(--text);
    background: var(--bg-muted);
  }
  .clear-unlocked-btn:hover {
    border-color: var(--danger-border);
    color: var(--danger-text);
    background: var(--danger-soft);
  }
  .notice {
    padding: 5px 8px;
    border-radius: 4px;
    background: var(--accent-soft);
    font-size: 11px;
  }
  .error-notice {
    padding: 5px 8px;
    border-radius: 4px;
    border: 1px solid var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
    font-size: 11px;
  }
  .proposal-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 6px 8px;
    border-radius: 6px;
    border: 1px dashed var(--warn-border);
    background: var(--warn-soft);
    color: var(--warn-text);
    font-size: 11.5px;
  }
  .prop-actions {
    display: flex;
    gap: 4px;
  }
  .mini-ok {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
    border-radius: 4px;
    padding: 2px 7px;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
  }
  .mini-no {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
    border-radius: 4px;
    padding: 2px 7px;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
  }
  .tax-box {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-muted);
  }
  .tax-label {
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
  }
  .tag-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .tag-chip {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px 7px;
    font-size: 11px;
  }
  .tag-chip button {
    border: none;
    background: transparent;
    cursor: pointer;
    padding: 0 2px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .tag-add-row {
    display: flex;
    gap: 4px;
  }
  .tag-add-row input {
    flex: 1;
    min-width: 0;
  }
  .license-banner {
    padding: 4px 8px;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg-muted);
    font-size: 11px;
  }
  .candidates-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-muted);
  }
  .cand-box-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .cand-card {
    padding: 6px;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: 4px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .cand-head {
    display: flex;
    justify-content: space-between;
    font-size: 10px;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  .cand-title {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .cand-sub {
    font-size: 11px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .cand-actions {
    display: flex;
    gap: 6px;
    margin-top: 3px;
  }
  .fields-form {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }
  .fields-form label,
  .field-group {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .fields-form input:not([type='checkbox']),
  .fields-form select,
  .fields-form textarea {
    min-width: 0;
    width: 100%;
    box-sizing: border-box;
  }
  .fields-form label span,
  .field-label {
    font-size: 11px;
    color: var(--text-muted);
  }
  .field-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
  }
  .lock-toggle {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 18px;
    border: none;
    background: transparent;
    padding: 0;
    color: var(--text-muted);
    cursor: pointer;
    opacity: 0.52;
    border-radius: 4px;
  }
  .lock-toggle:hover {
    opacity: 1;
    color: var(--text);
    background: var(--bg-muted);
  }
  .lock-toggle.locked {
    opacity: 1;
    color: var(--accent);
    background: var(--accent-soft);
  }
  .guided-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 7px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--accent-soft);
  }
  .guided-info {
    font-size: 11px;
    line-height: 1.35;
  }
  .guided-overwrite-row {
    display: flex !important;
    flex-direction: row !important;
    align-items: flex-start;
    gap: 6px !important;
    cursor: pointer;
    user-select: none;
  }
  .guided-overwrite-row input {
    margin-top: 2px;
  }
  .guided-overwrite-row span {
    color: var(--text) !important;
    font-size: 11px;
    line-height: 1.3;
  }
  .guided-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    align-self: flex-start;
    font-weight: 600;
    padding: 4px 10px;
    border-radius: 5px;
    border: 1px solid var(--accent-border);
    background: var(--bg-panel);
    color: var(--text);
    cursor: pointer;
  }
  .guided-btn:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent);
  }
  .icon-label-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
  }
  .two-col {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 6px;
  }
  .check-row {
    flex-direction: row !important;
    align-items: center;
    gap: 6px !important;
  }
  .bottom-actions {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    margin-top: 4px;
  }
  .save-btn {
    flex: 1;
    min-width: 130px;
  }
  .bib-box pre {
    margin: 4px 0 0;
    padding: 8px;
    border-radius: 4px;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    font-size: 11px;
    overflow-x: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .bib-label {
    font-size: 11px;
    color: var(--text-muted);
  }
  .status-msg {
    color: var(--text-muted);
  }
  .smart-paste-bar {
    display: flex;
    gap: 4px;
    align-items: center;
  }
  .smart-paste-input {
    flex: 1;
    min-width: 0;
    font-size: 11.5px;
    padding: 4px 7px;
  }
  .smart-paste-btn {
    font-size: 11px;
    padding: 4px 8px;
    flex-shrink: 0;
  }
  .reading-row {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .reading-select {
    flex: 1;
    font-size: 11.5px;
    padding: 3px 6px;
  }
  .star-toggle-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    padding: 3px 8px;
    border-radius: 5px;
  }
  .star-toggle-btn.starred {
    border-color: var(--amber-border);
    background: var(--amber-soft);
    color: var(--amber);
    font-weight: 600;
  }
  .pub-notice-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 6px 8px;
    border-radius: 6px;
    border: 1px solid var(--book-border);
    background: var(--book-soft);
    font-size: 11px;
  }
  .pub-notice-text {
    line-height: 1.35;
  }
  .abstract-katex-preview {
    margin-top: 4px;
    padding: 7px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-muted);
  }
  .rel-details {
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-muted);
    padding: 5px 8px;
  }
  .rel-summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    cursor: pointer;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
    list-style: none;
  }
  .rel-count {
    font-size: 10px;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--bg-panel);
    border: 1px solid var(--border);
    color: var(--text-muted);
  }
  .rel-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 7px;
  }
  .rel-group {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .rel-subhead {
    font-size: 10.5px;
    font-weight: 700;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  .rel-item {
    display: flex;
    flex-direction: column;
    gap: 1px;
    text-align: left;
    padding: 5px 7px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg-panel);
    cursor: pointer;
  }
  .rel-item:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .rel-item-title {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
    line-height: 1.3;
  }
  .rel-item-meta {
    font-size: 10.5px;
    color: var(--text-muted);
  }
</style>
