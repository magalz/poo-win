import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import {
  api,
  errorText,
  newRunId,
  toPooError,
  type AppUpdateState,
  type PooStatus,
  type UpdateProgress,
} from './api';
import { outputJson, parseConfig, type AppConfig } from './data';
import { useI18n } from './i18n/context';
import {
  cleanIdsForMode,
  cleanModeFor,
  findItem,
  findPlan,
  isCleanable,
  modesUpTo,
  parseCleanProgressLine,
  parseCleanResult,
  parsePlanResult,
  parseReport,
  parseScanProgressLine,
  planModes,
  type CleanMode,
  type CleanResult,
  type Item,
  type Report,
  type ScanProgress,
} from './model';
import { DEFAULT_BROWSE_FILTER, type BrowseFilterState } from './browse';

export type View =
  | 'overview'
  | 'browse'
  | 'projects'
  | 'worktrees'
  | 'downloads'
  | 'elsewhere'
  | 'backups'
  | 'history'
  | 'settings';

export interface CleanRequest {
  kind: 'plan' | 'selection';
  planId?: string;
  name: string;
  description: string;
  bytes: number;
  count: number;
  items: Item[];
  mode: CleanMode;
  modes: CleanMode[];
  previewLoading: boolean;
  previewFailed: boolean;
  previewError?: string | null;
}

export interface CleanRunState {
  runId: string;
  dryRun: boolean;
  status: 'running' | 'canceling' | 'done' | 'failed';
  done: number;
  total: number;
  freedBytes: number;
  totalBytes: number | null;
  current: string | null;
  result?: CleanResult;
  message?: string;
  canceled?: boolean;
}

export interface PooContextValue {
  status: PooStatus | null;
  report: Report | null;
  reportLoaded: boolean;
  scanning: boolean;
  scanProgress: ScanProgress | null;
  scanError: string | null;
  error: string | null;
  dismissErrors: () => void;
  scan: (full?: boolean) => Promise<void>;
  reloadCachedReport: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  view: View;
  setView: (view: View) => void;
  openBucket: (bucketId: string) => void;
  filter: BrowseFilterState;
  setFilter: (patch: Partial<BrowseFilterState>) => void;
  resetFilter: () => void;
  inspectedId: string | null;
  setInspectedId: (id: string | null) => void;
  selection: Set<string>;
  toggleSelect: (id: string) => void;
  selectItems: (items: Item[], on: boolean) => void;
  clearSelection: () => void;
  selectedItems: Item[];
  cleanRequest: CleanRequest | null;
  openPlanClean: (planId: string) => Promise<void>;
  openSelectionClean: () => void;
  openItemsClean: (items: Item[]) => void;
  setCleanMode: (mode: CleanMode) => void;
  closeClean: () => void;
  cleanRun: CleanRunState | null;
  startClean: (dryRun: boolean) => Promise<void>;
  cancelClean: () => Promise<void>;
  lastClean: CleanResult | null;
  revealPath: (path: string) => Promise<void>;
  toast: string | null;
  flash: (message: string) => void;
  config: AppConfig | null;
  loadConfig: () => Promise<AppConfig | null>;
  showOnboarding: boolean;
  finishOnboarding: () => Promise<void>;
  skipOnboarding: () => void;
  startOnboarding: () => void;
  appUpdate: AppUpdateState | null;
  checkingAppUpdate: boolean;
  installingUpdate: boolean;
  updateProgress: UpdateProgress | null;
  checkAppUpdate: () => Promise<void>;
  installAppUpdate: () => Promise<void>;
  dataRevision: number;
}

const PooContext = createContext<PooContextValue | null>(null);
const STALE_REPORT_SECONDS = 30 * 60;
const ONBOARDING_KEY = 'poo.onboarding.skipped';
const GUARD_NOTIFICATION_KEYS = [
  'guardNotifyLowSpaceTitle',
  'guardNotifyLowSpaceBodyWithSafe',
  'guardNotifyLowSpaceBodyNoSafe',
  'guardNotifyFreedTitle',
  'guardNotifyFreedBody',
  'guardNotifyFreedEscalation',
  'guardTrayFree',
  'guardTrayLow',
  'guardTrayFallback',
  'guardTrayShow',
  'guardTrayScan',
  'guardTrayQuit',
] as const;

