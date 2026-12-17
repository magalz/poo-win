import { useEffect, useRef, useState } from 'react';
import { useI18n } from '../i18n/context';
import { countLabel, formatBytes } from '../format';
import { allowedItemsForMode, type CleanMode } from '../model';
import { usePoo } from '../store';
import { TierBadge } from './TierBadge';

const MODE_LABEL: Record<CleanMode, string> = {
  safe: 'windows.cleanModeSafe',
  'in-use': 'windows.cleanModeInUse',
  dangerous: 'windows.cleanModeDangerous',
};

const MODE_HELP: Record<CleanMode, string> = {
  safe: 'windows.cleanModeSafeHelp',
  'in-use': 'windows.cleanModeInUseHelp',
  dangerous: 'windows.cleanModeDangerousHelp',
};

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function CleanDialog() {
  const { t } = useI18n();
  const { cleanRequest: request, cleanRun: run, closeClean, startClean, cancelClean, setCleanMode } = usePoo();
  const confirmRef = useRef<HTMLButtonElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const [dangerAck, setDangerAck] = useState(false);
  const open = request !== null;
  const running = run !== null && (run.status === 'running' || run.status === 'canceling');

  const requestMode = request?.mode;
  const requestPlanId = request?.planId;
  const requestKind = request?.kind;

  useEffect(() => {
    setDangerAck(false);
  }, [requestMode, requestPlanId, requestKind]);

  useEffect(() => {
    if (!open) return;
    previousFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const node = dialogRef.current;
    node?.focus();
    return () => {
      const previous = previousFocus.current;
      previousFocus.current = null;
      previous?.focus?.();
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !running) {
        event.preventDefault();
        closeClean();
        return;
      }
      if (event.key !== 'Tab') return;
      const node = dialogRef.current;
      if (!node) return;
      const focusable = [...node.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
        (el) => el.tabIndex >= 0 && !el.hasAttribute('hidden'),
      );
      if (focusable.length === 0) {
        event.preventDefault();
        node.focus();
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const active = document.activeElement;
      if (!node.contains(active)) {
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
        return;
      }
      if (event.shiftKey && active === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && active === last) {
        event.preventDefault();
        first.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, running, closeClean]);

  useEffect(() => {
    if (!open || run !== null) return;
    const target = dialogRef.current?.querySelector<HTMLButtonElement>('[data-autofocus="true"]');
    if (target && !target.disabled) target.focus();
  }, [open, run, requestMode, request?.previewLoading, request?.previewFailed]);

  if (!request) return null;

  const title = request.kind === 'plan' ? t('windows.cleanDialogTitle', { name: request.name }) : t('windows.cleanSelectedTitle');
  const items = request.items;
  const isSelection = request.kind === 'selection';
  const allowedItems = isSelection ? allowedItemsForMode(items, request.mode) : items;
  const allowedIds = new Set(allowedItems.map((item) => item.id));
  const allowedBytes = allowedItems.reduce((sum, item) => sum + item.total_bytes, 0);
  const previewBusy = request.previewLoading;
  const previewFailed = request.previewFailed;
  const nothingToDo =
    !previewBusy &&
    !previewFailed &&
    (isSelection ? allowedItems.length === 0 : request.count <= 0 || items.length === 0);
  const canAct =
    !previewBusy &&
    !previewFailed &&
    allowedItems.length > 0 &&
    (isSelection || request.count > 0);
  const dangerLocked = request.mode === 'dangerous' && !dangerAck;
  const cleanDisabled = !canAct || dangerLocked;
  const dryRunDisabled = !canAct;

  const result = run?.result;
  const freed = result?.freed_bytes ?? run?.freedBytes ?? 0;
  const failedResults = (result?.results ?? []).filter((r) => r.status === 'failed');
  const failedCount = result?.failed ?? failedResults.length;
  const succeededCount = result?.cleaned ?? run?.done ?? 0;
  const dryRunCount = result?.cleaned ?? result?.results?.length ?? request.count;
  const remainingItems = run?.canceled
    ? allowedItems.filter((item) => !(result?.results ?? []).some((entry) => entry.id === item.id))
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
        tabIndex={-1}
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
                        count: dryRunCount,
                        bytes: formatBytes(freed),
                      })}
                    </p>
                  ) : (
                    <p>
                      {t('windows.cleanDone', {
                        bytes: formatBytes(freed),
                        cleaned: succeededCount,
                        skipped: result?.skipped ?? 0,
                        failed: failedCount,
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
              <p className="dialog-warning">{t('windows.permanentDelete')}</p>

              {request.modes.length > 1 && (
                <section className="dialog-modes" aria-label={t('windows.cleanModeLabel')}>
                  <h3 className="dialog-preview-title">{t('windows.cleanModeLabel')}</h3>
                  <div role="radiogroup" aria-label={t('windows.cleanModeLabel')} className="mode-options">
                    {request.modes.map((mode) => (
                      <label key={mode} className="mode-option">
                        <input
                          type="radio"
                          name="clean-mode"
                          value={mode}
                          checked={request.mode === mode}
                          onChange={() => setCleanMode(mode)}
                        />
                        <span>{t(MODE_LABEL[mode])}</span>
                      </label>
                    ))}
                  </div>
                  <p className="dialog-note">{t(MODE_HELP[request.mode])}</p>
                  {request.mode === 'dangerous' && (
                    <label className="danger-ack">
                      <input
                        type="checkbox"
                        checked={dangerAck}
                        onChange={(event) => setDangerAck(event.target.checked)}
                      />
                      <span>{t('windows.cleanDangerAck')}</span>
                    </label>
                  )}
                </section>
              )}
              {request.modes.length === 1 && request.mode === 'safe' && (
                <p className="dialog-note">{t(MODE_HELP.safe)}</p>
              )}

              <section className="dialog-preview" aria-label={t('windows.itemsWillClean')}>
                <div className="dialog-preview-head">
                  <h3 className="dialog-preview-title">
                    {t('windows.itemsWillClean')}
                    {items.length > 0 && <span className="dialog-preview-count">{countLabel(t, items.length)}</span>}
                  </h3>
                  {allowedItems.length > 0 && (
                    <span className="dialog-allowed">
                      {isSelection
                        ? t('windows.cleanDialogAllowed', {
                            allowed: allowedItems.length,
                            total: items.length,
                            bytes: formatBytes(allowedBytes),
                          })
                        : formatBytes(allowedBytes)}
                    </span>
                  )}
                </div>
                {previewBusy ? (
                  <p className="dialog-note">{t('windows.previewLoading')}</p>
                ) : previewFailed ? (
                  <p className="dialog-error">
                    {request.previewError ?? t('windows.previewFailed')}
                  </p>
                ) : items.length === 0 ? (
                  <p className="dialog-note">{nothingToDo ? t('windows.nothingToClean') : t('windows.previewEmpty')}</p>
                ) : (
                  <ul className="preview-list">
                    {items.slice(0, 60).map((item) => {
                      const blocked = isSelection && !allowedIds.has(item.id);
                      const risks = item.risks ?? [];
                      const safeguards = item.safeguards ?? [];
                      return (
                        <li key={item.id} className={`preview-item${blocked ? ' blocked' : ''}`}>
                          <div className="preview-item-head">
                            <span className="preview-name" title={item.path}>
                              {item.name}
                            </span>
                            <TierBadge tier={item.tier} />
                            <span className="preview-size">{formatBytes(item.total_bytes)}</span>
                          </div>
                          {(risks.length > 0 || safeguards.length > 0 || blocked) && (
                            <div className="preview-item-notes">
                              {blocked && <p className="preview-skipped">{t('windows.cleanDialogSkipped')}</p>}
                              {risks.length > 0 && (
                                <ul className="preview-risk-list" aria-label={t('windows.cleanDialogRisks')}>
                                  {risks.map((risk) => (
                                    <li key={risk.tag} className="preview-risk" data-level={risk.level}>
                                      {risk.message}
                                    </li>
                                  ))}
                                </ul>
                              )}
                              {safeguards.length > 0 && (
                                <ul className="preview-safeguard-list" aria-label={t('windows.cleanDialogSafeguards')}>
                                  {safeguards.map((safeguard) => (
                                    <li key={safeguard}>{safeguard}</li>
                                  ))}
                                </ul>
                              )}
                            </div>
                          )}
                        </li>
                      );
                    })}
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
                disabled={dryRunDisabled}
              >
                {t('windows.dryRun')}
              </button>
              <button
                ref={confirmRef}
                type="button"
                className="primary-button"
                onClick={() => void startClean(false)}
                disabled={cleanDisabled}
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
