import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, errorText } from '../api';
import { outputJson, parseProjects, POLICY_VALUES, type PolicyValue, type ProjectRecord } from '../data';
import { formatAge, formatBytes, tildePath } from '../format';
import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import { ConfirmDialog } from './ConfirmDialog';
import { ErrorBanner } from './ErrorBanner';

interface PolicyChange {
  project: ProjectRecord;
  policy: PolicyValue;
  note?: string;
}

export function Projects() {
  const { t } = useI18n();
  const { report, config, loadConfig, revealPath, flash, status } = usePoo();
  const [projects, setProjects] = useState<ProjectRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [pending, setPending] = useState<PolicyChange | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const out = await api.listProjects();
      setProjects(parseProjects(outputJson(out)));
      setError(null);
    } catch (e) {
      setError(errorText(e));
      if (report) setProjects(parseProjects({ projects: report.projects }));
    } finally {
      setLoading(false);
    }
  }, [report]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    const next: Record<string, string> = {};
    for (const p of projects) {
      next[p.path] = config?.projects[p.path]?.note ?? '';
    }
    setNotes(next);
  }, [projects, config]);

  const sorted = useMemo(
    () => projects.slice().sort((a, b) => b.artifact_bytes - a.artifact_bytes || a.name.localeCompare(b.name)),
    [projects],
  );

  const applyChange = async () => {
    if (!pending) return;
    setBusy(true);
    try {
      await api.setProjectPolicy(pending.project.path, pending.policy, pending.note);
      setPending(null);
      setError(null);
      await loadConfig();
      await load();
      flash(t('windows.saved'));
    } catch (e) {
      setError(errorText(e));
      setPending(null);
    } finally {
      setBusy(false);
    }
  };

  const policyLabel = (policy: string) => {
    switch (policy) {
      case 'auto':
        return t('windows.policyAuto');
      case 'active':
        return t('windows.policyActive');
      case 'stale':
        return t('windows.policyStale');
      case 'protected':
        return t('windows.policyProtected');
      default:
        return policy;
    }
  };

  const kindLabel = (kind: string) => {
    if (kind === 'repo') return t('windows.kindRepo');
    if (kind === 'worktree') return t('windows.kindWorktree');
    return t('windows.kindFolder');
  };

  return (
    <div className="section-view">
      <div className="section-toolbar">
        <p className="section-note">{t('windows.projectsNote')}</p>
        <button type="button" className="secondary-button small" onClick={() => void load()} disabled={loading}>
          {t('windows.refresh')}
        </button>
      </div>
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      {loading && sorted.length === 0 ? (
        <p className="loading-note">{t('windows.loading')}</p>
      ) : sorted.length === 0 ? (
        <div className="empty-state compact">
          <h2 className="empty-title">{t('windows.noProjects')}</h2>
          <p className="empty-body">{t('windows.noProjectsBody')}</p>
        </div>
      ) : (
        <ul className="data-list" aria-label={t('Projects')}>
          {sorted.map((p) => {
            const policy = POLICY_VALUES.includes(p.policy as PolicyValue) ? (p.policy as PolicyValue) : 'auto';
            const note = notes[p.path] ?? '';
            return (
              <li key={p.path} className="data-row project-row">
                <div className="row-main">
                  <div className="row-title-line">
                    <span className="row-name">{p.name}</span>
                    <span className="pill">{kindLabel(p.kind)}</span>
                    {p.agent && <span className="pill">{p.agent}</span>}
                    {policy !== 'auto' && <span className="pill policy-pill">{policyLabel(policy)}</span>}
                  </div>
                  <div className="row-sub" title={p.path}>
                    {tildePath(p.path, status?.homeDir)}
                  </div>
                  <div className="row-sub">
                    {[p.status, p.branch, p.dirty ? t('windows.uncommittedChanges') : null, p.merged ? t('windows.merged') : null]
                      .filter(Boolean)
                      .join(' · ')}
                    {p.last_activity ? ` · ${formatAge(p.last_activity, Date.now(), t)}` : ''}
                  </div>
                </div>
                <div className="row-side">
                  <span className="row-size">{formatBytes(p.artifact_bytes)}</span>
                  <button type="button" className="secondary-button small" onClick={() => void revealPath(p.path)}>
                    {t('windows.showInExplorer')}
                  </button>
                </div>
                <div className="project-controls">
                  <label className="inline-field">
                    <span>{t('windows.policy')}</span>
                    <select
                      value={policy}
                      aria-label={t('windows.policyFor', { name: p.name })}
                      onChange={(event) => {
                        const next = event.target.value as PolicyValue;
                        if (next === policy) return;
                        setPending({ project: p, policy: next, note: note.trim() || undefined });
                      }}
                    >
                      {POLICY_VALUES.map((value) => (
                        <option key={value} value={value}>
                          {policyLabel(value)}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="inline-field grow">
                    <span>{t('windows.note')}</span>
                    <input
                      type="text"
                      value={note}
                      maxLength={500}
                      placeholder={t('windows.notePlaceholder')}
                      aria-label={t('windows.noteFor', { name: p.name })}
                      onChange={(event) => setNotes((current) => ({ ...current, [p.path]: event.target.value }))}
                    />
                  </label>
                  <button
                    type="button"
                    className="secondary-button small"
                    disabled={note === (config?.projects[p.path]?.note ?? '')}
                    onClick={() =>
                      setPending({ project: p, policy, note: note.trim() || undefined })
                    }
                  >
                    {t('windows.saveNote')}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {pending && (
        <ConfirmDialog
          title={t('windows.confirmPolicyTitle')}
          body={
            <p>
              {t('windows.confirmPolicyBody', {
                name: pending.project.name,
                policy: policyLabel(pending.policy),
              })}
            </p>
          }
          confirmLabel={t('windows.save')}
          busy={busy}
          onCancel={() => setPending(null)}
          onConfirm={() => void applyChange()}
        />
      )}
    </div>
  );
}
