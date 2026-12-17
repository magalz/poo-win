import { useI18n } from '../i18n/context';
import { countLabel, formatAge, formatBytes, tildePath } from '../format';
import {
  findPlan,
  isCleanable,
  largestItems,
  notInUseAreas,
  notInUseBytes,
  TIER_LABEL_KEY,
  visibleBuckets,
} from '../model';
import { usePoo } from '../store';
import { DiskBreakdownBar } from './DiskBreakdown';
import { EmptyState } from './EmptyState';
import { Icon } from './Icon';

export function Overview() {
  const { t } = useI18n();
  const poo = usePoo();
  const { report, scanning, cleanRun, openPlanClean, openSelectionClean, setView, setFilter, setInspectedId, selection, toggleSelect, selectedItems, lastClean, status } = poo;

  if (!report) return <EmptyState />;

  const stale = findPlan(report, 'stale');
  const busy = scanning || cleanRun?.status === 'running' || cleanRun?.status === 'canceling';
  const reclaim = notInUseBytes(report);
  const areas = notInUseAreas(report, 8);
  const largest = largestItems(report, 8);
  const plans = ['quick', 'stale', 'deep']
    .map((id) => findPlan(report, id))
    .filter((plan): plan is NonNullable<typeof plan> => Boolean(plan));
  const bucketById = new Map(visibleBuckets(report).map((bucket) => [bucket.id, bucket]));
  const canCleanStale = Boolean(stale && stale.count > 0) && !busy;
  const lowSpace = report.disk.total > 0 && report.disk.free < report.disk.total / 10;
  const warnings = report.warnings.filter(
    (w) =>
      !w.includes('Full Disk Access') &&
      !w.startsWith('no roots configured') &&
      !w.startsWith('poo walks the dev folders it found') &&
      !w.startsWith('No dev folders to walk'),
  );
  const footnotes = [...warnings, ...(lastClean?.snapshot_note ? [lastClean.snapshot_note] : [])];
  const allReportOnly = report.items.length > 0 && report.items.every((item) => item.report_only === true);

  return (
    <div className="overview">
      <section className="card summary-card" aria-labelledby="overview-summary-title">
        <div className="summary-head">
          <div className="summary-titles">
            <h2 id="overview-summary-title" className={`summary-free${lowSpace ? ' low' : ''}`}>
              {t('windows.freeOf', { free: formatBytes(report.disk.free), total: formatBytes(report.disk.total) })}
            </h2>
            {lowSpace && (
              <span className="low-chip">
                <Icon name="warning" size={13} />
                {t('windows.lowSpace')}
              </span>
            )}
            {reclaim > 0 && (
              <p className="summary-sub">
                {`${formatBytes(reclaim)} · ${t('Not in use')}`}
              </p>
            )}
          </div>
          <div className="summary-actions">
            {canCleanStale ? (
              <button
                type="button"
                className="primary-button"
                onClick={() => void openPlanClean('stale')}
                disabled={!canCleanStale}
              >
                <span>{t('Clean Not in Use…')}</span>
                <span className="btn-amount">{formatBytes(stale?.bytes ?? 0)}</span>
              </button>
            ) : (
              <span className="nothing-to-clean" title={t('windows.allInUse')}>
                <Icon name="check" size={15} />
                {t('windows.nothingToClean')}
              </span>
            )}
          </div>
        </div>
        <DiskBreakdownBar />
      </section>

      {allReportOnly && (
        <section className="card empty-hint">
          <h2 className="section-title">{t('No dev storage found')}</h2>
          <p className="section-note">
            {report.roots.length === 0
              ? t('Poo looked in your dev folders and your tool caches.')
              : t('windows.lookedInRoots', {
                  roots: report.roots.map((root) => tildePath(root, status?.homeDir)).join(', '),
                })}
          </p>
        </section>
      )}

      {plans.length > 0 && (
        <section aria-labelledby="overview-plans-title">
          <div className="section-head">
            <h2 id="overview-plans-title" className="section-title">
              {t('windows.plans')}
            </h2>
          </div>
          <div className="plan-grid">
            {plans.map((plan) => {
              const disabled = plan.count === 0 || busy;
              const name = t(plan.name);
              return (
                <article key={plan.id} className={`card plan-card plan-${plan.id}`} aria-labelledby={`plan-${plan.id}-title`}>
                  <div className="plan-head">
                    <h3 id={`plan-${plan.id}-title`} className="plan-name">
                      {name}
                    </h3>
                    <span className="plan-bytes">{formatBytes(plan.bytes)}</span>
                  </div>
                  <p className="plan-count">{countLabel(t, plan.count)}</p>
                  <p className="plan-description">{t(plan.description)}</p>
                  <div className="plan-actions">
                    <button
                      type="button"
                      className="secondary-button"
                      onClick={() => void openPlanClean(plan.id)}
                      disabled={disabled}
                      aria-label={`${t('windows.previewPlan')} ${name}`}
                    >
                      {t('windows.previewPlan')}
                    </button>
                    <button
                      type="button"
                      className={`primary-button${plan.id === 'stale' ? '' : ' subtle'}`}
                      onClick={() => void openPlanClean(plan.id)}
                      disabled={disabled}
                      aria-label={`${t('windows.cleanPlan', { bytes: formatBytes(plan.bytes) })} ${name}`}
                    >
                      {t('windows.cleanPlan', { bytes: formatBytes(plan.bytes) })}
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
        </section>
      )}

      {areas.length > 0 && (
        <section aria-labelledby="overview-areas-title">
          <div className="section-head">
            <h2 id="overview-areas-title" className="section-title">
              {`${t('Not in use')} · ${formatBytes(areas.reduce((sum, area) => sum + area.reclaim, 0))}`}
            </h2>
            <button
              type="button"
              className="link-button"
              onClick={() => {
                setFilter({ statuses: ['notInUse'], bucket: null, query: '', tier: 'all' });
                setView('browse');
              }}
            >
              {t('Browse all')}
            </button>
          </div>
          <ul className="card dense-list area-list" aria-labelledby="overview-areas-title">
            {areas.map((area) => {
              const bucket = area.bucket;
              const percent = area.total > 0 ? Math.round((area.reclaim / area.total) * 100) : 0;
              return (
                <li key={`${area.bucket.id}/${area.group}`}>
                  <button
                    type="button"
                    className="area-row"
                    onClick={() => {
                      setFilter({ bucket: area.bucket.id, group: area.group, statuses: ['notInUse'], query: '', tier: 'all' });
                      setView('browse');
                    }}
                  >
                    <span className="bucket-dot" style={{ background: bucket.color || 'var(--muted)' }} aria-hidden="true" />
                    <span className="area-group">
                      <span className="area-group-name">{area.group}</span>
                      <span className="area-bucket">{t(bucket.name)}</span>
                    </span>
                    <span className="area-bar" aria-hidden="true">
                      <span style={{ width: `${percent}%`, background: bucket.color || 'var(--accent)' }} />
                    </span>
                    <span className="area-count">{countLabel(t, area.count)}</span>
                    <span className="area-bytes">{formatBytes(area.reclaim)}</span>
                    <span className="area-of">{`/ ${formatBytes(area.total)}`}</span>
                    <Icon name="chevron" size={14} className="row-chevron" />
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      )}

      <section aria-labelledby="overview-largest-title">
        <div className="section-head">
          <h2 id="overview-largest-title" className="section-title">
            {t('Largest items')}
          </h2>
          <button
            type="button"
            className="link-button"
            onClick={() => {
              setFilter({ statuses: [], bucket: null, query: '', tier: 'all' });
              setView('browse');
            }}
          >
            {t('Browse all')}
          </button>
        </div>
        {largest.length === 0 ? (
          <p className="section-note">{t('windows.noItems')}</p>
        ) : (
          <ul className="card dense-list">
            {largest.map((item) => {
              const bucket = bucketById.get(item.bucket);
              const cleanable = isCleanable(item);
              return (
                <li key={item.id} className="top-item-row">
                  <input
                    type="checkbox"
                    className="row-checkbox"
                    checked={selection.has(item.id)}
                    disabled={!cleanable}
                    onChange={() => toggleSelect(item.id)}
                    aria-label={t('windows.selectItem', { name: item.name })}
                  />
                  <button
                    type="button"
                    className="row-main"
                    onClick={() => {
                      setFilter({ query: '', statuses: [], bucket: null, tier: 'all' });
                      setInspectedId(item.id);
                      setView('browse');
                    }}
                  >
                    <span className="row-name">{item.name}</span>
                    <span className="row-sub">
                      {item.project ? `${item.project.split(/[\\/]/).pop()} · ` : ''}
                      {bucket ? t(bucket.name) : item.bucket}
                      {` · ${t(TIER_LABEL_KEY[item.tier])}`}
                    </span>
                  </button>
                  <span className="row-age">{formatAge(item.last_used ?? null, Date.now(), t)}</span>
                  <span className="row-size">{formatBytes(item.total_bytes)}</span>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {footnotes.length > 0 && (
        <ul className="footnotes">
          {footnotes.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}

      {selectedItems.length > 0 && (
        <div className="selection-bar" role="region" aria-label={t('windows.selectedCount', { count: selectedItems.length })}>
          <span>{t('windows.selectedCount', { count: selectedItems.length })}</span>
          <span className="selection-bytes">{formatBytes(selectedItems.reduce((sum, item) => sum + item.total_bytes, 0))}</span>
          <button type="button" className="primary-button" onClick={openSelectionClean} disabled={busy}>
            {t('windows.cleanSelected', { bytes: formatBytes(selectedItems.reduce((sum, item) => sum + item.total_bytes, 0)) })}
          </button>
        </div>
      )}
    </div>
  );
}
