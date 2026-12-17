import { useI18n } from '../i18n/context';
import { visibleBuckets } from '../model';
import { formatBytes } from '../format';
import { usePoo, type View } from '../store';
import { Icon, type IconName } from './Icon';

const SECTIONS: Array<{ view: View; icon: IconName; labelKey: string }> = [
  { view: 'overview', icon: 'overview', labelKey: 'Overview' },
  { view: 'browse', icon: 'browse', labelKey: 'Browse' },
  { view: 'projects', icon: 'projects', labelKey: 'Projects' },
  { view: 'worktrees', icon: 'worktrees', labelKey: 'Worktrees' },
  { view: 'downloads', icon: 'downloads', labelKey: 'Big Downloads' },
  { view: 'elsewhere', icon: 'elsewhere', labelKey: 'windows.elsewhere' },
  { view: 'backups', icon: 'backups', labelKey: 'Backups' },
  { view: 'history', icon: 'history', labelKey: 'windows.history' },
  { view: 'settings', icon: 'settings', labelKey: 'windows.settings' },
];

export function Sidebar({ themePref, onThemeChange }: { themePref: 'system' | 'light' | 'dark'; onThemeChange: (pref: 'system' | 'light' | 'dark') => void }) {
  const { t } = useI18n();
  const { report, view, setView, filter, setFilter, openBucket } = usePoo();
  const buckets = report ? visibleBuckets(report).slice().sort((a, b) => b.bytes - a.bytes) : [];

  return (
    <aside className="sidebar">
      <div className="brand" aria-label="Poo">
        <span className="brand-mark" aria-hidden="true">
          P
        </span>
        <span className="brand-name">Poo</span>
      </div>

      <nav className="nav" aria-label={t('windows.navigation')}>
        {SECTIONS.map((section) => {
          const active = view === section.view;
          return (
            <button
              key={section.view}
              type="button"
              id={`nav-${section.view}`}
              className={`nav-item${active ? ' active' : ''}`}
              aria-current={active ? 'page' : undefined}
              onClick={() => {
                if (section.view === 'browse') setFilter({ bucket: null, group: null });
                setView(section.view);
              }}
            >
              <Icon name={section.icon} size={17} />
              <span>{t(section.labelKey)}</span>
            </button>
          );
        })}
      </nav>

      {buckets.length > 0 && (
        <section className="sidebar-buckets" aria-label={t('Buckets')}>
          <h2 className="sidebar-heading">{t('Buckets')}</h2>
          {buckets.map((bucket) => {
            const active = view === 'browse' && filter.bucket === bucket.id;
            return (
              <button
                key={bucket.id}
                type="button"
                className={`nav-item bucket-item${active ? ' active' : ''}`}
                aria-current={active ? 'page' : undefined}
                onClick={() => openBucket(bucket.id)}
                title={t(bucket.description)}
              >
                <span className="bucket-dot" style={{ background: bucket.color || 'var(--muted)' }} aria-hidden="true" />
                <span className="nav-label">{t(bucket.name)}</span>
                <span className="nav-meta">{formatBytes(bucket.bytes)}</span>
              </button>
            );
          })}
        </section>
      )}

      <div className="sidebar-footer">
        <label className="theme-field">
          <span>{t('windows.theme')}</span>
          <select
            value={themePref}
            onChange={(event) => onThemeChange(event.target.value as 'system' | 'light' | 'dark')}
            aria-label={t('windows.themeLabel')}
          >
            <option value="system">{t('windows.themeSystem')}</option>
            <option value="light">{t('windows.themeLight')}</option>
            <option value="dark">{t('windows.themeDark')}</option>
          </select>
        </label>
      </div>
    </aside>
  );
}