function onboardingSkipped(): boolean {
  try {
    return localStorage.getItem(ONBOARDING_KEY) === '1';
  } catch {
    return false;
  }
}

function markOnboardingSkipped() {
  try {
    localStorage.setItem(ONBOARDING_KEY, '1');
  } catch {
    // Storage can be unavailable; the choice still applies for this session.
  }
}

export function PooProvider({ children }: { children: ReactNode }) {
  const { t, locale } = useI18n();
  const [status, setStatus] = useState<PooStatus | null>(null);
  const [report, setReport] = useState<Report | null>(null);
  const [reportLoaded, setReportLoaded] = useState(false);
  const [scanning, setScanning] = useState(false);
  const scanningRef = useRef(false);
  const [scanProgress, setScanProgress] = useState<ScanProgress | null>(null);
  const [scanError, setScanError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [view, setView] = useState<View>('overview');
  const [filter, setFilterState] = useState<BrowseFilterState>(DEFAULT_BROWSE_FILTER);
  const [inspectedId, setInspectedId] = useState<string | null>(null);
  const [selection, setSelection] = useState<Set<string>>(() => new Set());
  const [cleanRequest, setCleanRequest] = useState<CleanRequest | null>(null);
  const [cleanRun, setCleanRun] = useState<CleanRunState | null>(null);
  const cleanRunRef = useRef<CleanRunState | null>(null);
  const previewSeq = useRef(0);
  const [lastClean, setLastClean] = useState<CleanResult | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [showOnboarding, setShowOnboarding] = useState(false);
  const [appUpdate, setAppUpdate] = useState<AppUpdateState | null>(null);
  const [checkingAppUpdate, setCheckingAppUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress | null>(null);
  const [dataRevision, setDataRevision] = useState(0);
  const toastTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const scanRef = useRef<(full?: boolean) => Promise<void>>(async () => {});

  const updateCleanRun = useCallback((next: CleanRunState | null) => {
    cleanRunRef.current = next;
    setCleanRun(next);
  }, []);

  const refreshStatus = useCallback(async () => {
    try {
      setStatus(await api.status());
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  const dismissErrors = useCallback(() => {
    setError(null);
    setScanError(null);
  }, []);

  const reloadCachedReport = useCallback(async () => {
    try {
      const raw = await api.readReport();
      if (raw === null) return;
      setReport(parseReport(raw));
      setReportLoaded(true);
    } catch {
      // Keep the report already on screen; the next scan replaces it.
    }
  }, []);

  const loadConfig = useCallback(async (): Promise<AppConfig | null> => {
    try {
      const out = await api.readConfig();
      const parsed = parseConfig(outputJson(out));
      setConfig(parsed);
      return parsed;
    } catch (e) {
      setError(errorText(e));
      return null;
    }
  }, []);

  const scan = useCallback(async (full = false) => {
    if (scanningRef.current) return;
    scanningRef.current = true;
    setScanning(true);
    setScanProgress(null);
    setScanError(null);
    const runOnce = async (fullScan: boolean) => {
      const out = await api.runScan({
        full: fullScan,
        onStderrLine: (line) => {
          const progress = parseScanProgressLine(line);
          if (progress) setScanProgress(progress);
        },
      });
      const raw = out.parsed ?? JSON.parse(out.stdout);
      setReport(parseReport(raw));
      setReportLoaded(true);
    };
    try {
      try {
        await runOnce(full);
      } catch (e) {
        const failure = toPooError(e);
        if (full && failure.kind === 'usage') {
          await runOnce(false);
        } else {
          throw failure;
        }
      }
    } catch (e) {
      setScanError(errorText(e));
    } finally {
      scanningRef.current = false;
      setScanning(false);
      setScanProgress(null);
    }
  }, []);
  scanRef.current = scan;

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    const init = async () => {
      let cliFound = true;
      try {
        const s = await api.status();
        if (cancelled) return;
        setStatus(s);
        cliFound = s.cliFound;
      } catch (e) {
        if (!cancelled) setError(errorText(e));
      }
      let loadedConfig: AppConfig | null = null;
      if (cliFound) {
        try {
          const out = await api.readConfig();
          if (cancelled) return;
          loadedConfig = parseConfig(outputJson(out));
          setConfig(loadedConfig);
        } catch {
          // An older CLI without `config show` still lets the rest of the app work.
        }
      }
      if (cancelled) return;
      let loaded: Report | null = null;
      try {
        const raw = await api.readReport();
        if (cancelled) return;
        if (raw !== null) {
          try {
            loaded = parseReport(raw);
            setReport(loaded);
          } catch (e) {
            setScanError(errorText(e));
          }
        }
      } catch (e) {
        if (!cancelled) setScanError(errorText(e));
      }
      if (cancelled) return;
      setReportLoaded(true);
      const setupDone = loadedConfig
        ? loadedConfig.setup.completed_at !== null && loadedConfig.setup.completed_at !== undefined
        : loaded !== null;
      const onboard = cliFound && !onboardingSkipped() && (!loaded || !setupDone);
      setShowOnboarding(onboard);
      const age = loaded ? Date.now() / 1000 - loaded.scanned_at : Number.POSITIVE_INFINITY;
      if (cliFound && !onboard && age > STALE_REPORT_SECONDS) {
        void scanRef.current();
      }
    };
    void init();

    api
      .onScanNow(() => {
        void scanRef.current();
      })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch(() => {
        // Not inside the desktop shell (browser preview or tests without the adapter mocked).
      });

    let stopReport: (() => void) | undefined;
    const reportChanged = api.onReportChanged?.(() => {
      void reloadCachedReport();
      setDataRevision((value) => value + 1);
    });
    reportChanged
      ?.then((stop) => {
        if (cancelled) stop();
        else stopReport = stop;
      })
      .catch(() => {
        // Older shells do not emit report changes.
      });

    return () => {
      cancelled = true;
      unlisten?.();
      stopReport?.();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    let stop: (() => void) | undefined;
    const subscription = api.onUpdateProgress?.((progress) => {
      if (!cancelled) setUpdateProgress(progress);
    });
    subscription
      ?.then((unlisten) => {
        if (cancelled) unlisten();
        else stop = unlisten;
      })
      .catch(() => {
        // Progress events are best-effort; the install result still reports failures.
      });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, []);

  useEffect(() => {
    const strings: Record<string, string> = {};
    for (const key of GUARD_NOTIFICATION_KEYS) {
      strings[key] = t(`windows.${key}`);
    }
    const pending = api.setNotificationStrings?.(strings);
    pending?.catch(() => {
      // Localization is best-effort; the backend falls back to English templates.
    });
  }, [locale, t]);

  useEffect(
    () => () => {
      if (toastTimer.current) clearTimeout(toastTimer.current);
    },
    [],
  );

  const setFilter = useCallback((patch: Partial<BrowseFilterState>) => {
    setFilterState((current) => ({ ...current, ...patch }));
  }, []);

  const resetFilter = useCallback(() => {
    setFilterState((current) => ({
      ...DEFAULT_BROWSE_FILTER,
      sort: current.sort,
      grouping: current.grouping,
    }));
  }, []);

  const openBucket = useCallback((bucketId: string) => {
    setFilterState((current) => ({ ...current, bucket: bucketId, query: '' }));
    setView('browse');
  }, []);

  const toggleSelect = useCallback(
    (id: string) => {
      const item = findItem(report, id);
      if (!item || !isCleanable(item)) return;
      setSelection((current) => {
        const next = new Set(current);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      });
    },
    [report],
  );

  const selectItems = useCallback((items: Item[], on: boolean) => {
    setSelection((current) => {
      const next = new Set(current);
      for (const item of items) {
        if (!isCleanable(item)) continue;
        if (on) next.add(item.id);
        else next.delete(item.id);
      }
      return next;
    });
  }, []);

  const clearSelection = useCallback(() => setSelection(new Set()), []);

  const selectedItems = useMemo(() => {
    if (!report || selection.size === 0) return [];
    return report.items
      .filter((item) => selection.has(item.id) && isCleanable(item))
      .sort((a, b) => b.total_bytes - a.total_bytes);
  }, [report, selection]);

  const openPlanClean = useCallback(
    async (planId: string) => {
      const plan = findPlan(report, planId);
      if (!plan) return;
      const seq = ++previewSeq.current;
      const mode: CleanMode = 'safe';
      updateCleanRun(null);
      setCleanRequest({
        kind: 'plan',
        planId,
        name: t(plan.name),
        description: t(plan.description),
        bytes: plan.bytes,
        count: plan.count,
        items: [],
        mode,
        modes: planModes(planId),
        previewLoading: true,
        previewFailed: false,
        previewError: null,
      });
      try {
        const out = await api.runPlanPreview(planId, mode);
        const result = parsePlanResult(out.parsed ?? JSON.parse(out.stdout));
        if (seq !== previewSeq.current) return;
        setCleanRequest((current) =>
          current && current.kind === 'plan' && current.planId === planId && current.mode === mode
            ? {
                ...current,
                items: result.items,
                bytes: result.bytes,
                count: result.count,
                previewLoading: false,
                previewFailed: false,
                previewError: null,
              }
            : current,
        );
      } catch (e) {
        if (seq !== previewSeq.current) return;
        const message = errorText(e);
        setCleanRequest((current) =>
          current && current.kind === 'plan' && current.planId === planId
            ? {
                ...current,
                items: [],
                previewLoading: false,
                previewFailed: true,
                previewError: message,
              }
            : current,
        );
        setError(message);
      }
    },
    [report, t, updateCleanRun],
  );

  const openSelectionClean = useCallback(() => {
    if (selectedItems.length === 0) return;
    updateCleanRun(null);
    setCleanRequest({
      kind: 'selection',
      name: t('windows.selectedCount', { count: selectedItems.length }),
      description: '',
      bytes: selectedItems.reduce((sum, item) => sum + item.total_bytes, 0),
      count: selectedItems.length,
      items: selectedItems,
      mode: 'safe',
      modes: modesUpTo(cleanModeFor(selectedItems)),
      previewLoading: false,
      previewFailed: false,
      previewError: null,
    });
  }, [selectedItems, t, updateCleanRun]);

  const openItemsClean = useCallback(
    (items: Item[]) => {
      if (items.length === 0) return;
      updateCleanRun(null);
      setCleanRequest({
        kind: 'selection',
        name: t('windows.selectedCount', { count: items.length }),
        description: '',
        bytes: items.reduce((sum, item) => sum + item.total_bytes, 0),
        count: items.length,
        items,
        mode: 'safe',
        modes: modesUpTo(cleanModeFor(items)),
        previewLoading: false,
        previewFailed: false,
        previewError: null,
      });
    },
    [t, updateCleanRun],
  );

  const fetchPlanPreview = useCallback(async (planId: string, mode: CleanMode, seq: number) => {
    try {
      const out = await api.runPlanPreview(planId, mode);
      const result = parsePlanResult(out.parsed ?? JSON.parse(out.stdout));
      if (seq !== previewSeq.current) return;
      setCleanRequest((current) =>
        current &&
        current.kind === 'plan' &&
        current.planId === planId &&
        current.mode === mode &&
        seq === previewSeq.current
          ? {
              ...current,
              items: result.items,
              bytes: result.bytes,
              count: result.count,
              previewLoading: false,
              previewFailed: false,
              previewError: null,
            }
          : current,
      );
    } catch (e) {
      if (seq !== previewSeq.current) return;
      const message = errorText(e);
      setCleanRequest((current) =>
        current && current.kind === 'plan' && current.planId === planId && seq === previewSeq.current
          ? {
              ...current,
              items: [],
              previewLoading: false,
              previewFailed: true,
              previewError: message,
            }
          : current,
      );
      setError(message);
    }
  }, []);

  const setCleanMode = useCallback(
    (mode: CleanMode) => {
      const current = cleanRequest;
      if (!current || !current.modes.includes(mode) || current.mode === mode) return;
      if (current.kind === 'plan' && current.planId) {
        const seq = ++previewSeq.current;
        setCleanRequest({
          ...current,
          mode,
          items: [],
          previewLoading: true,
          previewFailed: false,
          previewError: null,
        });
        void fetchPlanPreview(current.planId, mode, seq);
      } else {
        setCleanRequest({ ...current, mode });
      }
    },
    [cleanRequest, fetchPlanPreview],
  );

  const closeClean = useCallback(() => {
    const run = cleanRunRef.current;
    if (run && (run.status === 'running' || run.status === 'canceling')) return;
    previewSeq.current += 1;
    updateCleanRun(null);
    setCleanRequest(null);
  }, [updateCleanRun]);

  const startClean = useCallback(
    async (dryRun: boolean) => {
      const request = cleanRequest;
      const currentRun = cleanRunRef.current;
      if (!request) return;
      if (request.previewLoading || request.previewFailed) return;
      if (currentRun && (currentRun.status === 'running' || currentRun.status === 'canceling')) return;

      let plan: string | undefined;
      let ids: string[] | undefined;
      let total: number;
      if (request.kind === 'plan' && request.planId) {
        if (request.items.length === 0 || request.count <= 0) return;
        plan = request.planId;
        total = request.items.length;
      } else {
        const allowed = cleanIdsForMode(request.items, request.mode);
        if (allowed.length === 0) return;
        ids = allowed;
        total = allowed.length;
      }

      const runId = newRunId();
      updateCleanRun({
        runId,
        dryRun,
        status: 'running',
        done: 0,
        total,
        freedBytes: 0,
        totalBytes: null,
        current: null,
      });
      setError(null);

      const finish = async (result: CleanResult) => {
        updateCleanRun({
          ...(cleanRunRef.current ?? {
            runId,
            dryRun,
            status: 'done' as const,
            done: 0,
            total: request.count,
            freedBytes: 0,
            totalBytes: null,
            current: null,
          }),
          runId,
          dryRun,
          status: 'done',
          result,
          canceled: result.cancelled === true,
          done: result.cleaned ?? cleanRunRef.current?.done ?? 0,
          freedBytes: result.freed_bytes ?? cleanRunRef.current?.freedBytes ?? 0,
        });
        if (!dryRun) {
          setLastClean(result);
          const cleanedIds = new Set(
            (result.results ?? []).filter((r) => r.status === 'cleaned').map((r) => r.id),
          );
          if (cleanedIds.size > 0) {
            setSelection((current) => {
              const next = new Set(current);
              for (const id of cleanedIds) next.delete(id);
              return next;
            });
          }
          await reloadCachedReport();
          await scanRef.current();
        }
      };

      try {
        const out = await api.runClean({
          plan,
          ids,
          mode: request.mode,
          dryRun,
          trash: false,
          runId,
          onStderrLine: (line) => {
            const progress = parseCleanProgressLine(line);
            if (!progress) return;
            const current = cleanRunRef.current;
            if (!current || current.runId !== runId) return;
            updateCleanRun({
              ...current,
              done: progress.done,
              total: progress.total > 0 ? progress.total : current.total,
              freedBytes: progress.freed_bytes,
              totalBytes: progress.total_bytes ?? current.totalBytes,
              current: progress.current ?? null,
            });
          },
          onExit: () => {
            // Completion is handled by the invoke result; the event only confirms the child ended.
          },
        });
        const result = parseCleanResult(out.parsed ?? JSON.parse(out.stdout));
        await finish(result);
      } catch (e) {
        const failure = toPooError(e);
        if (failure.output) {
          let parsed: CleanResult | null = null;
          try {
            parsed = parseCleanResult(JSON.parse(failure.output));
          } catch {
            parsed = null;
          }
          if (
            parsed &&
            (parsed.results !== undefined ||
              typeof parsed.cleaned === 'number' ||
              typeof parsed.freed_bytes === 'number')
          ) {
            await finish(parsed);
            return;
          }
        }
        const current = cleanRunRef.current;
        if (current && current.runId === runId) {
          updateCleanRun({ ...current, status: 'failed', message: errorText(failure) });
        }
        await reloadCachedReport();
      }
    },
    [cleanRequest, reloadCachedReport, updateCleanRun],
  );

  const cancelClean = useCallback(async () => {
    const run = cleanRunRef.current;
    if (!run || run.status !== 'running') return;
    updateCleanRun({ ...run, status: 'canceling' });
    try {
      await api.cancel(run.runId);
    } catch (e) {
      const current = cleanRunRef.current;
      if (current && current.runId === run.runId) {
        updateCleanRun({ ...current, status: 'running' });
      }
      setError(errorText(e));
    }
  }, [updateCleanRun]);

  const revealPath = useCallback(async (path: string) => {
    try {
      await api.openPath(path);
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  const flash = useCallback((message: string) => {
    setToast(message);
    if (toastTimer.current) clearTimeout(toastTimer.current);
    toastTimer.current = setTimeout(() => setToast(null), 2500);
  }, []);

  const skipOnboarding = useCallback(() => {
    markOnboardingSkipped();
    setShowOnboarding(false);
    setView('overview');
    void scanRef.current();
  }, []);

  const finishOnboarding = useCallback(async () => {
    await api.completeSetup();
    try {
      const out = await api.readConfig();
      setConfig(parseConfig(outputJson(out)));
    } catch {
      // The setup flag was saved; a config read is a best-effort refresh.
    }
    markOnboardingSkipped();
    setShowOnboarding(false);
    setView('overview');
    await scanRef.current();
  }, []);

  const startOnboarding = useCallback(() => {
    setShowOnboarding(true);
  }, []);

  const checkAppUpdate = useCallback(async () => {
    if (installingUpdate) return;
    setCheckingAppUpdate(true);
    setAppUpdate(null);
    setUpdateProgress(null);
    try {
      setAppUpdate(await api.checkAppUpdate());
    } catch (e) {
      setAppUpdate({
        status: 'error',
        currentVersion: status?.appVersion ?? '',
        version: null,
        notes: null,
        message: errorText(e),
      });
    } finally {
      setCheckingAppUpdate(false);
    }
  }, [installingUpdate, status?.appVersion]);

  const installAppUpdate = useCallback(async () => {
    if (installingUpdate || !appUpdate || appUpdate.status !== 'available' || !appUpdate.version) {
      return;
    }
    setInstallingUpdate(true);
    setUpdateProgress(null);
    try {
      await api.installAppUpdate();
    } catch (e) {
      setInstallingUpdate(false);
      setAppUpdate((current) =>
        current ? { ...current, status: 'error', message: errorText(e) } : current,
      );
      throw e;
    }
  }, [installingUpdate, appUpdate]);

  const value = useMemo<PooContextValue>(
    () => ({
      status,
      report,
      reportLoaded,
      scanning,
      scanProgress,
      scanError,
      error,
      dismissErrors,
      scan,
      reloadCachedReport,
      refreshStatus,
      view,
      setView,
      openBucket,
      filter,
      setFilter,
      resetFilter,
      inspectedId,
      setInspectedId,
      selection,
      toggleSelect,
      selectItems,
      clearSelection,
      selectedItems,
      cleanRequest,
      openPlanClean,
      openSelectionClean,
      openItemsClean,
      setCleanMode,
      closeClean,
      cleanRun,
      startClean,
      cancelClean,
      lastClean,
      revealPath,
      toast,
      flash,
      config,
      loadConfig,
      showOnboarding,
      finishOnboarding,
      skipOnboarding,
      startOnboarding,
      appUpdate,
      checkingAppUpdate,
      installingUpdate,
      updateProgress,
      checkAppUpdate,
      installAppUpdate,
      dataRevision,
    }),
    [
      status,
      report,
      reportLoaded,
      scanning,
      scanProgress,
      scanError,
      error,
      dismissErrors,
      scan,
      reloadCachedReport,
      refreshStatus,
      view,
      openBucket,
      filter,
      setFilter,
      resetFilter,
      inspectedId,
      selection,
      toggleSelect,
      selectItems,
      clearSelection,
      selectedItems,
      cleanRequest,
      openPlanClean,
      openSelectionClean,
      openItemsClean,
      setCleanMode,
      closeClean,
      cleanRun,
      startClean,
      cancelClean,
      lastClean,
      revealPath,
      toast,
      flash,
      config,
      loadConfig,
      showOnboarding,
      finishOnboarding,
      skipOnboarding,
      startOnboarding,
      appUpdate,
      checkingAppUpdate,
      installingUpdate,
      updateProgress,
      checkAppUpdate,
      installAppUpdate,
      dataRevision,
    ],
  );

  return <PooContext.Provider value={value}>{children}</PooContext.Provider>;
}

export function usePoo(): PooContextValue {
  const value = useContext(PooContext);
  if (!value) throw new Error('usePoo must be used inside PooProvider');
  return value;
}
