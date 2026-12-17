import { useCallback, useEffect, useState } from 'react';
import { api, errorText } from '../api';
import {
  outputJson,
  parseHistory,
  parseRebuilt,
  type HistoryEntry,
  type RebuiltEntry,
} from '../data';
import { formatAge, formatBytes, formatDuration, tildePath } from '../format';
import { useI18n } from '../i18n/context';
import { usePoo } from '../store';
import { ErrorBanner } from './ErrorBanner';

export function History() {
  const { t } = useI18n();
  const { status, dataRevision } = usePoo();
  const [tab, setTab] = useState<'cleans' | 'rebuilt'>('cleans');
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [rebuilt, setRebuilt] = useState<RebuiltEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (which: 'cleans' | 'rebuilt') => {
    setLoading(true);
    try {
      const out = await api.listHistory(which === 'rebuilt', 200);
      const json = outputJson(out);
      if (which === 'rebuilt') setRebuilt(parseRebuilt(json));
      else setHistory(parseHistory(json));
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(tab);
  }, [tab, load, dataRevision]);

  const actorLabel = (actor: string | null) => {
    if (!actor) return t('windows.actorUnknown');
    if (actor === 'app') return t('windows.actorApp');
    if (actor === 'cli') return t('windows.actorCli');
    if (actor === 'mcp') return t('windows.actorMcp');
    if (actor.startsWith('schedule:')) {
      return t('windows.actorSchedule', { id: actor.slice('schedule:'.length) });
    }
    if (actor.startsWith('hook:')) {
      return t('windows.actorHook', { agent: actor.slice('hook:'.length) });
    }
    return actor;
  };

  const rows = tab === 'cleans' ? history : rebuilt;

  return (
    <div className="section-view history">
      <div className="section-toolbar">
        <div className="segmented" role="tablist" aria-label={t('windows.historyType')}>
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'cleans'}
            className={`chip${tab === 'cleans' ? ' active' : ''}`}
            onClick={() => setTab('cleans')}
          >
            {t('windows.historyCleans')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'rebuilt'}
            className={`chip${tab === 'rebuilt' ? ' active' : ''}`}
            onClick={() => setTab('rebuilt')}
          >
            {t('windows.historyRebuilt')}
          </button>
        </div>
        <button type="button" className="secondary-button small" onClick={() => void load(tab)} disabled={loading}>
          {t('windows.refresh')}
        </button>
      </div>
      <p className="section-note">
        {tab === 'cleans' ? t('windows.historyCleansNote') : t('windows.historyRebuiltNote')}
      </p>
      {error && <ErrorBanner message={error} onDismiss={() => setError(null)} />}
      {loading && rows.length === 0 ? (
        <p className="loading-note">{t('windows.loading')}</p>
      ) : rows.length === 0 ? (
        <div className="empty-state compact">
          <h2 className="empty-title">
            {tab === 'cleans' ? t('windows.noHistory') : t('windows.noRebuilt')}
          </h2>
          <p className="empty-body">
            {tab === 'cleans' ? t('windows.noHistoryBody') : t('windows.noRebuiltBody')}
          </p>
        </div>
      ) : tab === 'cleans' ? (
        <ul className="data-list" aria-label={t('windows.historyCleans')}>
          {history.map((h, idx) => (
            <li key={`${h.at}-${idx}`} className="data-row history-row">
              <div className="row-main">
                <div className="row-title-line">
                  <span className="row-name">{formatBytes(h.bytes)}</span>
                  <span className="pill">{actorLabel(h.actor)}</span>
                  {h.status && <span className="pill">{h.status}</span>}
                </div>
                <div className="row-sub" title={h.path ?? ''}>
                  {h.path ? tildePath(h.path, status?.homeDir) : t('windows.historyNoPath')}
                </div>
                {h.rule && <div className="row-sub">{h.rule}{h.tier ? ` · ${h.tier}` : ''}</div>}
              </div>
              <div className="row-side">
                <span className="row-sub">{formatAge(h.at, Date.now(), t)}</span>
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <ul className="data-list" aria-label={t('windows.historyRebuilt')}>
          {rebuilt.map((r, idx) => (
            <li key={`${r.cleaned_at}-${r.path}-${idx}`} className="data-row history-row">
              <div className="row-main">
                <div className="row-title-line">
                  <span className="row-name">{formatBytes(r.bytes_now)}</span>
                  <span className="pill">{actorLabel(r.actor)}</span>
                  <span className="pill">{r.tier}</span>
                </div>
                <div className="row-sub" title={r.path}>
                  {tildePath(r.path, status?.homeDir)}
                </div>
                <div className="row-sub">
                  {r.rule}
                  {r.project ? ` · ${tildePath(r.project, status?.homeDir)}` : ''}
                </div>
              </div>
              <div className="row-side">
                <span className="row-sub">
                  {t('windows.historyBackAfter', { span: formatDuration(Math.max(0, r.back_after_secs) * 1000) })}
                </span>
                <span className="row-sub">
                  {t('windows.historyCleanedAge', { age: formatAge(r.cleaned_at, Date.now(), t) })}
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
