import { tr, type Lang } from './i18n';
import type { PaletteAction } from './components/CommandPalette.svelte';
import type {
  BackupReport,
  CollectionView,
  ContentSearchFilter,
  DocumentListItem,
  MetadataSearchFilter,
  MscTreeNode,
  NormalizedRect,
  SourceRoot,
  TagSummary,
  TopicClusterView,
  UiSettingsPayload,
  WorkCategory,
} from './types';

export interface DetachedWindowParams {
  fileId: number | null;
  page: number;
  bboxes: NormalizedRect[];
}

export function parseDetachedWindowParams(search: string): DetachedWindowParams {
  const urlParams = new URLSearchParams(search);
  const fileId = urlParams.has('viewerFileId') ? Number(urlParams.get('viewerFileId')) : null;
  const page = Number(urlParams.get('page') ?? '1') || 1;
  let bboxes: NormalizedRect[] = [];
  if (urlParams.has('bboxes')) {
    try {
      const parsed = JSON.parse(urlParams.get('bboxes') ?? '[]');
      if (Array.isArray(parsed)) bboxes = parsed;
    } catch {
      bboxes = [];
    }
  }
  return { fileId, page, bboxes };
}

export interface CatalogStats {
  byDocId: Map<number, DocumentListItem>;
  byFileId: Map<number, DocumentListItem>;
  verifiedDocIds: Set<number>;
  unverifiedCount: number;
  unresolvedCount: number;
  readingCount: number;
  starredCount: number;
  recentCount: number;
}

export function computeCatalogStats(allDocuments: DocumentListItem[]): CatalogStats {
  const byDocId = new Map<number, DocumentListItem>();
  const byFileId = new Map<number, DocumentListItem>();
  const verifiedDocIds = new Set<number>();
  let unverifiedCount = 0;
  let unresolvedCount = 0;
  let readingCount = 0;
  let starredCount = 0;
  let recentCount = 0;

  for (const d of allDocuments) {
    byDocId.set(d.document_id, d);
    byFileId.set(d.file_id, d);
    if (d.reading_status === 'reading') readingCount++;
    if (d.is_starred) starredCount++;
    if (d.last_opened_at !== null && d.last_opened_at !== undefined) recentCount++;
    if (d.metadata_verified) {
      verifiedDocIds.add(d.document_id);
    } else {
      unverifiedCount++;
      if (!d.metadata_source || d.metadata_source === 'heuristic') {
        unresolvedCount++;
      }
    }
  }

  return {
    byDocId,
    byFileId,
    verifiedDocIds,
    unverifiedCount,
    unresolvedCount,
    readingCount,
    starredCount,
    recentCount,
  };
}

export function hasSidebarFilter(metaFilter: MetadataSearchFilter): boolean {
  return Boolean(
    metaFilter.msc_prefix ||
      metaFilter.cluster_id ||
      metaFilter.tag ||
      metaFilter.root_id ||
      metaFilter.collection_id ||
      metaFilter.reading_status ||
      metaFilter.starred_only ||
      metaFilter.recent_only ||
      metaFilter.author ||
      (metaFilter.year_from !== null && metaFilter.year_from !== undefined) ||
      (metaFilter.year_to !== null && metaFilter.year_to !== undefined)
  );
}

export function resolveStatementKinds(group: string): string[] | null {
  switch (group) {
    case 'theorem':
      return ['theorem', 'lemma', 'proposition', 'corollary'];
    case 'definition':
      return ['definition'];
    case 'remark':
      return ['remark'];
    case 'example':
      return ['example'];
    case 'conjecture':
      return ['conjecture'];
    default:
      return null;
  }
}

