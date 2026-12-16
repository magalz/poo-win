import { useI18n } from '../i18n/context';
import { usePoo, type View } from '../store';

type PlaceholderView = Exclude<View, 'overview' | 'browse'>;

const CONTENT: Record<PlaceholderView, { titleKey: string; bodyKey: string }> = {
  projects: { titleKey: 'Projects', bodyKey: 'windows.placeholderProjects' },
  worktrees: { titleKey: 'Worktrees', bodyKey: 'windows.placeholderWorktrees' },
  downloads: { titleKey: 'Big Downloads', bodyKey: 'windows.placeholderBigDownloads' },
  backups: { titleKey: 'Backups', bodyKey: 'windows.placeholderBackups' },
  settings: { titleKey: 'windows.settings', bodyKey: 'windows.placeholderSettings' },
};

function SettingsInfo() {
  const { t } = useI18n();
  const { status } = usePoo();
  if (!status) return null;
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
  ];
  return (
    <section className="card settings-card" aria-labelledby="settings-about-title">
      <h2 id="settings-about-title" className="section-title">
        {t('windows.about')}
      </h2>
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

export function Placeholder({ view }: { view: PlaceholderView }) {
  const { t } = useI18n();
  const { titleKey, bodyKey } = CONTENT[view];
  return (
    <div className="placeholder-view">
      {view === 'settings' && <SettingsInfo />}
      <section className="card placeholder-card">
        <span className="placeholder-badge">{t('windows.comingLater')}</span>
        <h2>{t(titleKey)}</h2>
        <p>{t(bodyKey)}</p>
      </section>
    </div>
  );
}
