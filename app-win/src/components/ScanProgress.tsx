import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import { formatDuration } from '../format';

/** Live scan status fed by `event: "progress"` lines from `poo scan --progress` stderr. */
export function ScanProgress() {
  const { scanning, scanProgress } = usePoo();
  const { t, locale } = useI18n();
  if (!scanning) return null;
  return (
    <div className="scan-progress" role="status" aria-live="polite">
      <div className="scan-progress-line">
        <span className="scan-progress-label">
          {scanProgress
            ? t('windows.scanProgress', {
                phase: scanProgress.phase,
                files: scanProgress.files.toLocaleString(locale),
                items: scanProgress.items.toLocaleString(locale),
              })
            : t('windows.scanning')}
        </span>
        {scanProgress && <span className="scan-progress-time">{formatDuration(scanProgress.elapsed_ms)}</span>}
      </div>
      <div className="scan-progress-track" aria-hidden="true">
        <div className="scan-progress-bar" />
      </div>
      {scanProgress?.detail && <div className="scan-progress-detail">{scanProgress.detail}</div>}
    </div>
  );
}
