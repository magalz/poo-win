import { useEffect, useRef } from 'react';
import { useI18n } from '../i18n/context';
import { countLabel, formatBytes } from '../format';
import { usePoo } from '../store';
import { TierBadge } from './TierBadge';

export function CleanDialog() {
  const { t } = useI18n();
  const { cleanRequest: request, cleanRun: run, closeClean, startClean, cancelClean } = usePoo();
  const confirmRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const running = run !== null && (run.status === 'running' || run.status === 'canceling');

  useEffect(() => {
    if (!request) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !running) {
        event.preventDefault();
        closeClean();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [request, running, closeClean]);

  useEffect(() => {
    if (!request) return;
    if (run === null) {
      const target = dialogRef.current?.querySelector<HTMLButtonElement>('[data-autofocus="true"]');
      target?.focus();
    }
  }, [request, run]);

  if (!request) return null;

  const title = request.kind === 'plan' ? t('windows.cleanDialogTitle', { name: request.name }) : t('windows.cleanSelectedTitle');
  const items = request.items;
  const previewBusy = request.previewLoading;
  const nothingToDo = !previewBusy && request.kind === 'plan' && request.count === 0;
  const result = run?.result;
  const freed = result?.freed_bytes ?? run?.freedBytes ?? 0;
  const failedResults = (result?.results ?? []).filter((r) => r.status !== 'cleaned' && r.status !== 'skipped');
  const succeededCount = result?.cleaned ?? run?.done ?? 0;
  const remainingItems = run?.canceled
    ? request.items.filter((item) => !(result?.results ?? []).some((entry) => entry.id === item.id))
    : [];

  return (
    <div className="dialog-backdrop">
      <div
        ref={dialogRef}
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="clean-dialog-title"
        aria-describedby="clean-dialog-body"
      >
        <div className="dialog-head">
          <h2 id="clean-dialog-title" className="dialog-title">
            {title}
          </h2>
          {!run && (
            <button
              type="button"
              className="icon-button"
              onClick={closeClean}
              aria-label={t('windows.close')}
              title={t('windows.close')}
            >
              ×
            </button>
          )}
        </div>

        {run && run.status === 'failed' ? (
          <div className="dialog-body" id="clean-dialog-body">
            <p className="dialog-error">{run.message ?? t('windows.cleanErrorTitle')}</p>
            <div className="dialog-actions">
              <button type="button" className="secondary-button" onClick={closeClean} data-autofocus="true">
                {t('windows.close')}
              </button>
            </div>
          </div>
        ) : run ? (
          <div className="dialog-body" id="clean-dialog-body">
            {running ? (
              <div className="clean-progress" role="status" aria-live="polite">
                <p className="clean-progress-head">
                  {run.status === 'canceling' ? t('windows.stopping') : t('windows.cleaning')}
                </p>
                <p className="clean-progress-text">
                  {run.total > 0
                    ? t('windows.cleanProgress', {
                        done: run.done,
                        total: run.total,
                        freed: formatBytes(run.freedBytes),
                      })
                    : t('windows.cleanWorking')}
                </p>
                <div
                  className="progress-track"
                  role="progressbar"
                  aria-valuemin={0}
                  aria-valuemax={run.total || undefined}
                  aria-valuenow={run.total ? run.done : undefined}
                  aria-label={t('windows.cleaning')}
                >
                  <div
                    className={`progress-fill${run.total > 0 ? '' : ' indeterminate'}`}
                    style={run.total > 0 ? { width: `${Math.min(100, (run.done / run.total) * 100)}%` } : undefined}
                  />
                </div>
                {run.current && <p className="clean-progress-current">{run.current}</p>}
                <div className="dialog-actions">
                  <button
                    type="button"
                    className="secondary-button"
                    onClick={() => void cancelClean()}
                    disabled={run.status !== 'running'}
                  >
                    {run.status === 'canceling' ? t('windows.stopping') : t('windows.cleanStop')}
                  </button>
                </div>
              </div>
            ) : (
              <>
                <div className="result-box" role="status">
                  <h3 className="result-title">
                    {run.canceled
                      ? t('windows.cleanErrorTitle')
                      : run.dryRun
                        ? t('windows.previewPlan')
                        : t('windows.cleanFinished')}
                  </h3>
                  {run.canceled ? (
                    <>
                      <p>{t('windows.cleanCanceled', { freed: formatBytes(freed) })}</p>
                      {remainingItems.length > 0 && (
                        <>
                          <p className="dialog-note">
                            {t('windows.notCleanedCanceled', { count: remainingItems.length })}
                          </p>
                          <ul className="result-list" aria-label={t('windows.canceledLabel')}>
                            {remainingItems.slice(0, 8).map((item) => (
                              <li key={item.id}>
                                <span className="result-item-name">{item.name}</span>
                                <span className="result-item-reason">{t('windows.canceledLabel')}</span>
                              </li>
                            ))}
                          </ul>
                        </>
                      )}
                    </>
                  ) : run.dryRun ? (
                    <p>
                      {t('windows.cleanDryRunResult', {
                        count: result?.results?.length ?? request.count,
                        bytes: formatBytes(freed),
                      })}
                    </p>
                  ) : (
                    <p>
                      {t('windows.cleanDone', {
                        bytes: formatBytes(freed),
                        cleaned: succeededCount,
                        skipped: result?.skipped ?? 0,
                        failed: result?.failed ?? 0,
                      })}
                    </p>
                  )}
                  {result?.snapshot_note && <p className="result-note">{result.snapshot_note}</p>}
                  {failedResults.length > 0 && (
                    <ul className="result-list">
                      {failedResults.slice(0, 8).map((entry) => (
                        <li key={entry.id}>
                          <span className="result-item-name">{entry.name}</span>
                          <span className="result-item-reason">{entry.reason ?? entry.status}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
                <div className="dialog-actions">
                  <button type="button" className="secondary-button" onClick={closeClean} data-autofocus="true">
                    {t('windows.close')}
                  </button>
                </div>
              </>
            )}
          </div>
        ) : (
          <>
            <div className="dialog-body" id="clean-dialog-body">
              {request.description && <p className="dialog-description">{request.description}</p>}
              {request.kind === 'plan' && (
                <p className="dialog-summary">
                  {t('windows.cleanDialogBody', {
                    count: request.count,
                    bytes: formatBytes(request.bytes),
                  })}
                </p>
              )}
              {request.mode !== 'safe' && <p className="dialog-warning">{t('windows.cleanDialogDeep')}</p>}

              <section className="dialog-preview" aria-label={t('windows.itemsWillClean')}>
                <h3 className="dialog-preview-title">
                  {t('windows.itemsWillClean')}
                  {items.length > 0 && <span className="dialog-preview-count">{countLabel(t, items.length)}</span>}
                </h3>
                {previewBusy ? (
                  <p className="dialog-note">{t('windows.previewLoading')}</p>
                ) : items.length === 0 ? (
                  <p className="dialog-note">{nothingToDo ? t('windows.nothingToClean') : t('windows.previewEmpty')}</p>
                ) : (
                  <ul className="preview-list">
                    {items.slice(0, 60).map((item) => (
                      <li key={item.id}>
                        <span className="preview-name" title={item.path}>
                          {item.name}
                        </span>
                        <TierBadge tier={item.tier} />
                        <span className="preview-size">{formatBytes(item.total_bytes)}</span>
                      </li>
                    ))}
                  </ul>
                )}
                {items.length > 60 && <p className="dialog-note">{`… +${items.length - 60}`}</p>}
              </section>
              <p className="dialog-note">{t('windows.dryRunNote')}</p>
            </div>
            <div className="dialog-actions">
              <button type="button" className="secondary-button" onClick={closeClean}>
                {t('Cancel')}
              </button>
              <span className="group-spacer" />
              <button
                type="button"
                className="secondary-button"
                onClick={() => void startClean(true)}
                disabled={previewBusy || nothingToDo}
              >
                {t('windows.dryRun')}
              </button>
              <button
                ref={confirmRef}
                type="button"
                className="primary-button"
                onClick={() => void startClean(false)}
                disabled={previewBusy || nothingToDo}
                data-autofocus="true"
              >
                {t('windows.cleanConfirm')}
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
