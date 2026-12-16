import { useI18n } from '../i18n/context';
import { formatBytes } from '../format';
import { diskBreakdown, type ItemStatus } from '../model';
import { usePoo } from '../store';

/** The whole disk in five segments that add up to its capacity, with a clickable legend. */
export function DiskBreakdownBar() {
  const { t } = useI18n();
  const { report, setFilter, setView } = usePoo();
  if (!report) return null;
  const breakdown = diskBreakdown(report);
  const total = Math.max(breakdown.total, 1);
  const segments = breakdown.segments;
  const label = segments
    .filter((s) => s.bytes > 0 || s.kind === 'free')
    .map((s) => `${t(s.labelKey)} ${formatBytes(s.bytes)}`)
    .join(', ');

  const browse = (statuses: ItemStatus[]) => {
    setFilter({ statuses, bucket: null, query: '' });
    setView('browse');
  };

  return (
    <div className="disk-breakdown">
      <div className="disk-bar" role="img" aria-label={label}>
        {segments.map((segment) =>
          segment.barBytes > 0 ? (
            <span
              key={segment.kind}
              className={`disk-seg seg-${segment.kind}`}
              style={{ width: `${(segment.barBytes / total) * 100}%` }}
              title={`${t(segment.labelKey)}: ${formatBytes(segment.bytes)}`}
            />
          ) : null,
        )}
      </div>
      <ul className="disk-legend">
        {segments
          .filter((segment) => segment.bytes > 0 || segment.kind === 'free')
          .map((segment) => {
            const swatch = <span className={`legend-swatch seg-${segment.kind}`} aria-hidden="true" />;
            const text = (
              <>
                {swatch}
                <span className="legend-label">{t(segment.labelKey)}</span>
                <span className="legend-bytes">{formatBytes(segment.bytes)}</span>
              </>
            );
            const statuses: ItemStatus[] | null =
              segment.kind === 'notInUse'
                ? ['notInUse']
                : segment.kind === 'inUse'
                  ? ['inUse']
                  : segment.kind === 'checkKept'
                    ? ['needsLook']
                    : null;
            return (
              <li key={segment.kind}>
                {statuses ? (
                  <button
                    type="button"
                    className="legend-item legend-button"
                    title={`${t(segment.helpKey)} ${t('Click to browse.')}`}
                    onClick={() => browse(statuses)}
                  >
                    {text}
                  </button>
                ) : (
                  <span className="legend-item" title={t(segment.helpKey)}>
                    {text}
                  </span>
                )}
              </li>
            );
          })}
      </ul>
    </div>
  );
}