export function buildActiveContentFilter(
  metaFilter: MetadataSearchFilter,
  activeWorkCategory: WorkCategory,
  statementsOnly: boolean,
  statementKindGroup: string
): ContentSearchFilter {
  return {
    root_ids: metaFilter.root_id ? [metaFilter.root_id] : null,
    msc_prefix: metaFilter.msc_prefix || null,
    tag: metaFilter.tag || null,
    cluster_id: metaFilter.cluster_id ?? null,
    collection_id: metaFilter.collection_id ?? null,
    author: metaFilter.author || null,
    year_from: metaFilter.year_from ?? null,
    year_to: metaFilter.year_to ?? null,
    work_category: activeWorkCategory !== 'all' ? activeWorkCategory : null,
    reading_status: metaFilter.reading_status || null,
    starred_only: metaFilter.starred_only ? true : null,
    statements_only: statementsOnly,
    statement_kinds: statementsOnly ? resolveStatementKinds(statementKindGroup) : null,
  };
}

export function buildActiveContentFilterChips(params: {
  lang: Lang;
  metaFilter: MetadataSearchFilter;
  statementsOnly: boolean;
  statementKindGroup: string;
  clusters: TopicClusterView[];
  collections: CollectionView[];
  roots: SourceRoot[];
}): string[] {
  const { lang, metaFilter, statementsOnly, statementKindGroup, clusters, collections, roots } =
    params;
  const chips: string[] = [];
  if (statementsOnly) {
    const subLabel =
      statementKindGroup === 'theorem'
        ? tr(lang, 'stmtTheoremGroup')
        : statementKindGroup === 'definition'
          ? tr(lang, 'stmtDefinitions')
          : statementKindGroup === 'remark'
            ? tr(lang, 'stmtRemarks')
            : statementKindGroup === 'example'
              ? tr(lang, 'stmtExamples')
              : statementKindGroup === 'conjecture'
                ? tr(lang, 'stmtConjectures')
                : tr(lang, 'statementsOnlyLabel');
    chips.push(subLabel);
  }
  if (metaFilter.msc_prefix) chips.push(`MSC ${metaFilter.msc_prefix}`);
  if (metaFilter.tag) chips.push(`#${metaFilter.tag}`);
  if (metaFilter.cluster_id) {
    const cl = clusters.find((c) => c.id === metaFilter.cluster_id);
    chips.push(cl ? cl.label : `Cluster #${metaFilter.cluster_id}`);
  }
  if (metaFilter.collection_id) {
    const col = collections.find((c) => c.id === metaFilter.collection_id);
    chips.push(
      col ? col.name : `${lang === 'en' ? 'Collection' : 'Collezione'} #${metaFilter.collection_id}`
    );
  }
  if (metaFilter.root_id) {
    const rt = roots.find((r) => r.id === metaFilter.root_id);
    chips.push(rt ? rt.label : lang === 'en' ? 'Folder' : 'Cartella');
  }
  if (metaFilter.author) chips.push(`${lang === 'en' ? 'Author' : 'Autore'}: ${metaFilter.author}`);
  if (metaFilter.year_from || metaFilter.year_to) {
    chips.push(`${metaFilter.year_from ?? '…'}–${metaFilter.year_to ?? '…'}`);
  }
  if (metaFilter.reading_status) {
    chips.push(
      metaFilter.reading_status === 'reading'
        ? tr(lang, 'statusReading')
        : metaFilter.reading_status === 'read'
          ? tr(lang, 'statusRead')
          : tr(lang, 'statusUnread')
    );
  }
  if (metaFilter.starred_only) chips.push(lang === 'en' ? '★ Starred' : '★ Preferiti');
  return chips;
}

