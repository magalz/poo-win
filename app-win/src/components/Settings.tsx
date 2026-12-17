import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { api, errorText, newRunId, type TerminalCliStatus } from '../api';
import {
  isValidSettingValue,
  outputJson,
  parseHooks,
  parseIntegrations,
  parseLoginItem,
  parseRoots,
  parseRules,
  parseSchedulePresets,
  parseSchedules,
  parseUpdateCheck,
  type BackupConfig,
  type HookAgentValue,
  type HooksStatus,
  type IntegrationAgentValue,
  type IntegrationStatus,
  type LoginItemStatus,
  type RootsInfo,
  type RuleRecord,
  type SafetyListValue,
  type ScheduleList,
  type SchedulePreset,
  type SchedulePresetValue,
  type SettingKeyValue,
} from '../data';
import { formatAge, formatBytes } from '../format';
import { LOCALES, type Locale } from '../i18n';
import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import type { TextSize } from '../textScale';
import { ConfirmDialog } from './ConfirmDialog';
import { ErrorBanner } from './ErrorBanner';

type TabId = 'general' | 'cleaning' | 'schedules' | 'agents' | 'rules' | 'about';

interface PendingAction {
  title: string;
  body?: ReactNode;
  label: string;
  danger?: boolean;
  busyCancelLabel?: string;
  cancelBusy?: () => void | Promise<void>;
  run: () => Promise<void>;
}

function useConfirmAction(setError: (message: string | null) => void) {
  const [pending, setPending] = useState<PendingAction | null>(null);
  const [busy, setBusy] = useState(false);
  const ask = useCallback((action: PendingAction) => setPending(action), []);
  const dialog = pending ? (
    <ConfirmDialog
      title={pending.title}
      body={pending.body}
      confirmLabel={pending.label}
      danger={pending.danger}
      busy={busy}
      busyCancelLabel={pending.busyCancelLabel}
      onBusyCancel={
        pending.cancelBusy
          ? () => {
              void pending.cancelBusy?.();
            }
          : undefined
      }
      onCancel={() => setPending(null)}
      onConfirm={() => {
        setBusy(true);
        setError(null);
        void pending
          .run()
          .then(() => setPending(null))
          .catch((e: unknown) => {
            setPending(null);
            setError(errorText(e));
          })
          .finally(() => setBusy(false));
      }}
    />
  ) : null;
  return { ask, dialog, busy };
}

const TABS: Array<{ id: TabId; labelKey: string }> = [
  { id: 'general', labelKey: 'windows.settingsGeneral' },
  { id: 'cleaning', labelKey: 'windows.settingsCleaning' },
  { id: 'schedules', labelKey: 'windows.settingsSchedules' },
  { id: 'agents', labelKey: 'windows.settingsAgents' },
  { id: 'rules', labelKey: 'windows.settingsRules' },
  { id: 'about', labelKey: 'windows.about' },
];

export function Settings({
  themePref,
  onThemeChange,
  textSize,
  onTextSizeChange,
}: {
  themePref: 'system' | 'light' | 'dark';
  onThemeChange: (pref: 'system' | 'light' | 'dark') => void;
  textSize: TextSize;
  onTextSizeChange: (size: TextSize) => void;
}) {
  const { t } = useI18n();
  const [tab, setTab] = useState<TabId>('general');

  return (
    <div className="settings-view">
      <div className="settings-tabs" role="tablist" aria-label={t('windows.settings')}>
        {TABS.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={tab === item.id}
            className={`chip${tab === item.id ? ' active' : ''}`}
            onClick={() => setTab(item.id)}
          >
            {t(item.labelKey)}
          </button>
        ))}
      </div>
      {tab === 'general' && (
        <GeneralSettings
          themePref={themePref}
          onThemeChange={onThemeChange}
          textSize={textSize}
          onTextSizeChange={onTextSizeChange}
        />
      )}
      {tab === 'cleaning' && <CleaningSettings />}
      {tab === 'schedules' && <SchedulesSettings />}
      {tab === 'agents' && <AgentsSettings />}
      {tab === 'rules' && <RulesSettings />}
      {tab === 'about' && <AboutSettings />}
    </div>
  );
}

