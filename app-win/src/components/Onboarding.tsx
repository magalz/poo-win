import { useCallback, useEffect, useRef, useState } from 'react';
import { api, errorText } from '../api';
import { outputJson, parseRoots, parseSchedules, type RootsInfo, type ScheduleList } from '../data';
import { formatAge, formatBytes } from '../format';
import { useI18n } from '../i18n/context';
import { findPlan, notInUseAreas, notInUseBytes } from '../model';
import { usePoo } from '../store';
import { ConfirmDialog } from './ConfirmDialog';
import { ErrorBanner } from './ErrorBanner';

type Step = 'welcome' | 'folders' | 'routines' | 'ready';
const STEPS: Step[] = ['welcome', 'folders', 'routines', 'ready'];

type RoutineAction = 'add' | 'enable' | 'disable' | 'keep';

interface RoutinePlan {
  nightly: RoutineAction;
  guard: RoutineAction;
  anyEnabled: boolean;
}

const ROUTINE_ACTION_KEY: Record<RoutineAction, string> = {
  add: 'windows.onboardingRoutineAdd',
  enable: 'windows.onboardingRoutineEnable',
  disable: 'windows.onboardingRoutineDisable',
  keep: 'windows.onboardingRoutineKeep',
};

function findSchedule(list: ScheduleList | null, id: string) {
  return list?.schedules.find((entry) => entry.schedule.id === id)?.schedule;
}

function planRoutines(list: ScheduleList, nightly: boolean, guardOn: boolean): RoutinePlan {
  const currentNightly = findSchedule(list, 'nightly');
  const nightlyAction: RoutineAction = nightly
    ? currentNightly
      ? currentNightly.enabled
        ? 'keep'
        : 'enable'
      : 'add'
    : currentNightly?.enabled
      ? 'disable'
      : 'keep';
  const currentGuard = findSchedule(list, 'guard');
  const guardAction: RoutineAction = guardOn
    ? currentGuard
      ? currentGuard.enabled
        ? 'keep'
        : 'enable'
      : 'add'
    : currentGuard?.enabled
      ? 'disable'
      : 'keep';
  const anyEnabled =
    nightly ||
    guardOn ||
    list.schedules.some(
      (entry) =>
        entry.schedule.id !== 'nightly' &&
        entry.schedule.id !== 'guard' &&
        entry.schedule.enabled,
    );
  return { nightly: nightlyAction, guard: guardAction, anyEnabled };
}