export function pruneInvalidSidebarFilters(
  metaFilter: MetadataSearchFilter,
  roots: SourceRoot[],
  tags: TagSummary[],
  clusters: TopicClusterView[],
  collections: CollectionView[],
  mscTree: MscTreeNode[]
): MetadataSearchFilter | null {
  let filterChanged = false;
  const nextFilter: MetadataSearchFilter = { ...metaFilter };
  if (nextFilter.root_id && !roots.some((r) => r.id === nextFilter.root_id)) {
    nextFilter.root_id = null;
    filterChanged = true;
  }
  if (
    nextFilter.tag &&
    !tags.some((t) => t.name.toLowerCase() === nextFilter.tag!.toLowerCase())
  ) {
    nextFilter.tag = null;
    filterChanged = true;
  }
  if (nextFilter.cluster_id && !clusters.some((c) => c.id === nextFilter.cluster_id)) {
    nextFilter.cluster_id = null;
    filterChanged = true;
  }
  if (nextFilter.collection_id && !collections.some((c) => c.id === nextFilter.collection_id)) {
    nextFilter.collection_id = null;
    filterChanged = true;
  }
  if (nextFilter.msc_prefix) {
    const pfx = nextFilter.msc_prefix.toUpperCase();
    const mscStillPopulated = mscTree.some(
      (n) =>
        n.total_count > 0 &&
        (n.code.toUpperCase().startsWith(pfx) ||
          n.children.some((ch) => ch.total_count > 0 && ch.code.toUpperCase().startsWith(pfx)))
    );
    if (!mscStillPopulated) {
      nextFilter.msc_prefix = null;
      filterChanged = true;
    }
  }
  return filterChanged ? nextFilter : null;
}

const SOURCE_SHORT_NAMES: Record<string, string> = {
  mrlookup: 'MRLookup',
  zbmath: 'zbMATH',
  crossref: 'Crossref',
  dblp: 'DBLP',
  openalex: 'OpenAlex',
  inspirehep: 'INSPIRE',
  arxiv: 'arXiv',
  datacite: 'DataCite',
  semanticscholar: 'S2',
  europepmc: 'Europe PMC',
  harvard: 'Harvard',
  loc: 'LoC',
  googlebooks: 'Google Books',
  openlibrary: 'Open Library',
};

const DEFAULT_SOURCE_PRIORITY = [
  'mrlookup',
  'zbmath',
  'crossref',
  'dblp',
  'openalex',
  'inspirehep',
  'arxiv',
  'datacite',
  'semanticscholar',
  'europepmc',
  'harvard',
  'loc',
  'googlebooks',
  'openlibrary',
];

export function formatActivePriorityChain(cfg: UiSettingsPayload | null): string {
  const order =
    cfg?.metadata_source_priority && cfg.metadata_source_priority.length > 0
      ? cfg.metadata_source_priority
      : DEFAULT_SOURCE_PRIORITY;
  const active = order.filter((id) => {
    if (!cfg) return true;
    if (id === 'mrlookup') return cfg.mrlookup_enabled_single;
    if (id === 'zbmath') return cfg.zbmath_enabled;
    if (id === 'crossref') return cfg.crossref_enabled;
    if (id === 'dblp') return cfg.dblp_enabled;
    if (id === 'openalex') return cfg.openalex_enabled;
    if (id === 'inspirehep') return cfg.inspirehep_enabled;
    if (id === 'arxiv') return cfg.arxiv_enabled;
    if (id === 'datacite') return cfg.datacite_enabled;
    if (id === 'semanticscholar') return cfg.semanticscholar_enabled;
    if (id === 'europepmc') return cfg.europepmc_enabled;
    if (id === 'harvard') return cfg.harvard_enabled;
    if (id === 'loc') return cfg.loc_enabled;
    if (id === 'googlebooks') return cfg.googlebooks_enabled;
    if (id === 'openlibrary') return cfg.openlibrary_enabled;
    return false;
  });
  const labels = active.map((id) => SOURCE_SHORT_NAMES[id] ?? id);
  if (labels.length <= 5) return labels.join(' → ');
  return `${labels.slice(0, 5).join(' → ')} → …`;
}

export function formatBackupSuccessMsg(lang: Lang, rep: BackupReport, created: boolean): string {
  const sizeText =
    rep.total_bytes >= 1024 * 1024
      ? `${(rep.total_bytes / (1024 * 1024)).toFixed(1)} MB`
      : `${Math.max(1, Math.round(rep.total_bytes / 1024))} KB`;
  if (lang === 'en') {
    return `${created ? 'Backup created' : 'Backup updated'} (${rep.files_count} files, ${sizeText}) at ${rep.archive_path}`;
  }
  return `${created ? 'Backup creato' : 'Backup aggiornato'} (${rep.files_count} file, ${sizeText}) in ${rep.archive_path}`;
}

