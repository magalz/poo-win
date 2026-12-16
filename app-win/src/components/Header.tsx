import { useEffect, useState } from 'react';
import { useI18n } from '../i18n/context';
import { countLabel, formatAge, formatBytes } from '../format';
import { usePoo, type View } from '../store';
import { Icon } from './Icon';
import { ScanProgress } from './ScanProgress';

const VIEW_TITLE_KEY: Record<View, string> = {
  overview: 'Overview',
  browse: 'Browse',
  projects: 'Projects',
  worktrees: 'Worktrees',
  downloads: 'Big Downloads',
  elsewhere: 'windows.elsewhere',
  backups: 'Backups',
  history: 'windows.history',
  settings: 'windows.settings',
};

function useNow(intervalMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), intervalMs);
    return () => clearInterval(timer);
  }, [intervalMs]);
  return now;
}

export function Header() {
  const { t } = useI18n();
  const { report, scanning, scan, view, filter, status } = usePoo();
  const now = useNow(30_000);

  const lockedBucket = view === 'browse' && filter.bucket ? report?.buckets.find((b) => b.id === filter.bucket) : undefined;
  const title = lockedBucket ? t(lockedBucket.name) : t(VIEW_TITLE_KEY[view]);

  const parts: string[] = [];
  if (report) {
    if (view === 'browse') {
      parts.push(countLabel(t, report.items.length));
      parts.push(formatBytes(report.total_bytes));
    } else {
      parts.push(countLabel(t, report.items.length));
    }
    if (scanning) parts.push(t('windows.scanning'));
    else parts.push(t('windows.updatedAgo', { age: formatAge(report.scanned_at, now, t) }));
  } else if (scanning) {
    parts.push(t('windows.scanning'));
  }

  const lowSpace = report ? report.disk.total > 0 && report.disk.free < report.disk.total / 10 : false;
  const cliMissing = status !== null && !status.cliFound;
  const freeText = report ? t('windows.freeShort', { free: formatBytes(report.disk.free) }) : null;

  return (
    <header className="topbar">
      <div className="topbar-row">
        <div className="topbar-titles">
          <h1 className="topbar-title">{title}</h1>
          {parts.length > 0 && <p className="topbar-subtitle">{parts.join(' · ')}</p>}
        </div>
        <div className="topbar-actions">
          {freeText && (
            <div className={`free-chip${lowSpace ? ' low' : ''}`} title={lowSpace ? t('windows.lowSpace') : undefined}>
              {lowSpace && <Icon name="warning" size={14} />}
              <span>{freeText}</span>
            </div>
          )}
          <button
            type="button"
            className="primary-button"
            onClick={() => void scan()}
            disabled={scanning || cliMissing}
            title={cliMissing ? t('windows.noCliTitle') : undefined}
          >
            <Icon name="scan" size={15} className={scanning ? 'spin' : undefined} />
            <span>{scanning ? t('windows.scanning') : t('windows.scan')}</span>
          </button>
        </div>
      </div>
      <ScanProgress />
    </header>
  );
}
