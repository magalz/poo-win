import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import { Icon } from './Icon';

/** First run, no report yet, or a missing CLI: one clear explanation and the scan action. */
export function EmptyState() {
  const { t } = useI18n();
  const { reportLoaded, scanning, scan, status, scanError } = usePoo();
  const cliMissing = status !== null && !status.cliFound;
  const title = cliMissing
    ? t('windows.noCliTitle')
    : reportLoaded
      ? t('windows.noReportTitle')
      : t('windows.readingReport');
  const body = cliMissing ? t('windows.noCliBody') : reportLoaded ? t('windows.noReportBody') : '';

  return (
    <div className="empty-state">
      <div className="empty-icon" aria-hidden="true">
        <Icon name="overview" size={30} />
      </div>
      <h2 className="empty-title">{title}</h2>
      {body && <p className="empty-body">{body}</p>}
      {scanError && <p className="empty-error">{scanError}</p>}
      {!cliMissing && (
        <button type="button" className="primary-button" onClick={() => void scan()} disabled={scanning}>
          <Icon name="scan" size={15} className={scanning ? 'spin' : undefined} />
          <span>{scanning ? t('windows.scanning') : t('windows.startScan')}</span>
        </button>
      )}
    </div>
  );
}