export function buildPaletteActions(ctx: {
  lang: Lang;
  hasDocuments: boolean;
  zenMode: boolean;
  catalogCollapsed: boolean;
  scanning: boolean;
  hasRoots: boolean;
  hasViewerTabs: boolean;
  selectedDocId: number | null;
  selectedDocTitle: string;
  bibtexAutoSyncPath: string | null;
  onOpenCatalogGraph: () => void;
  onOpenClassics: () => void;
  onToggleZen: () => void;
  onToggleCatalog: () => void;
  onRescan: () => void;
  onOpenSettings: () => void;
  onExportBibtex: () => void;
  onCreateBackup: () => void;
  onCloseActiveTab: () => void;
  onCopyCiteKey: (docId: number) => void;
  onSyncBibNow: () => void;
}): PaletteAction[] {
  const { lang } = ctx;
  const list: PaletteAction[] = [
    {
      id: 'catalog-graph',
      label: lang === 'en' ? 'Catalog Citation Graph' : 'Grafo Citazioni Catalogo',
      hint:
        lang === 'en'
          ? 'Visualize local citations across all papers & books'
          : 'Visualizza la rete di citazioni di tutto il catalogo',
      run: () => {
        if (ctx.hasDocuments) ctx.onOpenCatalogGraph();
      },
    },
    {
      id: 'classics',
      label: tr(lang, 'suggestedClassicsTitle'),
      hint:
        lang === 'en' ? 'Missing most-cited papers & books' : 'Paper e libri più citati che mancano',
      run: ctx.onOpenClassics,
    },
    {
      id: 'zen',
      label: ctx.zenMode
        ? lang === 'en'
          ? 'Exit Zen reading mode'
          : 'Esci da modalità lettura Zen'
        : lang === 'en'
          ? 'Enter Zen reading mode'
          : 'Attiva modalità lettura Zen',
      hint: '⌘\\',
      run: ctx.onToggleZen,
    },
    {
      id: 'toggle-catalog',
      label: ctx.catalogCollapsed
        ? tr(lang, 'expandCatalogTip')
        : tr(lang, 'collapseCatalogTip'),
      hint: '⇧⌘B',
      run: ctx.onToggleCatalog,
    },
    {
      id: 'rescan',
      label: tr(lang, 'rescan'),
      hint: '⌘R',
      run: () => {
        if (!ctx.scanning && ctx.hasRoots) ctx.onRescan();
      },
    },
    {
      id: 'settings',
      label: tr(lang, 'settings'),
      hint: '⌘,',
      run: ctx.onOpenSettings,
    },
    {
      id: 'export-bib',
      label: tr(lang, 'exportBib'),
      hint: lang === 'en' ? 'Export visible catalog to .bib' : 'Esporta catalogo corrente in .bib',
      run: ctx.onExportBibtex,
    },
    {
      id: 'backup',
      label: tr(lang, 'createBackupBtn'),
      hint: '.papero-backup',
      run: ctx.onCreateBackup,
    },
  ];
  if (ctx.hasViewerTabs) {
    list.unshift({
      id: 'close-tab',
      label:
        lang === 'en'
          ? 'Close active viewer tab'
          : 'Chiudi scheda aperta del visualizzatore',
      hint: '⌘W',
      run: ctx.onCloseActiveTab,
    });
  }
  if (ctx.selectedDocId !== null) {
    const docId = ctx.selectedDocId;
    list.unshift({
      id: 'copy-cite',
      label:
        lang === 'en'
          ? 'Copy \\cite{key} of selected document'
          : 'Copia \\cite{key} del documento selezionato',
      hint: ctx.selectedDocTitle,
      run: () => ctx.onCopyCiteKey(docId),
    });
  }
  if (ctx.bibtexAutoSyncPath) {
    list.push({
      id: 'sync-bib',
      label: lang === 'en' ? 'Sync global .bib now' : 'Sincronizza file .bib globale ora',
      hint: ctx.bibtexAutoSyncPath,
      run: ctx.onSyncBibNow,
    });
  }
  return list;
}
