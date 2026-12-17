import { useMemo } from 'react';
import { formatBytes, tildePath } from '../format';
import { useI18n } from '../i18n/context';
import { isReportOnly, type Item } from '../model';
import { usePoo } from '../store';
import { EmptyState } from './EmptyState';

export function Elsewhere() {
  const { t } = useI18n();
  const { report, revealPath, status } = usePoo();

  const items = useMemo(
    () =>
      (report?.items ?? [])
        .filter(isReportOnly)
        .slice()
        .sort((a, b) => b.total_bytes - a.total_bytes),
    [report],
  );

  if (!report) return <EmptyState />;

  const bucketName = (id: string) => report.buckets.find((b) => b.id === id)?.name ?? id;
  const total = items.reduce((sum, i) => sum + i.total_bytes, 0);

  return (
    <div className="section-view elsewhere">
      <p className="section-note">{t('windows.elsewhereNote')}</p>
      {items.length === 0 ? (
        <div className="empty-state compact">
          <h2 className="empty-title">{t('windows.nothingElsewhere')}</h2>
          <p className="empty-body">{t('windows.nothingElsewhereBody')}</p>
        </div>
      ) : (
        <>
          <div className="section-toolbar">
            <span className="row-sub">
              {t('windows.elsewhereTotal', { count: items.length, bytes: formatBytes(total) })}
            </span>
          </div>
          <ul className="data-list" aria-label={t('windows.elsewhereList')}>
            {items.map((item: Item) => {
              const reason = item.reasons[0] ?? '';
              const virtual = item.path.includes('://');
              return (
                <li key={item.id} className="data-row elsewhere-row">
                  <div className="row-main">
                    <div className="row-title-line">
                      <span className="row-name">{item.name}</span>
                      <span className="pill">{bucketName(item.bucket)}</span>
                    </div>
                    <div className="row-sub">{reason || t('windows.notCleanableByPoo')}</div>
                    <div className="row-sub" title={item.path}>
                      {virtual ? item.path : tildePath(item.path, status?.homeDir)}
                    </div>
                  </div>
                  <div className="row-side">
                    <span className="row-size">{formatBytes(item.total_bytes)}</span>
                    {!virtual && (
                      <button
                        type="button"
                        className="secondary-button small"
                        onClick={() => void revealPath(item.path)}
                      >
                        {t('windows.showInExplorer')}
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </>
      )}
    </div>
  );
}