function GeneralSettings({
  themePref,
  onThemeChange,
  textSize,
  onTextSizeChange,
}: {
  themePref: 'system' | 'light' | 'dark';
  onThemeChange: (pref: 'system' | 'light' | 'dark') => void;
  textSize: TextSize;
  onTextSizeChange: (size: TextSize) => void;
}) {
  const { t, locale, setLocale } = useI18n();
  const {
    status,
    config,
    loadConfig,
    revealPath,
    startOnboarding,
    flash,
    scanning,
    cleanRun,
    appUpdate,
    checkingAppUpdate,
    installingUpdate,
    updateProgress,
    checkAppUpdate,
    installAppUpdate,
  } = usePoo();
  const [roots, setRoots] = useState<RootsInfo | null>(null);
  const [rootsLoading, setRootsLoading] = useState(true);
  const [rootPath, setRootPath] = useState('');
  const [login, setLogin] = useState<LoginItemStatus | null>(null);
  const [loginLoading, setLoginLoading] = useState(true);
  const [loginError, setLoginError] = useState<string | null>(null);
  const [terminalCli, setTerminalCli] = useState<TerminalCliStatus | null>(null);
  const [terminalCliLoading, setTerminalCliLoading] = useState(true);
  const [terminalCliError, setTerminalCliError] = useState<string | null>(null);
  const [installingTerminalCli, setInstallingTerminalCli] = useState(false);
  const [update, setUpdate] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { ask, dialog, busy } = useConfirmAction(setError);
  const updateBusy = scanning || cleanRun?.status === 'running' || cleanRun?.status === 'canceling';

  const loadRoots = useCallback(async () => {
    setRootsLoading(true);
    try {
      const out = await api.listRoots();
      setRoots(parseRoots(outputJson(out)));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setRootsLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadRoots();
    void loadConfig();
    void api
      .getLoginItem()
      .then((value) => {
        setLogin(parseLoginItem(value));
        setLoginError(null);
      })
      .catch((e: unknown) => setLoginError(errorText(e)))
      .finally(() => setLoginLoading(false));
    void api
      .terminalCliStatus()
      .then((value) => {
        setTerminalCli(value);
        setTerminalCliError(null);
      })
      .catch((e: unknown) => setTerminalCliError(errorText(e)))
      .finally(() => setTerminalCliLoading(false));
  }, [loadRoots, loadConfig]);

  const installTerminalCli = async () => {
    setInstallingTerminalCli(true);
    setTerminalCliError(null);
    try {
      setTerminalCli(await api.installTerminalCli());
    } catch (e) {
      setTerminalCliError(errorText(e));
    } finally {
      setInstallingTerminalCli(false);
    }
  };

  const pickFolder = async () => {
    try {
      const picked = await api.pickFolder(t('windows.addFolder'));
      if (picked) setRootPath(picked);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const addRoot = () => {
    const path = rootPath.trim();
    if (!path) return;
    ask({
      title: t('windows.confirmAddRootTitle'),
      body: <p>{t('windows.confirmAddRootBody', { path })}</p>,
      label: t('windows.addFolder'),
      run: async () => {
        await api.addRoot(path);
        setRootPath('');
        await loadRoots();
        await loadConfig();
        flash(t('windows.saved'));
      },
    });
  };

  const removeRoot = (path: string) => {
    ask({
      title: t('windows.confirmRemoveRootTitle'),
      body: <p>{t('windows.confirmRemoveRootBody', { path })}</p>,
      label: t('windows.removeRoot'),
      danger: true,
      run: async () => {
        await api.removeRoot(path);
        await loadRoots();
        await loadConfig();
        flash(t('windows.saved'));
      },
    });
  };

  const toggleLogin = () => {
    const next = !(login?.enabled ?? false);
    ask({
      title: next ? t('windows.confirmLoginOnTitle') : t('windows.confirmLoginOffTitle'),
      body: <p>{next ? t('windows.confirmLoginOnBody') : t('windows.confirmLoginOffBody')}</p>,
      label: next ? t('windows.enable') : t('windows.disable'),
      run: async () => {
        const result = await api.setLoginItem(next);
        setLogin(parseLoginItem(result));
      },
    });
  };

  const setBoolSetting = (key: SettingKeyValue, value: boolean, title: string, body: string) => {
    ask({
      title,
      body: <p>{body}</p>,
      label: t('windows.save'),
      run: async () => {
        await api.setConfig(key, value ? 'true' : 'false');
        await loadConfig();
      },
    });
  };

  const checkUpdates = async () => {
    setChecking(true);
    setUpdate(null);
    try {
      const out = await api.checkUpdates();
      const parsed = parseUpdateCheck(outputJson(out));
      if (!parsed) setUpdate(t('windows.updateUnavailable'));
      else if (parsed.update_available) setUpdate(t('windows.updateAvailable', { latest: parsed.latest, current: parsed.current }));
      else setUpdate(t('windows.updateLatest', { current: parsed.current }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setChecking(false);
    }
  };

  const installUpdate = () => {
    if (!appUpdate || appUpdate.status !== 'available' || !appUpdate.version) return;
    const version = appUpdate.version;
    ask({
      title: t('windows.confirmInstallUpdateTitle', { version }),
      body: <p>{t('windows.confirmInstallUpdateBody')}</p>,
      label: t('windows.installUpdate'),
      run: async () => {
        await installAppUpdate();
      },
    });
  };

  const updateProgressLabel = (): string => {
    if (!updateProgress) return t('windows.updateDownloadingPercent', { percent: 0 });
    if (updateProgress.done) return t('windows.updateInstalling');
    if (updateProgress.total && updateProgress.total > 0) {
      const percent = Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100));
      return t('windows.updateDownloadingPercent', { percent });
    }
    return t('windows.updateDownloadingBytes', { done: formatBytes(updateProgress.downloaded) });
  };

  return (
    <div className="settings-panels">
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      <section className="card settings-section">
        <h2 className="section-title">{t('windows.appearance')}</h2>
        <label className="setting-row">
          <span>{t('windows.theme')}</span>
          <select
            value={themePref}
            aria-label={t('windows.themeLabel')}
            onChange={(event) => onThemeChange(event.target.value as 'system' | 'light' | 'dark')}
          >
            <option value="system">{t('windows.themeSystem')}</option>
            <option value="light">{t('windows.themeLight')}</option>
            <option value="dark">{t('windows.themeDark')}</option>
          </select>
        </label>
        <label className="setting-row">
          <span>{t('windows.textSize')}</span>
          <select
            value={textSize}
            aria-label={t('windows.textSize')}
            onChange={(event) => onTextSizeChange(event.target.value as TextSize)}
          >
            <option value="default">{t('windows.textSizeDefault')}</option>
            <option value="large">{t('windows.textSizeLarge')}</option>
            <option value="larger">{t('windows.textSizeLarger')}</option>
            <option value="largest">{t('windows.textSizeLargest')}</option>
          </select>
        </label>
        <label className="setting-row">
          <span>{t('windows.language')}</span>
          <select
            value={locale}
            aria-label={t('windows.language')}
            onChange={(event) => setLocale(event.target.value as Locale)}
          >
            {LOCALES.map((code) => (
              <option key={code} value={code}>
                {code}
              </option>
            ))}
          </select>
        </label>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.devFolders')}</h2>
        {rootsLoading && !roots && <p className="loading-note">{t('windows.loading')}</p>}
        {!rootsLoading && roots && (
          <p className="section-note">
            {roots.detected ? t('windows.rootsDetected') : t('windows.rootsConfigured')}
          </p>
        )}
        {!rootsLoading && roots && roots.roots.length > 0 && (
          <ul className="data-list compact-list">
            {roots.roots.map((root) => (
              <li key={root} className="data-row">
                <span className="row-name path-text">{root}</span>
                <button type="button" className="secondary-button small" disabled={busy} onClick={() => removeRoot(root)}>
                  {t('windows.removeRoot')}
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="onboarding-path-row">
          <label className="inline-field grow">
            <span>{t('windows.addFolder')}</span>
            <input
              type="text"
              value={rootPath}
              placeholder={t('windows.folderPlaceholder')}
              aria-label={t('windows.addFolder')}
              onChange={(event) => setRootPath(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') addRoot();
              }}
            />
          </label>
          <button type="button" className="secondary-button" disabled={busy} onClick={() => void pickFolder()}>
            {t('windows.browse')}
          </button>
          <button type="button" className="secondary-button" disabled={!rootPath.trim() || busy} onClick={addRoot}>
            {t('windows.add')}
          </button>
        </div>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.startup')}</h2>
        <label className="setting-row">
          <span>
            <strong>{t('windows.openAtLogin')}</strong>
            <span className="row-sub">{t('windows.openAtLoginDetail')}</span>
          </span>
          <input
            type="checkbox"
            checked={login?.enabled ?? false}
            aria-label={t('windows.openAtLogin')}
            disabled={busy || loginLoading || loginError !== null || !login}
            onChange={toggleLogin}
          />
        </label>
        {loginLoading && <p className="loading-note">{t('windows.loading')}</p>}
        {loginError && <p className="row-sub" role="alert">{loginError}</p>}
        {login?.command && <p className="section-note path-text">{login.command}</p>}
        <div className="section-toolbar">
          <button type="button" className="secondary-button" onClick={() => startOnboarding()}>
            {t('windows.runSetupAgain')}
          </button>
        </div>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.terminalCliTitle')}</h2>
        {terminalCliLoading && <p className="loading-note">{t('windows.loading')}</p>}
        {terminalCliError && (
          <p className="row-sub" role="alert">
            {terminalCliError}
          </p>
        )}
        {terminalCli && terminalCli.state === 'installed' && (
          <>
            <p className="section-note">{t('windows.terminalCliInstalled')}</p>
            {terminalCli.path && <p className="section-note path-text">{terminalCli.path}</p>}
          </>
        )}
        {terminalCli && terminalCli.state === 'separate' && (
          <p className="section-note">{t('windows.terminalCliSeparate', { path: terminalCli.path ?? 'poo' })}</p>
        )}
        {terminalCli && terminalCli.state === 'not_installed' && (
          <>
            <p className="section-note">{t('windows.terminalCliNote')}</p>
            <div className="onboarding-path-row">
              <button
                type="button"
                id="terminal-cli-install"
                className="secondary-button"
                disabled={installingTerminalCli}
                onClick={() => void installTerminalCli()}
              >
                {installingTerminalCli ? t('windows.working') : t('windows.terminalCliInstall')}
              </button>
            </div>
          </>
        )}
        {terminalCli && terminalCli.state === 'unavailable' && (
          <p className="section-note">{t('windows.terminalCliUnavailable')}</p>
        )}
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.updates')}</h2>
        <label className="setting-row">
          <span>{t('windows.updatesCheck')}</span>
          <input
            type="checkbox"
            checked={config?.updates.check ?? true}
            aria-label={t('windows.updatesCheck')}
            disabled={busy || !config}
            onChange={(event) =>
              setBoolSetting(
                'updates.check',
                event.target.checked,
                t('windows.confirmSettingTitle'),
                t('windows.confirmSettingBody', { key: 'updates.check', value: String(event.target.checked) }),
              )
            }
          />
        </label>
        <label className="setting-row">
          <span>{t('windows.updatesAuto')}</span>
          <input
            type="checkbox"
            checked={config?.updates.auto ?? true}
            aria-label={t('windows.updatesAuto')}
            disabled={busy || !config}
            onChange={(event) =>
              setBoolSetting(
                'updates.auto',
                event.target.checked,
                t('windows.confirmSettingTitle'),
                t('windows.confirmSettingBody', { key: 'updates.auto', value: String(event.target.checked) }),
              )
            }
          />
        </label>
        <div className="section-toolbar">
          <button type="button" className="secondary-button" disabled={checkingAppUpdate || installingUpdate} onClick={() => void checkAppUpdate()}>
            {checkingAppUpdate ? t('windows.working') : t('windows.checkForUpdates')}
          </button>
          {installingUpdate && <span className="row-sub" role="status">{updateProgressLabel()}</span>}
        </div>
        {appUpdate && appUpdate.status === 'available' && (
          <>
            <p role="status">
              {t('windows.appUpdateAvailable', {
                latest: appUpdate.version ?? '',
                current: appUpdate.currentVersion,
              })}
            </p>
            {appUpdate.notes && <p className="section-note update-notes">{appUpdate.notes}</p>}
            <div className="section-toolbar">
              <button
                type="button"
                className="primary-button"
                disabled={installingUpdate || updateBusy}
                onClick={installUpdate}
              >
                {installingUpdate ? t('windows.working') : t('windows.installUpdate')}
              </button>
              {updateBusy && <span className="row-sub" role="status">{t('windows.updateBusy')}</span>}
            </div>
          </>
        )}
        {appUpdate?.status === 'upToDate' && (
          <p role="status">{t('windows.appUpdateLatest', { current: appUpdate.currentVersion })}</p>
        )}
        {appUpdate?.status === 'notConfigured' && (
          <p role="status">{t('windows.updateNotConfigured')}</p>
        )}
        {appUpdate?.status === 'error' && (
          <p role="alert">{t('windows.updateCheckFailed', { message: appUpdate.message ?? '' })}</p>
        )}
        <p className="section-note">{t('windows.updateInstallLater')}</p>
        <h3 className="subsection-title">{t('windows.cliUpdates')}</h3>
        <p className="section-note">{t('windows.updateCliNote')}</p>
        <div className="section-toolbar">
          <button type="button" className="secondary-button" disabled={checking} onClick={() => void checkUpdates()}>
            {checking ? t('windows.working') : t('windows.checkCliUpdates')}
          </button>
          {update && <span className="row-sub" role="status">{update}</span>}
        </div>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.privacy')}</h2>
        <label className="setting-row">
          <span>
            <strong>{t('windows.telemetry')}</strong>
            <span className="row-sub">{t('windows.telemetryDetail')}</span>
          </span>
          <input
            type="checkbox"
            checked={config?.telemetry.enabled ?? false}
            aria-label={t('windows.telemetry')}
            disabled={busy || !config}
            onChange={(event) =>
              setBoolSetting(
                'telemetry.enabled',
                event.target.checked,
                t('windows.confirmSettingTitle'),
                t('windows.confirmSettingBody', { key: 'telemetry.enabled', value: String(event.target.checked) }),
              )
            }
          />
        </label>
      </section>

      {status && (
        <section className="card settings-section">
          <h2 className="section-title">{t('windows.dataFolders')}</h2>
          <dl className="settings-facts">
            <div className="settings-fact">
              <dt>{t('windows.configFolder')}</dt>
              <dd title={status.configDir}>{status.configDir}</dd>
            </div>
            <div className="settings-fact">
              <dt>{t('windows.stateFolder')}</dt>
              <dd title={status.stateDir}>{status.stateDir}</dd>
            </div>
          </dl>
          <div className="section-toolbar">
            <button type="button" className="secondary-button small" onClick={() => void revealPath(status.configDir)}>
              {t('windows.openConfigFolder')}
            </button>
            <button type="button" className="secondary-button small" onClick={() => void revealPath(status.stateDir)}>
              {t('windows.openStateFolder')}
            </button>
          </div>
        </section>
      )}
      {dialog}
    </div>
  );
}

type ScanDraft = Record<
  'pace' | 'hot_minutes' | 'warm_days' | 'idle_days' | 'idle_hours' | 'keep_recent_checkouts' | 'landed_idle_hours' | 'worktree_idle_hours',
  string
>;

function CleaningSettings() {
  const { t } = useI18n();
  const { config, loadConfig, flash } = usePoo();
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<ScanDraft | null>(null);
  const [newEntry, setNewEntry] = useState<Record<SafetyListValue, string>>({
    keep: '',
    check_first: '',
    disposable: '',
  });
  const { ask, dialog, busy } = useConfirmAction(setError);

  useEffect(() => {
    void loadConfig();
  }, [loadConfig]);

  useEffect(() => {
    if (!config) return;
    setDraft({
      pace: config.scan.pace,
      hot_minutes: String(config.scan.hot_minutes),
      warm_days: String(config.scan.warm_days),
      idle_days: String(config.scan.idle_days),
      idle_hours: String(config.scan.idle_hours),
      keep_recent_checkouts: String(config.scan.keep_recent_checkouts),
      landed_idle_hours: String(config.scan.landed_idle_hours),
      worktree_idle_hours: String(config.scan.worktree_idle_hours),
    });
  }, [config]);

  const changeTier = (key: 'safety.auto_max_tier' | 'agents.auto_clean_max_tier', value: string) => {
    ask({
      title: t('windows.confirmSettingTitle'),
      body: <p>{t('windows.confirmSettingBody', { key, value })}</p>,
      label: t('windows.save'),
      run: async () => {
        await api.setConfig(key, value);
        await loadConfig();
      },
    });
  };

  const saveScan = () => {
    if (!draft || !config) return;
    const changes: Array<[SettingKeyValue, string, string]> = [];
    const compare = (key: SettingKeyValue, label: string, next: string, before: string | number) => {
      if (next.trim() !== String(before).trim()) changes.push([key, label, next.trim()]);
    };
    compare('scan.pace', t('windows.pace'), draft.pace, config.scan.pace);
    compare('scan.hot_minutes', t('windows.scanHotMinutes'), draft.hot_minutes, config.scan.hot_minutes);
    compare('scan.warm_days', t('windows.scanWarmDays'), draft.warm_days, config.scan.warm_days);
    compare('scan.idle_days', t('windows.scanIdleDays'), draft.idle_days, config.scan.idle_days);
    compare('scan.idle_hours', t('windows.scanIdleHours'), draft.idle_hours, config.scan.idle_hours);
    compare('scan.keep_recent_checkouts', t('windows.keepRecent'), draft.keep_recent_checkouts, config.scan.keep_recent_checkouts);
    compare('scan.landed_idle_hours', t('windows.landedIdle'), draft.landed_idle_hours, config.scan.landed_idle_hours);
    compare('scan.worktree_idle_hours', t('windows.worktreeIdle'), draft.worktree_idle_hours, config.scan.worktree_idle_hours);
    if (changes.length === 0) return;
    const invalid = changes.find(([key, , value]) => !isValidSettingValue(key, value));
    if (invalid) {
      setError(t('windows.invalidSettingValue', { setting: invalid[1], value: invalid[2] }));
      return;
    }
    ask({
      title: t('windows.confirmCleaningTitle'),
      body: (
        <ul className="confirm-list">
          {changes.map(([key, , value]) => (
            <li key={key}>{key} = {value}</li>
          ))}
        </ul>
      ),
      label: t('windows.save'),
      run: async () => {
        try {
          if (changes.length === 1) {
            await api.setConfig(changes[0][0], changes[0][2]);
          } else {
            await api.setConfigs(changes.map(([key, , value]) => ({ key, value })));
          }
          await loadConfig();
          flash(t('windows.saved'));
        } catch (e) {
          await loadConfig();
          throw new Error(`${errorText(e)}\n${t('windows.settingsPartialFailure')}`);
        }
      },
    });
  };

  const editList = (list: SafetyListValue, entry: string, add: boolean) => {
    ask({
      title: add ? t('windows.confirmAddSafetyTitle') : t('windows.confirmRemoveSafetyTitle'),
      body: <p>{t('windows.confirmSafetyBody', { entry, list: t(safetyTitleKey(list)) })}</p>,
      label: add ? t('windows.add') : t('windows.remove'),
      danger: !add,
      run: async () => {
        await api.editSafetyList(list, entry, add);
        if (add) setNewEntry((current) => ({ ...current, [list]: '' }));
        await loadConfig();
      },
    });
  };

  if (!config) {
    return (
      <div className="settings-panels">
        {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
        <p className="loading-note">{t('windows.loading')}</p>
      </div>
    );
  }

  const safety = config.safety;
  const lists: Array<{ id: SafetyListValue; titleKey: string; entries: string[] }> = [
    { id: 'keep', titleKey: 'windows.safetyKeep', entries: safety.keep },
    { id: 'check_first', titleKey: 'windows.safetyCheckFirst', entries: safety.check_first },
    { id: 'disposable', titleKey: 'windows.safetyDisposable', entries: safety.disposable },
  ];

  return (
    <div className="settings-panels">
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      <section className="card settings-section">
        <h2 className="section-title">{t('windows.onItsOwn')}</h2>
        <label className="setting-row">
          <span>{t('windows.autoMaxTier')}</span>
          <select
            value={safety.auto_max_tier}
            aria-label={t('windows.autoMaxTier')}
            disabled={busy}
            onChange={(event) => changeTier('safety.auto_max_tier', event.target.value)}
          >
            <option value="junk">{t('windows.tierJunkOnly')}</option>
            <option value="cold">{t('windows.tierUnused')}</option>
            <option value="idle">{t('windows.tierUnusedIdle')}</option>
            <option value="warm">{t('windows.tierNotActive')}</option>
          </select>
        </label>
        <label className="setting-row">
          <span>{t('windows.agentAutoTier')}</span>
          <select
            value={config.agents.auto_clean_max_tier}
            aria-label={t('windows.agentAutoTier')}
            disabled={busy}
            onChange={(event) => changeTier('agents.auto_clean_max_tier', event.target.value)}
          >
            <option value="junk">{t('windows.tierJunkOnly')}</option>
            <option value="cold">{t('windows.tierUnused')}</option>
            <option value="idle">{t('windows.tierUnusedIdle')}</option>
            <option value="warm">{t('windows.tierNotActive')}</option>
          </select>
        </label>
        <p className="section-note">{t('windows.autoTierNote')}</p>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.scanWindows')}</h2>
        {draft && (
          <>
            <label className="setting-row">
              <span>{t('windows.pace')}</span>
              <select
                value={draft.pace}
                aria-label={t('windows.pace')}
                onChange={(event) => setDraft({ ...draft, pace: event.target.value })}
              >
                <option value="relaxed">{t('windows.paceRelaxed')}</option>
                <option value="default">{t('windows.paceDefault')}</option>
                <option value="eager">{t('windows.paceEager')}</option>
              </select>
            </label>
            <label className="setting-row">
              <span>{t('windows.scanHotMinutes')}</span>
              <input type="number" min={5} max={720} step={5} value={draft.hot_minutes} onChange={(e) => setDraft({ ...draft, hot_minutes: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>{t('windows.scanWarmDays')}</span>
              <input type="number" min={1} max={365} value={draft.warm_days} onChange={(e) => setDraft({ ...draft, warm_days: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>{t('windows.scanIdleDays')}</span>
              <input type="number" min={1} max={90} value={draft.idle_days} onChange={(e) => setDraft({ ...draft, idle_days: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>{t('windows.scanIdleHours')}</span>
              <input type="number" min={1} max={168} value={draft.idle_hours} onChange={(e) => setDraft({ ...draft, idle_hours: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>{t('windows.keepRecent')}</span>
              <input type="number" min={0} max={20} value={draft.keep_recent_checkouts} onChange={(e) => setDraft({ ...draft, keep_recent_checkouts: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>{t('windows.landedIdle')}</span>
              <input type="number" min={1} max={168} value={draft.landed_idle_hours} onChange={(e) => setDraft({ ...draft, landed_idle_hours: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>{t('windows.worktreeIdle')}</span>
              <input type="number" min={1} max={168} value={draft.worktree_idle_hours} onChange={(e) => setDraft({ ...draft, worktree_idle_hours: e.target.value })} />
            </label>
            <label className="setting-row">
              <span>
                <strong>{t('windows.prLookup')}</strong>
                <span className="row-sub">{t('windows.prLookupDetail')}</span>
              </span>
              <input
                type="checkbox"
                checked={config.scan.pr_lookup}
                aria-label={t('windows.prLookup')}
                onChange={(event) => {
                  const value = event.target.checked ? 'true' : 'false';
                  ask({
                    title: t('windows.confirmSettingTitle'),
                    body: <p>{t('windows.confirmSettingBody', { key: 'scan.pr_lookup', value })}</p>,
                    label: t('windows.save'),
                    run: async () => {
                      await api.setConfig('scan.pr_lookup', value);
                      await loadConfig();
                    },
                  });
                }}
              />
            </label>
            <div className="section-toolbar">
              <button type="button" className="primary-button" disabled={busy} onClick={saveScan}>
                {t('windows.saveChanges')}
              </button>
              <button
                type="button"
                className="secondary-button"
                disabled={busy}
                onClick={() => {
                  setDraft({
                    pace: config.scan.pace,
                    hot_minutes: String(config.scan.hot_minutes),
                    warm_days: String(config.scan.warm_days),
                    idle_days: String(config.scan.idle_days),
                    idle_hours: String(config.scan.idle_hours),
                    keep_recent_checkouts: String(config.scan.keep_recent_checkouts),
                    landed_idle_hours: String(config.scan.landed_idle_hours),
                    worktree_idle_hours: String(config.scan.worktree_idle_hours),
                  });
                }}
              >
                {t('windows.reset')}
              </button>
            </div>
          </>
        )}
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.safetyLists')}</h2>
        {lists.map((item) => (
          <div key={item.id} className="safety-list">
            <h3 className="safety-title">{t(item.titleKey)}</h3>
            {item.entries.length === 0 ? (
              <p className="section-note">{t('windows.noSafetyEntries')}</p>
            ) : (
              <ul className="data-list compact-list">
                {item.entries.map((entry) => (
                  <li key={entry} className="data-row">
                    <span className="row-name path-text">{entry}</span>
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={busy}
                      onClick={() => editList(item.id, entry, false)}
                    >
                      {t('windows.remove')}
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="onboarding-path-row">
              <label className="inline-field grow">
                <span>{t('windows.addToList', { list: t(item.titleKey) })}</span>
                <input
                  type="text"
                  value={newEntry[item.id]}
                  placeholder={t('windows.safetyEntryPlaceholder')}
                  aria-label={t('windows.addToList', { list: t(item.titleKey) })}
                  onChange={(event) => setNewEntry((current) => ({ ...current, [item.id]: event.target.value }))}
                />
              </label>
              <button
                type="button"
                className="secondary-button"
                disabled={busy || !newEntry[item.id].trim()}
                onClick={() => editList(item.id, newEntry[item.id].trim(), true)}
              >
                {t('windows.add')}
              </button>
            </div>
          </div>
        ))}
        <p className="section-note">{t('windows.safetyNote')}</p>
      </section>

      <BackupSettingsPanel />
      {dialog}
    </div>
  );
}

function safetyTitleKey(list: SafetyListValue): string {
  if (list === 'keep') return 'windows.safetyKeep';
  if (list === 'check_first') return 'windows.safetyCheckFirst';
  return 'windows.safetyDisposable';
}

function BackupSettingsPanel() {
  const { t } = useI18n();
  const { config, loadConfig, flash } = usePoo();
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<BackupConfig | null>(null);
  const { ask, dialog, busy } = useConfirmAction(setError);

  useEffect(() => {
    if (config) setDraft(config.backup);
  }, [config]);

  if (!config || !draft) {
    return (
      <section className="card settings-section">
        {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
        <h2 className="section-title">{t('windows.settingsBackups')}</h2>
        <p className="loading-note">{t('windows.loading')}</p>
      </section>
    );
  }

  const save = () => {
    const changes: Array<[SettingKeyValue, string]> = [];
    const base = config.backup;
    const add = (key: SettingKeyValue, next: string | number | boolean, before: string | number | boolean) => {
      if (String(next) !== String(before)) changes.push([key, String(next)]);
    };
    add('backup.config_files', draft.config_files, base.config_files);
    add('backup.ignored_data', draft.ignored_data, base.ignored_data);
    add('backup.max_file_bytes', draft.max_file_bytes, base.max_file_bytes);
    add('backup.stash_dirty', draft.stash_dirty, base.stash_dirty);
    add('backup.rescue_branches', draft.rescue_branches, base.rescue_branches);
    add('backup.use_trash', draft.use_trash, base.use_trash);
    add('backup.max_backup_bytes', draft.max_backup_bytes, base.max_backup_bytes);
    add('backup.auto_prune_days', draft.auto_prune_days, base.auto_prune_days);
    add('backup.auto_prune_git', draft.auto_prune_git, base.auto_prune_git);
    if (changes.length === 0) return;
    const invalid = changes.find(([key, value]) => !isValidSettingValue(key, value));
    if (invalid) {
      setError(t('windows.invalidSettingValue', { setting: invalid[0], value: invalid[1] }));
      return;
    }
    ask({
      title: t('windows.confirmBackupTitle'),
      body: (
        <ul className="confirm-list">
          {changes.map(([key, value]) => (
            <li key={key}>
              {key} = {value}
            </li>
          ))}
        </ul>
      ),
      label: t('windows.save'),
      run: async () => {
        try {
          if (changes.length === 1) {
            await api.setConfig(changes[0][0], changes[0][1]);
          } else {
            await api.setConfigs(changes.map(([key, value]) => ({ key, value })));
          }
          await loadConfig();
          flash(t('windows.saved'));
        } catch (e) {
          await loadConfig();
          throw new Error(`${errorText(e)}\n${t('windows.settingsPartialFailure')}`);
        }
      },
    });
  };

  const toggleRow = (key: keyof BackupConfig, labelKey: string, detailKey: string, disabled = false) => (
    <label className="setting-row">
      <span>
        <strong>{t(labelKey)}</strong>
        <span className="row-sub">{t(detailKey)}</span>
      </span>
      <input
        type="checkbox"
        checked={Boolean(draft[key])}
        aria-label={t(labelKey)}
        disabled={busy || (disabled && !draft.auto_prune_days)}
        onChange={(event) => setDraft({ ...draft, [key]: event.target.checked })}
      />
    </label>
  );

  return (
    <section className="card settings-section">
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      <h2 className="section-title">{t('windows.settingsBackups')}</h2>
      {toggleRow('config_files', 'windows.backupConfigFiles', 'windows.backupConfigFilesDetail')}
      <label className="setting-row">
        <span>{t('windows.backupMaxFile')}</span>
        <select
          value={draft.max_file_bytes}
          aria-label={t('windows.backupMaxFile')}
          onChange={(event) => setDraft({ ...draft, max_file_bytes: Number(event.target.value) })}
        >
          <option value={1_000_000}>1 MB</option>
          <option value={5_000_000}>5 MB</option>
          <option value={10_000_000}>10 MB</option>
        </select>
      </label>
      {toggleRow('ignored_data', 'windows.backupIgnoredData', 'windows.backupIgnoredDataDetail')}
      {toggleRow('stash_dirty', 'windows.backupStashDirty', 'windows.backupStashDirtyDetail')}
      {toggleRow('rescue_branches', 'windows.backupRescueBranches', 'windows.backupRescueBranchesDetail')}
      {toggleRow('use_trash', 'windows.backupUseTrash', 'windows.backupUseTrashDetail')}
      <label className="setting-row">
        <span>{t('windows.backupMaxTotal')}</span>
        <select
          value={draft.max_backup_bytes}
          aria-label={t('windows.backupMaxTotal')}
          onChange={(event) => setDraft({ ...draft, max_backup_bytes: Number(event.target.value) })}
        >
          <option value={500_000_000}>500 MB</option>
          <option value={2_000_000_000}>2 GB</option>
          <option value={10_000_000_000}>10 GB</option>
        </select>
      </label>
      <label className="setting-row">
        <span>{t('windows.backupAutoPrune')}</span>
        <select
          value={draft.auto_prune_days}
          aria-label={t('windows.backupAutoPrune')}
          onChange={(event) => setDraft({ ...draft, auto_prune_days: Number(event.target.value) })}
        >
          <option value={0}>{t('windows.never')}</option>
          <option value={30}>{t('windows.days30')}</option>
          <option value={90}>{t('windows.days90')}</option>
          <option value={180}>{t('windows.days180')}</option>
        </select>
      </label>
      {toggleRow('auto_prune_git', 'windows.backupAutoPruneGit', 'windows.backupAutoPruneGitDetail', true)}
      <div className="section-toolbar">
        <button type="button" className="primary-button" disabled={busy} onClick={save}>
          {t('windows.saveChanges')}
        </button>
      </div>
      {dialog}
    </section>
  );
}

function SchedulesSettings() {
  const { t } = useI18n();
  const { flash, dataRevision } = usePoo();
  const [list, setList] = useState<ScheduleList | null>(null);
  const [presets, setPresets] = useState<SchedulePreset[]>([]);
  const [log, setLog] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [guardBelow, setGuardBelow] = useState('5G');
  const [guardTarget, setGuardTarget] = useState('20G');
  const { ask, dialog, busy } = useConfirmAction(setError);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [schedulesOut, presetsOut] = await Promise.all([api.listSchedules(), api.listSchedulePresets()]);
      const parsed = parseSchedules(outputJson(schedulesOut));
      setList(parsed);
      setPresets(parseSchedulePresets(outputJson(presetsOut)));
      const guard = parsed.schedules.find((e) => e.schedule.id === 'guard');
      if (guard?.schedule.when_free_below) setGuardBelow(guard.schedule.when_free_below);
      if (guard?.schedule.target_free) setGuardTarget(guard.schedule.target_free);
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, dataRevision]);

  const guard = list?.schedules.find((e) => e.schedule.id === 'guard');

  const confirmRun = (title: string, body: string, label: string, run: () => Promise<void>, danger = false) => {
    ask({
      title,
      body: <p>{body}</p>,
      label,
      danger,
      run: async () => {
        await run();
        await load();
        flash(t('windows.saved'));
      },
    });
  };

  const addPreset = (preset: SchedulePresetValue) => {
    confirmRun(
      t('windows.confirmAddScheduleTitle', { id: preset }),
      t('windows.confirmAddScheduleBody', { id: preset }),
      t('windows.add'),
      async () => {
        await api.addSchedulePreset(preset);
      },
    );
  };

  const saveGuard = () => {
    confirmRun(
      t('windows.confirmGuardTitle'),
      t('windows.confirmGuardBody', { below: guardBelow, target: guardTarget }),
      t('windows.save'),
      async () => {
        await api.setGuard(true, guardBelow, guardTarget);
      },
    );
  };

  const runScheduleNow = (id: string) => {
    const runId = newRunId();
    ask({
      title: t('windows.confirmRunScheduleTitle', { id }),
      body: <p>{t('windows.confirmRunScheduleBody', { id })}</p>,
      label: t('windows.runNow'),
      danger: true,
      busyCancelLabel: t('windows.cleanStop'),
      cancelBusy: async () => {
        await api.cancel(runId);
      },
      run: async () => {
        await api.runSchedule(id, false, { runId });
        await load();
        flash(t('windows.saved'));
      },
    });
  };

  const showLog = async () => {
    try {
      const out = await api.scheduleLog(50);
      const parsed = outputJson(out);
      const lines = parsed && typeof parsed === 'object' && Array.isArray((parsed as { log?: unknown }).log)
        ? ((parsed as { log: unknown[] }).log.filter((l): l is string => typeof l === 'string'))
        : [];
      setLog(lines);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const installed = list?.agent_installed ?? false;
  const loadedAgent = list?.agent_loaded ?? false;

  return (
    <div className="settings-panels">
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      <section className="card settings-section">
        <h2 className="section-title">{t('windows.scheduler')}</h2>
        <p className="section-note">
          {installed
            ? loadedAgent
              ? t('windows.schedulerRunning')
              : t('windows.schedulerInstalled')
            : t('windows.schedulerNotInstalled')}
        </p>
        <div className="section-toolbar">
          <button
            type="button"
            className="secondary-button"
            disabled={busy || installed}
            onClick={() =>
              confirmRun(t('windows.confirmSchedulerInstallTitle'), t('windows.confirmSchedulerInstallBody'), t('windows.install'), async () => {
                await api.installScheduler();
              })
            }
          >
            {t('windows.installScheduler')}
          </button>
          <button
            type="button"
            className="secondary-button"
            disabled={busy || !installed}
            onClick={() =>
              confirmRun(t('windows.confirmSchedulerUninstallTitle'), t('windows.confirmSchedulerUninstallBody'), t('windows.uninstall'), async () => {
                await api.uninstallScheduler();
              }, true)
            }
          >
            {t('windows.uninstallScheduler')}
          </button>
          <button type="button" className="secondary-button" onClick={() => void showLog()}>
            {t('windows.showLog')}
          </button>
        </div>
        <p className="section-note">{t('windows.schedulerNote')}</p>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.schedules')}</h2>
        {loading && !list ? (
          <p className="loading-note">{t('windows.loading')}</p>
        ) : list && list.schedules.length === 0 ? (
          <p className="section-note">{t('windows.noSchedules')}</p>
        ) : (
          <ul className="data-list">
            {list?.schedules.map((entry) => {
              const s = entry.schedule;
              const when = [s.at ? t('windows.atTime', { time: s.at }) : null, s.when_free_below ? t('windows.whenFreeBelow', { size: s.when_free_below }) : null, s.target_free ? t('windows.targetFree', { size: s.target_free }) : null]
                .filter(Boolean)
                .join(' · ');
              const last = entry.last_run
                ? t('windows.lastRun', {
                    age: formatAge(entry.last_run.at, Date.now(), t),
                    status: entry.last_run.status === 'ran' ? t('windows.freedBytes', { bytes: formatBytes(entry.last_run.freed_bytes) }) : entry.last_run.status,
                  })
                : t('windows.neverRan');
              return (
                <li key={s.id} className="data-row schedule-row">
                  <div className="row-main">
                    <div className="row-title-line">
                      <span className="row-name">{s.id}</span>
                      <span className="pill">{s.plan}</span>
                      <span className={`pill${s.enabled ? ' active-pill' : ''}`}>{s.enabled ? t('windows.enabled') : t('windows.disabled')}</span>
                    </div>
                    <div className="row-sub">
                      {t('windows.everySchedule', { every: s.every })}
                      {when ? ` · ${when}` : ''}
                    </div>
                    <div className="row-sub">{last}</div>
                  </div>
                  <div className="row-side">
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={busy}
                      onClick={() => runScheduleNow(s.id)}
                    >
                      {t('windows.runNow')}
                    </button>
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={busy}
                      onClick={() =>
                        confirmRun(
                          s.enabled ? t('windows.confirmDisableScheduleTitle', { id: s.id }) : t('windows.confirmEnableScheduleTitle', { id: s.id }),
                          s.enabled
                            ? t('windows.confirmDisableScheduleBody', { id: s.id })
                            : t('windows.confirmEnableScheduleBody', { id: s.id }),
                          s.enabled ? t('windows.disable') : t('windows.enable'),
                          async () => {
                            if (s.enabled) await api.disableSchedule(s.id);
                            else await api.enableSchedule(s.id);
                          },
                        )
                      }
                    >
                      {s.enabled ? t('windows.disable') : t('windows.enable')}
                    </button>
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={busy}
                      onClick={() =>
                        confirmRun(t('windows.confirmRemoveScheduleTitle', { id: s.id }), t('windows.confirmRemoveScheduleBody', { id: s.id }), t('windows.remove'), async () => {
                          await api.removeSchedule(s.id);
                        }, true)
                      }
                    >
                      {t('windows.remove')}
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.addPresets')}</h2>
        <div className="chip-row">
          {presets.map((preset) => {
            const exists = list?.schedules.some((e) => e.schedule.id === preset.id) ?? false;
            const isPreset = ['nightly', 'quick', 'guard', 'weekly'].includes(preset.id);
            return (
              <button
                key={preset.id}
                type="button"
                className="secondary-button small"
                disabled={busy || !isPreset || exists || preset.id === 'guard'}
                title={preset.description}
                onClick={() => addPreset(preset.id as SchedulePresetValue)}
              >
                {exists ? t('windows.presetAdded', { id: preset.id }) : t('windows.addPreset', { id: preset.id })}
              </button>
            );
          })}
        </div>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.lowDiskGuard')}</h2>
        <label className="setting-row">
          <span>{t('windows.guardBelow')}</span>
          <select value={guardBelow} aria-label={t('windows.guardBelow')} onChange={(event) => setGuardBelow(event.target.value)}>
            {['5G', '10G', '20G', '30G'].map((size) => (
              <option key={size} value={size}>{size}</option>
            ))}
          </select>
        </label>
        <label className="setting-row">
          <span>{t('windows.guardTarget')}</span>
          <select value={guardTarget} aria-label={t('windows.guardTarget')} onChange={(event) => setGuardTarget(event.target.value)}>
            {['10G', '20G', '30G', '50G', '100G'].map((size) => (
              <option key={size} value={size}>{size}</option>
            ))}
          </select>
        </label>
        <div className="section-toolbar">
          <button type="button" className="secondary-button" disabled={busy} onClick={saveGuard}>
            {guard?.schedule.enabled ? t('windows.saveGuard') : t('windows.enableGuard')}
          </button>
          {guard && (
            <button
              type="button"
              className="secondary-button"
              disabled={busy}
              onClick={() =>
                confirmRun(
                  t('windows.confirmDisableScheduleTitle', { id: 'guard' }),
                  t('windows.confirmDisableScheduleBody', { id: 'guard' }),
                  t('windows.disable'),
                  async () => {
                    await api.disableSchedule('guard');
                  },
                )
              }
            >
              {t('windows.disableGuard')}
            </button>
          )}
        </div>
        <p className="section-note">{t('windows.guardNote')}</p>
      </section>

      {log && (
        <section className="card settings-section">
          <h2 className="section-title">{t('windows.schedulerLog')}</h2>
          {log.length === 0 ? (
            <p className="section-note">{t('windows.noLogLines')}</p>
          ) : (
            <pre className="log-block">{log.join('\n')}</pre>
          )}
        </section>
      )}
      {dialog}
    </div>
  );
}

function AgentsSettings() {
  const { t } = useI18n();
  const { flash } = usePoo();
  const [integrations, setIntegrations] = useState<IntegrationStatus | null>(null);
  const [hooks, setHooks] = useState<HooksStatus | null>(null);
  const [hooksLogLines, setHooksLogLines] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const { ask, dialog, busy } = useConfirmAction(setError);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [intOut, hooksOut] = await Promise.all([api.integrationStatus(), api.listHooks()]);
      setIntegrations(parseIntegrations(outputJson(intOut)));
      setHooks(parseHooks(outputJson(hooksOut)));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const act = (title: string, body: string, label: string, run: () => Promise<void>, danger = false) => {
    ask({
      title,
      body: <p>{body}</p>,
      label,
      danger,
      run: async () => {
        await run();
        await load();
        flash(t('windows.saved'));
      },
    });
  };

  const installForAll = () =>
    act(
      t('windows.confirmIntegrationAllTitle'),
      t('windows.confirmIntegrationAllBody'),
      t('windows.install'),
      async () => {
        await api.installIntegration('all');
      },
    );

  const detectedIntegrations = integrations?.targets.filter((i) => i.detected) ?? [];

  return (
    <div className="settings-panels">
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      <section className="card settings-section">
        <h2 className="section-title">{t('windows.codingAgents')}</h2>
        {loading && !integrations ? (
          <p className="loading-note">{t('windows.loading')}</p>
        ) : detectedIntegrations.length === 0 ? (
          <p className="section-note">{t('windows.noAgentsFound')}</p>
        ) : (
          <ul className="data-list">
            {detectedIntegrations.map((target) => {
              const ready = target.skill_current && target.mcp_registered;
              return (
                <li key={target.id} className="data-row">
                  <div className="row-main">
                    <div className="row-title-line">
                      <span className="row-name">{target.name}</span>
                      <span className={`pill${target.skill_current ? ' active-pill' : ''}`}>
                        {target.skill_current ? t('windows.skillCurrent') : target.skill_installed ? t('windows.skillOutdated') : t('windows.noSkill')}
                      </span>
                      <span className={`pill${target.mcp_registered ? ' active-pill' : ''}`}>
                        {target.mcp_registered ? t('windows.mcpRegistered') : t('windows.noMcp')}
                      </span>
                    </div>
                    <div className="row-sub">{target.id}</div>
                  </div>
                  <div className="row-side">
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={busy}
                      onClick={() =>
                        act(
                          t('windows.confirmIntegrationInstallTitle', { name: target.name }),
                          t('windows.confirmIntegrationInstallBody', { name: target.name }),
                          ready ? t('windows.reinstall') : t('windows.install'),
                          async () => {
                            await api.installIntegration(target.id as IntegrationAgentValue);
                          },
                        )
                      }
                    >
                      {ready ? t('windows.reinstall') : t('windows.install')}
                    </button>
                    {(target.skill_installed || target.mcp_registered) && (
                      <button
                        type="button"
                        className="secondary-button small"
                        disabled={busy}
                        onClick={() =>
                          act(
                            t('windows.confirmIntegrationUninstallTitle', { name: target.name }),
                            t('windows.confirmIntegrationUninstallBody', { name: target.name }),
                            t('windows.uninstall'),
                            async () => {
                              await api.uninstallIntegration(target.id as IntegrationAgentValue);
                            },
                            true,
                          )
                        }
                      >
                        {t('windows.uninstall')}
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        <div className="section-toolbar">
          <button
            type="button"
            className="secondary-button"
            disabled={busy || detectedIntegrations.length === 0}
            onClick={installForAll}
          >
            {t('windows.installAllAgents')}
          </button>
        </div>
        <p className="section-note">{t('windows.integrationNote')}</p>
      </section>

      <section className="card settings-section">
        <h2 className="section-title">{t('windows.agentHooks')}</h2>
        {hooks && (
          <>
            {hooks.targets.filter((h) => h.detected).length === 0 ? (
              <p className="section-note">{t('windows.noHookTargets')}</p>
            ) : (
              <ul className="data-list">
                {hooks.targets
                  .filter((h) => h.detected)
                  .map((target) => (
                    <li key={target.id} className="data-row">
                      <div className="row-main">
                        <div className="row-title-line">
                          <span className="row-name">{target.name}</span>
                          <span className={`pill${target.installed ? ' active-pill' : ''}`}>
                            {target.installed ? t('windows.installed') : t('windows.notInstalled')}
                          </span>
                        </div>
                        <div className="row-sub path-text">{target.file}</div>
                      </div>
                      <div className="row-side">
                        <button
                          type="button"
                          className="secondary-button small"
                          disabled={busy}
                          onClick={() =>
                            act(
                              target.installed
                                ? t('windows.confirmHookUninstallTitle', { name: target.name })
                                : t('windows.confirmHookInstallTitle', { name: target.name }),
                              target.installed
                                ? t('windows.confirmHookUninstallBody', { name: target.name })
                                : t('windows.confirmHookInstallBody', { name: target.name }),
                              target.installed ? t('windows.remove') : t('windows.install'),
                              async () => {
                                if (target.installed) {
                                  await api.uninstallHook(target.id as HookAgentValue);
                                } else {
                                  await api.installHook(target.id as HookAgentValue);
                                }
                              },
                              target.installed,
                            )
                          }
                        >
                          {target.installed ? t('windows.remove') : t('windows.install')}
                        </button>
                      </div>
                    </li>
                  ))}
              </ul>
            )}
            <label className="setting-row">
              <span>{t('windows.hookMode')}</span>
              <select
                value={hooks.on_agent_done}
                aria-label={t('windows.hookMode')}
                disabled={busy}
                onChange={(event) => {
                  const value = event.target.value;
                  act(
                    t('windows.confirmSettingTitle'),
                    t('windows.confirmSettingBody', { key: 'hooks.on_agent_done', value }),
                    t('windows.save'),
                    async () => {
                      await api.setConfig('hooks.on_agent_done', value);
                    },
                  );
                }}
              >
                <option value="landed">{t('windows.hookModeLanded')}</option>
                <option value="always">{t('windows.hookModeAlways')}</option>
                <option value="off">{t('windows.hookModeOff')}</option>
              </select>
            </label>
            <div className="section-toolbar">
              <button
                type="button"
                className="secondary-button small"
                onClick={() => {
                  void api
                    .hooksLog(50)
                    .then((out) => {
                      const parsed = outputJson(out);
                      const lines =
                        parsed && typeof parsed === 'object' && Array.isArray((parsed as { log?: unknown }).log)
                          ? ((parsed as { log: unknown[] }).log.filter((l): l is string => typeof l === 'string'))
                          : [];
                      setHooksLogLines(lines);
                    })
                    .catch((e: unknown) => setError(errorText(e)));
                }}
              >
                {t('windows.showHooksLog')}
              </button>
            </div>
          </>
        )}
        <p className="section-note">{t('windows.hooksNote')}</p>
        {hooksLogLines && (
          hooksLogLines.length === 0 ? (
            <p className="section-note">{t('windows.noLogLines')}</p>
          ) : (
            <pre className="log-block">{hooksLogLines.join('\n')}</pre>
          )
        )}
      </section>
      {dialog}
    </div>
  );
}

function RulesSettings() {
  const { t } = useI18n();
  const { flash } = usePoo();
  const [rules, setRules] = useState<RuleRecord[]>([]);
  const [query, setQuery] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const { ask, dialog, busy } = useConfirmAction(setError);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const out = await api.listRules();
      setRules(parseRules(outputJson(out)));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return rules
      .filter((r) => !q || r.id.toLowerCase().includes(q) || r.name.toLowerCase().includes(q) || r.tags.some((tag) => tag.toLowerCase().includes(q)))
      .slice()
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [rules, query]);

  const toggle = (rule: RuleRecord) => {
    const next = !rule.enabled;
    ask({
      title: next ? t('windows.confirmEnableRuleTitle', { name: rule.name }) : t('windows.confirmDisableRuleTitle', { name: rule.name }),
      body: <p>{next ? t('windows.confirmEnableRuleBody', { name: rule.name }) : t('windows.confirmDisableRuleBody', { name: rule.name })}</p>,
      label: next ? t('windows.enable') : t('windows.disable'),
      danger: !next,
      run: async () => {
        await api.toggleRule(rule.id, next);
        await load();
        flash(t('windows.saved'));
      },
    });
  };

  return (
    <div className="settings-panels">
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      <section className="card settings-section">
        <h2 className="section-title">{t('windows.rulesTitle')}</h2>
        <label className="search-field">
          <input
            type="search"
            value={query}
            placeholder={t('windows.searchRules')}
            aria-label={t('windows.searchRules')}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        {loading && rules.length === 0 ? (
          <p className="loading-note">{t('windows.loading')}</p>
        ) : filtered.length === 0 ? (
          <p className="section-note">{t('windows.noRules')}</p>
        ) : (
          <ul className="data-list">
            {filtered.map((rule) => (
              <li key={rule.id} className="data-row">
                <label className="checkbox-label">
                  <input
                    type="checkbox"
                    checked={rule.enabled}
                    aria-label={t('windows.toggleRule', { name: rule.name })}
                    disabled={busy}
                    onChange={() => toggle(rule)}
                  />
                </label>
                <div className="row-main">
                  <div className="row-title-line">
                    <span className="row-name">{rule.name}</span>
                    <span className="pill">{rule.bucket}</span>
                  </div>
                  <div className="row-sub">{rule.description}</div>
                  <div className="row-sub path-text">{rule.id}{rule.tags.length > 0 ? ` · ${rule.tags.join(', ')}` : ''}</div>
                </div>
              </li>
            ))}
          </ul>
        )}
        <p className="section-note">{t('windows.rulesNote')}</p>
      </section>
      {dialog}
    </div>
  );
}

function AboutSettings() {
  const { t } = useI18n();
  const { status } = usePoo();
  if (!status) return <p className="loading-note">{t('windows.loading')}</p>;
  const rows: Array<[string, string]> = [
    [
      t('windows.cliTool'),
      status.cliFound
        ? [status.cliVersion ? `poo ${status.cliVersion}` : 'poo', status.cliPath].filter(Boolean).join(' · ')
        : t('windows.cliNotFound'),
    ],
    [t('windows.version'), `Poo ${status.appVersion}`],
    [t('windows.configFolder'), status.configDir],
    [t('windows.stateFolder'), status.stateDir],
    [t('windows.cachedReport'), status.reportPath],
    [t('windows.homeFolder'), status.homeDir],
  ];
  return (
    <section className="card settings-section">
      <h2 className="section-title">{t('windows.about')}</h2>
      <dl className="settings-facts">
        {rows.map(([key, value]) => (
          <div key={key} className="settings-fact">
            <dt>{key}</dt>
            <dd title={value}>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
