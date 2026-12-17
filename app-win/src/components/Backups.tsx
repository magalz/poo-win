import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, errorText } from '../api';
import { outputJson, parseBackups, type BackupList, type BackupRecord } from '../data';
import { baseName, formatAge, formatBytes, tildePath } from '../format';
import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import { ConfirmDialog } from './ConfirmDialog';
import { ErrorBanner } from './ErrorBanner';

type PendingAction =
  | { kind: 'prune'; ids: string[]; label: string }
  | { kind: 'prune-old'; days: number }
  | { kind: 'restore'; backup: BackupRecord };

export function Backups() {
  const { t } = useI18n();
  const { revealPath, setView, status, flash } = usePoo();
  const [data, setData] = useState<BackupList | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [pending, setPending] = useState<PendingAction | null>(null);
  const [restoreTo, setRestoreTo] = useState('');
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const out = await api.listBackups();
      const parsed = parseBackups(outputJson(out));
      setData(parsed);
      setSelected((current) => new Set([...current].filter((id) => parsed.backups.some((b) => b.id === id))));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const backups = useMemo(
    () => (data?.backups ?? []).slice().sort((a, b) => b.at - a.at),
    [data],
  );

  const run = async (action: PendingAction) => {
    setBusy(true);
    try {
      if (action.kind === 'prune') {
        await api.pruneBackups({ ids: action.ids });
        setNote(t('windows.prunedBackups', { count: action.ids.length }));
        setSelected((current) => {
          const next = new Set(current);
          for (const id of action.ids) next.delete(id);
          return next;
        });
      } else if (action.kind === 'prune-old') {
        await api.pruneBackups({ olderThanDays: action.days });
        setNote(t('windows.prunedOlder', { days: action.days }));
      } else {
        const to = restoreTo.trim();
        await api.restoreBackup(action.backup.id, to ? to : undefined);
        setNote(t('windows.restoredBackup', { name: backupTitle(action.backup) }));
      }
      setPending(null);
      setRestoreTo('');
      setError(null);
      await load();
      flash(t('windows.saved'));
    } catch (e) {
      setError(errorText(e));
      setPending(null);
    } finally {
      setBusy(false);
    }
  };

  const pickRestoreFolder = async () => {
    try {
      const picked = await api.pickFolder(t('windows.restoreToOptional'));
      if (picked) setRestoreTo(picked);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const kindLabel = (kind: string) => {
    if (kind === 'files') return t('windows.kindFiles');
    if (kind === 'stash') return t('windows.kindStash');
    if (kind === 'branch') return t('windows.kindBranch');
    return kind;
  };

  const backupTitle = (b: BackupRecord) =>
    b.label || (b.source ? baseName(b.source) : b.id);

  const keepSentence = () => {
    const days = data?.auto_prune_days ?? null;
    if (days !== null && days > 0) return t('windows.backupsKeptDays', { days });
    return t('windows.backupsKept');
  };

  const budget = data?.budget_bytes ?? 0;
  const total = data?.total_bytes ?? backups.reduce((sum, b) => sum + b.bytes, 0);
  const selectedIds = [...selected];

  return (
    <div className="section-view">
      <div className="backups-header card">
        <div>
          <div className="backups-total">
            {budget > 0
              ? t('windows.backupsOfBudget', { total: formatBytes(total), budget: formatBytes(budget) })
              : t('windows.backupsTotal', { total: formatBytes(total) })}
          </div>
          <div className="row-sub">{keepSentence()}</div>
        </div>
        <div className="section-toolbar compact">
          {data?.dir && (
            <button type="button" className="secondary-button small" onClick={() => void revealPath(data.dir!)}>
              {t('windows.openFolder')}
            </button>
          )}
          <button type="button" className="secondary-button small" onClick={() => setView('settings')}>
            {t('windows.settings')}
          </button>
          <button
            type="button"
            className="secondary-button small"
            disabled={backups.length === 0 || busy}
            onClick={() => setPending({ kind: 'prune-old', days: 30 })}
          >
            {t('windows.pruneOlder30')}
          </button>
        </div>
      </div>
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      {note && (
        <p className="success-note" role="status">
          {note}
        </p>
      )}
      {loading && data === null ? (
        <p className="loading-note">{t('windows.loading')}</p>
      ) : backups.length === 0 ? (
        <div className="empty-state compact">
          <h2 className="empty-title">{t('windows.noBackups')}</h2>
          <p className="empty-body">{t('windows.noBackupsBody')}</p>
        </div>
      ) : (
        <ul className="data-list" aria-label={t('Backups')}>
          {backups.map((b) => {
            const detailParts = [
              b.source ? t('windows.fromPath', { path: tildePath(b.source, status?.homeDir) }) : null,
              b.kind !== 'files' && b.repo ? t('windows.inRepo', { path: tildePath(b.repo, status?.homeDir) }) : null,
              b.kind !== 'files' && b.ref ? b.ref : null,
            ].filter(Boolean);
            return (
              <li key={b.id} className="data-row backup-row">
                <label className="checkbox-label">
                  <input
                    type="checkbox"
                    checked={selected.has(b.id)}
                    aria-label={t('windows.selectBackup', { name: backupTitle(b) })}
                    onChange={() =>
                      setSelected((current) => {
                        const next = new Set(current);
                        if (next.has(b.id)) next.delete(b.id);
                        else next.add(b.id);
                        return next;
                      })
                    }
                  />
                </label>
                <div className="row-main">
                  <div className="row-title-line">
                    <span className="row-name">{backupTitle(b)}</span>
                    <span className="pill">{kindLabel(b.kind)}</span>
                    {!b.exists && <span className="pill danger-pill">{t('windows.missing')}</span>}
                  </div>
                  <div className="row-sub" title={b.source ?? b.path ?? b.id}>
                    {detailParts.join(' · ')}
                  </div>
                </div>
                <div className="row-side">
                  <span className="row-sub">{formatAge(b.at, Date.now(), t)}</span>
                  {b.kind === 'files' && (
                    <span className="row-sub">
                      {t('windows.filesCount', { count: b.files })} · {formatBytes(b.bytes)}
                    </span>
                  )}
                  {b.kind === 'files' && b.path && (
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={!b.exists}
                      onClick={() => void revealPath(b.path!)}
                    >
                      {t('windows.showInExplorer')}
                    </button>
                  )}
                  {b.kind === 'files' && (
                    <button
                      type="button"
                      className="secondary-button small"
                      disabled={!b.exists || busy}
                      onClick={() => {
                        setRestoreTo('');
                        setPending({ kind: 'restore', backup: b });
                      }}
                    >
                      {t('windows.restore')}
                    </button>
                  )}
                  <button
                    type="button"
                    className="secondary-button small"
                    disabled={busy}
                    onClick={() => setPending({ kind: 'prune', ids: [b.id], label: backupTitle(b) })}
                  >
                    {t('windows.prune')}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {(selectedIds.length > 0 || note) && (
        <div className="floating-bar" role="region" aria-label={t('windows.backupActions')}>
          {note && <span>{note}</span>}
          <span className="floating-spacer" />
          {selectedIds.length > 0 && (
            <button
              type="button"
              className="primary-button danger"
              disabled={busy}
              onClick={() =>
                setPending({
                  kind: 'prune',
                  ids: selectedIds,
                  label: t('windows.itemsCount', { count: selectedIds.length }),
                })
              }
            >
              {t('windows.pruneSelected', { count: selectedIds.length })}
            </button>
          )}
        </div>
      )}
      {pending && (
        <ConfirmDialog
          title={
            pending.kind === 'prune'
              ? t('windows.confirmPruneTitle', { count: pending.ids.length })
              : pending.kind === 'prune-old'
                ? t('windows.confirmPruneOldTitle', { days: pending.days })
                : t('windows.confirmRestoreTitle', { name: backupTitle(pending.backup) })
          }
          body={
            pending.kind === 'prune' || pending.kind === 'prune-old' ? (
              <p>{t('windows.confirmPruneBody')}</p>
            ) : (
              <p>
                {t('windows.confirmRestoreBody', {
                  count: pending.backup.files,
                  path: pending.backup.source ? tildePath(pending.backup.source, status?.homeDir) : t('windows.whereItCameFrom'),
                })}
              </p>
            )
          }
          confirmLabel={
            pending.kind === 'restore' ? t('windows.restore') : t('windows.prune')
          }
          danger={pending.kind !== 'restore'}
          busy={busy}
          onCancel={() => {
            setPending(null);
            setRestoreTo('');
          }}
          onConfirm={() => void run(pending)}
        >
          {pending.kind === 'restore' && (
            <label className="dialog-field">
              <span>{t('windows.restoreToOptional')}</span>
              <div className="onboarding-path-row">
                <input
                  type="text"
                  value={restoreTo}
                  placeholder={t('windows.restoreToPlaceholder')}
                  onChange={(event) => setRestoreTo(event.target.value)}
                />
                <button type="button" className="secondary-button" disabled={busy} onClick={() => void pickRestoreFolder()}>
                  {t('windows.browse')}
                </button>
              </div>
            </label>
          )}
        </ConfirmDialog>
      )}
    </div>
  );
}
