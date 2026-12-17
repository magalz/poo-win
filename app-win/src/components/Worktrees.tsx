import { useCallback, useEffect, useState } from 'react';
import { api, errorText } from '../api';
import { outputJson, parseWorktrees, type WorktreeRepo } from '../data';
import { formatAge, formatBytes, tildePath } from '../format';
import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import { ErrorBanner } from './ErrorBanner';

export function Worktrees() {
  const { t } = useI18n();
  const { revealPath, status } = usePoo();
  const [repos, setRepos] = useState<WorktreeRepo[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const out = await api.listWorktrees();
      setRepos(parseWorktrees(outputJson(out)));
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

  const extraCheckouts = repos.reduce((sum, r) => sum + Math.max(0, r.worktrees.length - 1), 0);

  return (
    <div className="section-view">
      <div className="section-toolbar">
        <p className="section-note">
          {t('windows.worktreesNote', { count: extraCheckouts })}
        </p>
        <button type="button" className="secondary-button small" onClick={() => void load()} disabled={loading}>
          {t('windows.refresh')}
        </button>
      </div>
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      {loading && repos.length === 0 ? (
        <p className="loading-note">{t('windows.loading')}</p>
      ) : repos.length === 0 ? (
        <div className="empty-state compact">
          <h2 className="empty-title">{t('windows.noWorktrees')}</h2>
          <p className="empty-body">{t('windows.noWorktreesBody')}</p>
        </div>
      ) : (
        <div className="repo-groups">
          {repos.map((repo) => (
            <section key={repo.repo} className="card repo-group" aria-label={repo.repo}>
              <header className="repo-group-head">
                <h2 className="repo-name" title={repo.repo}>
                  {tildePath(repo.repo, status?.homeDir)}
                </h2>
                <span className="repo-meta">
                  {t('windows.checkoutsCount', { count: repo.worktrees.length })} · {formatBytes(repo.build_bytes)}
                </span>
              </header>
              <ul className="dense-list">
                {repo.worktrees.map((w) => {
                  const title = w.kind === 'repo' ? t('windows.mainCheckout') : w.branch || w.path;
                  const details = [
                    w.branch || t('windows.detached'),
                    w.dirty ? t('windows.uncommittedChanges') : null,
                    w.merged ? t('windows.merged') : null,
                    w.agent ? t('windows.agentLabel', { agent: w.agent }) : null,
                    w.status || null,
                  ].filter(Boolean);
                  const size = w.item?.total_bytes ?? w.build_bytes;
                  return (
                    <li key={w.path} className="data-row worktree-row">
                      <div className="row-main">
                        <div className="row-title-line">
                          <span className="row-name">{title}</span>
                          {w.item?.tier && <span className={`tier-badge tier-${w.item.tier}`}>{w.item.tier}</span>}
                        </div>
                        <div className="row-sub" title={w.path}>
                          {tildePath(w.path, status?.homeDir)}
                        </div>
                        <div className="row-sub">
                          {details.join(' · ')}
                          {w.last_activity ? ` · ${formatAge(w.last_activity, Date.now(), t)}` : ''}
                        </div>
                      </div>
                      <div className="row-side">
                        <span className="row-size">{formatBytes(size)}</span>
                        <button
                          type="button"
                          className="secondary-button small"
                          onClick={() => void revealPath(w.path)}
                        >
                          {t('windows.showInExplorer')}
                        </button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