export function Onboarding() {
  const { t } = useI18n();
  const { report, scanning, scanProgress, scan, finishOnboarding, skipOnboarding, status } = usePoo();
  const [step, setStep] = useState<Step>('welcome');
  const [roots, setRoots] = useState<RootsInfo | null>(null);
  const [rootsLoading, setRootsLoading] = useState(false);
  const [path, setPath] = useState('');
  const [pendingRemove, setPendingRemove] = useState<string | null>(null);
  const [nightly, setNightly] = useState(true);
  const [guardOn, setGuardOn] = useState(true);
  const [schedules, setSchedules] = useState<ScheduleList | null>(null);
  const [routinesLoading, setRoutinesLoading] = useState(false);
  const [confirmRoutinesOpen, setConfirmRoutinesOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [finishing, setFinishing] = useState(false);
  const [routinesApplied, setRoutinesApplied] = useState(false);
  const readyScanStarted = useRef(false);

  const loadRoots = useCallback(async () => {
    setRootsLoading(true);
    try {
      const out = await api.listRoots();
      setRoots(parseRoots(outputJson(out)));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRootsLoading(false);
    }
  }, []);

  useEffect(() => {
    if (step === 'folders') void loadRoots();
  }, [step, loadRoots]);

  useEffect(() => {
    if (step !== 'routines') return;
    let active = true;
    setRoutinesLoading(true);
    void api
      .listSchedules()
      .then((out) => {
        if (!active) return;
        const list = parseSchedules(outputJson(out));
        setSchedules(list);
        const currentNightly = findSchedule(list, 'nightly');
        const currentGuard = findSchedule(list, 'guard');
        if (currentNightly) setNightly(currentNightly.enabled);
        if (currentGuard) setGuardOn(currentGuard.enabled);
        setError(null);
      })
      .catch((e: unknown) => {
        if (active) setError(errorText(e));
      })
      .finally(() => {
        if (active) setRoutinesLoading(false);
      });
    return () => {
      active = false;
    };
  }, [step]);

  useEffect(() => {
    if (step !== 'ready') {
      readyScanStarted.current = false;
      return;
    }
    if (scanning || readyScanStarted.current) return;
    const stale = !report || Date.now() / 1000 - report.scanned_at > 30 * 60;
    if (!stale) return;
    readyScanStarted.current = true;
    void scan();
  }, [step, scanning, report, scan]);

  const addRoot = async () => {
    const value = path.trim();
    if (!value) return;
    setBusy(true);
    try {
      await api.addRoot(value);
      setPath('');
      setError(null);
      await loadRoots();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const pickFolder = async () => {
    try {
      const picked = await api.pickFolder(t('windows.addFolder'));
      if (picked) setPath(picked);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const removeRoot = async (root: string) => {
    setBusy(true);
    try {
      await api.removeRoot(root);
      setPendingRemove(null);
      setError(null);
      await loadRoots();
    } catch (e) {
      setError(errorText(e));
      setPendingRemove(null);
    } finally {
      setBusy(false);
    }
  };

  const prepareRoutines = async () => {
    setBusy(true);
    try {
      const out = await api.listSchedules();
      setSchedules(parseSchedules(outputJson(out)));
      setConfirmRoutinesOpen(true);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const applyRoutines = async () => {
    setBusy(true);
    setConfirmRoutinesOpen(false);
    try {
      const out = await api.listSchedules();
      const current = parseSchedules(outputJson(out));
      setSchedules(current);
      const currentNightly = findSchedule(current, 'nightly');
      if (nightly) {
        if (!currentNightly) await api.addSchedulePreset('nightly');
        else if (!currentNightly.enabled) await api.enableSchedule('nightly');
      } else if (currentNightly?.enabled) {
        await api.disableSchedule('nightly');
      }
      const currentGuard = findSchedule(current, 'guard');
      if (guardOn) {
        if (!currentGuard) await api.setGuard(true, '5G', '20G');
        else if (!currentGuard.enabled) await api.enableSchedule('guard');
      } else if (currentGuard?.enabled) {
        await api.disableSchedule('guard');
      }
      try {
        const refreshed = await api.listSchedules();
        setSchedules(parseSchedules(outputJson(refreshed)));
      } catch {
      }
      setRoutinesApplied(true);
      setError(null);
      setStep('ready');
    } catch (e) {
      setError(errorText(e));
      try {
        const refreshed = await api.listSchedules();
        setSchedules(parseSchedules(outputJson(refreshed)));
      } catch {
      }
    } finally {
      setBusy(false);
    }
  };

  const next = () => {
    if (step === 'routines') {
      void prepareRoutines();
      return;
    }
    const index = STEPS.indexOf(step);
    if (index >= 0 && index < STEPS.length - 1) setStep(STEPS[index + 1]);
  };

  const back = () => {
    const index = STEPS.indexOf(step);
    if (index > 0) setStep(STEPS[index - 1]);
  };

  const finish = async () => {
    setFinishing(true);
    try {
      await finishOnboarding();
    } catch (e) {
      setError(errorText(e));
      setFinishing(false);
    }
  };

  const stale = report ? findPlan(report, 'stale') : undefined;
  const safeBytes = stale?.bytes ?? (report ? notInUseBytes(report) : 0);
  const areas = report ? notInUseAreas(report, 4) : [];
  const stepIndex = STEPS.indexOf(step);
  const projects = report?.projects.length ?? 0;

  return (
    <div className="onboarding-shell">
      <div className="onboarding-top">
        <div className="onboarding-brand">
          <span className="brand-mark" aria-hidden="true">
            P
          </span>
          <span>Poo</span>
        </div>
        <div className="onboarding-progress" aria-label={t('windows.onboardingProgress', { step: stepIndex + 1, total: STEPS.length })}>
          {STEPS.map((s, index) => (
            <span key={s} className={`progress-dot${index <= stepIndex ? ' active' : ''}`} />
          ))}
        </div>
        <button type="button" className="link-button" onClick={skipOnboarding}>
          {t('windows.skipSetup')}
        </button>
      </div>

      <main className="onboarding-main">
        {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
        {step === 'welcome' && (
          <section className="onboarding-card card">
            <h1>{t('windows.onboardingWelcomeTitle')}</h1>
            <p className="onboarding-lead">{t('windows.onboardingWelcomeBody')}</p>
            <ul className="onboarding-bullets">
              <li>{t('windows.onboardingBulletScan')}</li>
              <li>{t('windows.onboardingBulletSafe')}</li>
              <li>{t('windows.onboardingBulletConfirm')}</li>
              <li>{t('windows.onboardingBulletAgents')}</li>
            </ul>
            <p className="section-note">{t('windows.onboardingNotMac')}</p>
            <div className="onboarding-actions">
              <button type="button" className="primary-button" onClick={next}>
                {t('windows.getStarted')}
              </button>
            </div>
          </section>
        )}

        {step === 'folders' && (
          <section className="onboarding-card card">
            <h1>{t('windows.onboardingFoldersTitle')}</h1>
            <p className="onboarding-lead">{t('windows.onboardingFoldersBody')}</p>
            {rootsLoading && !roots ? (
              <p className="loading-note">{t('windows.loading')}</p>
            ) : roots && roots.roots.length > 0 ? (
              <>
                {roots.detected && <p className="section-note">{t('windows.rootsDetected')}</p>}
                <ul className="data-list" aria-label={t('windows.onboardingFoldersTitle')}>
                  {roots.roots.map((root) => (
                    <li key={root} className="data-row">
                      <div className="row-main">
                        <span className="row-name path-text">{root}</span>
                        {report && (
                          <span className="row-sub">
                            {t('windows.projectsInRoot', {
                              count: report.projects.filter((p) => p.path.toLowerCase().startsWith(root.replace(/^~/, status?.homeDir ?? '').toLowerCase())).length,
                            })}
                          </span>
                        )}
                      </div>
                      <button
                        type="button"
                        className="secondary-button small"
                        disabled={busy}
                        onClick={() => setPendingRemove(root)}
                      >
                        {t('windows.removeRoot')}
                      </button>
                    </li>
                  ))}
                </ul>
              </>
            ) : (
              <p className="onboarding-lead">{t('windows.noRootsFound')}</p>
            )}
            <div className="onboarding-path-row">
              <label className="inline-field grow">
                <span>{t('windows.addFolder')}</span>
                <input
                  type="text"
                  value={path}
                  placeholder={t('windows.folderPlaceholder')}
                  aria-label={t('windows.addFolder')}
                  onChange={(event) => setPath(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') void addRoot();
                  }}
                />
              </label>
              <button type="button" className="secondary-button" disabled={busy} onClick={() => void pickFolder()}>
                {t('windows.browse')}
              </button>
              <button type="button" className="secondary-button" disabled={busy || !path.trim()} onClick={() => void addRoot()}>
                {t('windows.add')}
              </button>
            </div>
            <p className="section-note">{t('windows.onboardingPermissionsNote')}</p>
            <div className="onboarding-actions">
              <button type="button" className="secondary-button" onClick={back}>
                {t('windows.back')}
              </button>
              <button type="button" className="primary-button" onClick={next}>
                {t('windows.continue')}
              </button>
            </div>
          </section>
        )}

        {step === 'routines' && (
          <section className="onboarding-card card">
            <h1>{t('windows.onboardingRoutinesTitle')}</h1>
            <p className="onboarding-lead">{t('windows.onboardingRoutinesBody')}</p>
            <label className="setting-row">
              <span>
                <strong>{t('windows.nightlyCleanup')}</strong>
                <span className="row-sub">{t('windows.nightlyCleanupDetail')}</span>
              </span>
              <input type="checkbox" checked={nightly} onChange={(event) => setNightly(event.target.checked)} />
            </label>
            <label className="setting-row">
              <span>
                <strong>{t('windows.lowDiskGuard')}</strong>
                <span className="row-sub">{t('windows.lowDiskGuardDetail')}</span>
              </span>
              <input type="checkbox" checked={guardOn} onChange={(event) => setGuardOn(event.target.checked)} />
            </label>
            <p className="section-note">{t('windows.schedulesNeedTask')}</p>
            {routinesLoading && !schedules && <p className="loading-note">{t('windows.loading')}</p>}
            <div className="onboarding-actions">
              <button type="button" className="secondary-button" onClick={back} disabled={busy}>
                {t('windows.back')}
              </button>
              <button type="button" className="primary-button" onClick={next} disabled={busy}>
                {busy ? t('windows.working') : t('windows.continue')}
              </button>
            </div>
          </section>
        )}

        {step === 'ready' && (
          <section className="onboarding-card card">
            <h1>{t('windows.onboardingReadyTitle')}</h1>
            {scanning ? (
              <>
                <p className="onboarding-lead">{t('windows.onboardingReadyScanning')}</p>
                {scanProgress && (
                  <p className="section-note" role="status">
                    {t('windows.scanProgress', {
                      phase: scanProgress.phase,
                      files: scanProgress.files,
                      items: scanProgress.items,
                    })}
                  </p>
                )}
              </>
            ) : report ? (
              <>
                <div className="onboarding-big">{safeBytes > 0 ? formatBytes(safeBytes) : t('windows.allClean')}</div>
                <p className="onboarding-lead">
                  {safeBytes > 0 ? t('windows.onboardingCanFree') : t('windows.onboardingNothingToClean')}
                </p>
                <p className="section-note">
                  {t('windows.onboardingFound', {
                    projects,
                    items: report.items.length,
                    age: formatAge(report.scanned_at, Date.now(), t),
                  })}
                </p>
                {areas.length > 0 && (
                  <ul className="data-list compact-list">
                    {areas.map((a) => (
                      <li key={`${a.bucket.id}/${a.group}`} className="data-row">
                        <span className="row-name">{a.group}</span>
                        <span className="row-size">{formatBytes(a.reclaim)}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </>
            ) : (
              <p className="onboarding-lead">{t('windows.onboardingNoReport')}</p>
            )}
            {routinesApplied && <p className="section-note">{t('windows.routinesSaved')}</p>}
            <p className="section-note">{t('windows.onboardingDoneNote')}</p>
            <div className="onboarding-actions">
              <button type="button" className="secondary-button" onClick={back} disabled={finishing}>
                {t('windows.back')}
              </button>
              {!scanning && (
                <button type="button" className="secondary-button" onClick={() => void scan()} disabled={finishing}>
                  {t('windows.scan')}
                </button>
              )}
              <button type="button" className="primary-button" onClick={() => void finish()} disabled={finishing || scanning}>
                {finishing ? t('windows.working') : t('windows.finishSetup')}
              </button>
            </div>
          </section>
        )}
      </main>

      {pendingRemove && (
        <ConfirmDialog
          title={t('windows.confirmRemoveRootTitle')}
          body={<p>{t('windows.confirmRemoveRootBody', { path: pendingRemove })}</p>}
          confirmLabel={t('windows.removeRoot')}
          danger
          busy={busy}
          onCancel={() => setPendingRemove(null)}
          onConfirm={() => void removeRoot(pendingRemove)}
        />
      )}
      {confirmRoutinesOpen && schedules && (
        <ConfirmDialog
          title={t('windows.onboardingRoutinesConfirmTitle')}
          body={
            <>
              <p>{t('windows.onboardingRoutinesConfirmIntro')}</p>
              <ul className="confirm-list">
                <li>
                  {t('windows.nightlyCleanup')}: {t(ROUTINE_ACTION_KEY[planRoutines(schedules, nightly, guardOn).nightly])}
                </li>
                <li>
                  {t('windows.lowDiskGuard')}: {t(ROUTINE_ACTION_KEY[planRoutines(schedules, nightly, guardOn).guard])}
                </li>
              </ul>
              <p>
                {t(
                  planRoutines(schedules, nightly, guardOn).anyEnabled
                    ? 'windows.onboardingRoutinesSchedulerOn'
                    : 'windows.onboardingRoutinesSchedulerOff',
                )}
              </p>
            </>
          }
          confirmLabel={t('windows.continue')}
          busy={busy}
          onCancel={() => setConfirmRoutinesOpen(false)}
          onConfirm={() => void applyRoutines()}
        />
      )}
    </div>
  );
}
