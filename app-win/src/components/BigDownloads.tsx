import { useEffect, useMemo, useState } from 'react';
import { formatAge, formatBytes, tildePath } from '../format';
import { useI18n } from '../i18n/context';
import { isBigDownload, type Item } from '../model';
import { usePoo } from '../store';
import { EmptyState } from './EmptyState';
import { Icon } from './Icon';
import { TierBadge } from './TierBadge';

export function BigDownloads() {
  const { t } = useI18n();
  const { report, openItemsClean, revealPath, cleanRun, scanning, status } = usePoo();
  const [picked, setPicked] = useState<Set<string>>(() => new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [details, setDetails] = useState<Set<string>>(() => new Set());

  const items = useMemo(
    () =>
      (report?.items ?? [])
        .filter(isBigDownload)
        .slice()
        .sort((a, b) => b.total_bytes - a.total_bytes),
    [report],
  );

  const groups = useMemo(() => {
    const map = new Map<string, Item[]>();
    for (const item of items) {
      const key = item.group || item.bucket || '';
      const bucket = map.get(key);
      if (bucket) bucket.push(item);
      else map.set(key, [item]);
    }
    return [...map.entries()]
      .map(([name, groupItems]) => ({
        name,
        items: groupItems,
        bytes: groupItems.reduce((sum, i) => sum + i.total_bytes, 0),
      }))
      .sort((a, b) => b.bytes - a.bytes);
  }, [items]);

  useEffect(() => {
    const ids = new Set(items.map((i) => i.id));
    setPicked((current) => new Set([...current].filter((id) => ids.has(id))));
    setExpanded((current) => {
      if (current.size > 0 || groups.length === 0) return current;
      return new Set([groups[0].name]);
    });
  }, [items, groups]);

  if (!report) return <EmptyState />;

  const selected = items.filter((i) => picked.has(i.id));
  const busy = scanning || cleanRun?.status === 'running' || cleanRun?.status === 'canceling';

  const toggle = (id: string) =>
    setPicked((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const toggleGroup = (groupItems: Item[]) => {
    const ids = groupItems.map((i) => i.id);
    const all = ids.every((id) => picked.has(id));
    setPicked((current) => {
      const next = new Set(current);
      for (const id of ids) {
        if (all) next.delete(id);
        else next.add(id);
      }
      return next;
    });
  };

  const toggleSet = (setter: typeof setExpanded, id: string) =>
    setter((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <div className="section-view big-downloads">
      <p className="section-note">{t('windows.bigDownloadsNote')}</p>
      {groups.length === 0 ? (
        <div className="empty-state compact">
          <h2 className="empty-title">{t('windows.noBigDownloads')}</h2>
          <p className="empty-body">{t('windows.noBigDownloadsBody')}</p>
        </div>
      ) : (
        <div className="download-groups">
          {groups.map((group) => {
            const ids = group.items.map((i) => i.id);
            const all = ids.every((id) => picked.has(id));
            const some = !all && ids.some((id) => picked.has(id));
            const open = expanded.has(group.name);
            return (
              <section key={group.name} className="card download-group">
                <div className="download-group-head">
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={open ? t('windows.collapseGroup', { name: group.name }) : t('windows.expandGroup', { name: group.name })}
                    aria-expanded={open}
                    onClick={() => toggleSet(setExpanded, group.name)}
                  >
                    <Icon name="chevron" size={14} className={open ? 'chevron-open' : undefined} />
                  </button>
                  <label className="checkbox-label">
                    <input
                      type="checkbox"
                      checked={all}
                      ref={(el) => {
                        if (el) el.indeterminate = some;
                      }}
                      aria-label={all ? t('windows.deselectGroup', { name: group.name }) : t('windows.selectGroup', { name: group.name })}
                      onChange={() => toggleGroup(group.items)}
                    />
                  </label>
                  <h2 className="download-group-name">{group.name}</h2>
                  <span className="nav-meta">{group.items.length}</span>
                  <span className="row-size">{formatBytes(group.bytes)}</span>
                </div>
                {open && (
                  <ul className="dense-list">
                    {group.items.map((item) => {
                      const showDetails = details.has(item.id);
                      const used = item.last_used
                        ? t('windows.usedAge', { age: formatAge(item.last_used, Date.now(), t) })
                        : t('windows.neverUsed');
                      const summary = [used, item.reasons[0]].filter(Boolean).join(' · ');
                      return (
                        <li key={item.id} className="download-row">
                          <div className="data-row">
                            <label className="checkbox-label">
                              <input
                                type="checkbox"
                                checked={picked.has(item.id)}
                                aria-label={t('windows.selectItem', { name: item.name })}
                                onChange={() => toggle(item.id)}
                              />
                            </label>
                            <div className="row-main">
                              <div className="row-title-line">
                                <span className="row-name">{item.name}</span>
                                <TierBadge tier={item.tier} />
                              </div>
                              <div className="row-sub">{summary}</div>
                            </div>
                            <div className="row-side">
                              <span className="row-size">{formatBytes(item.total_bytes)}</span>
                              <button
                                type="button"
                                className="secondary-button small"
                                aria-expanded={showDetails}
                                onClick={() => toggleSet(setDetails, item.id)}
                              >
                                {t('windows.details')}
                              </button>
                              {!item.path.includes('://') && (
                                <button
                                  type="button"
                                  className="secondary-button small"
                                  onClick={() => void revealPath(item.path)}
                                >
                                  {t('windows.showInExplorer')}
                                </button>
                              )}
                            </div>
                          </div>
                          {showDetails && (
                            <dl className="details-grid">
                              <dt>{t('windows.getItBack')}</dt>
                              <dd>{item.rebuild || t('windows.redownloadAgain')}</dd>
                              <dt>{t('windows.lastUsed')}</dt>
                              <dd>{formatAge(item.last_used, Date.now(), t)}</dd>
                              {item.reasons.length > 1 && (
                                <>
                                  <dt>{t('windows.notesLabel')}</dt>
                                  <dd>{item.reasons.join('; ')}</dd>
                                </>
                              )}
                              {!item.path.includes('://') && (
                                <>
                                  <dt>{t('windows.where')}</dt>
                                  <dd title={item.path}>{tildePath(item.path, status?.homeDir)}</dd>
                                </>
                              )}
                            </dl>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>
            );
          })}
        </div>
      )}
      {selected.length > 0 && (
        <div className="floating-bar" role="region" aria-label={t('windows.selectionBar')}>
          <span>{t('windows.selectedCount', { count: selected.length })}</span>
          <button type="button" className="link-button" onClick={() => setPicked(new Set())}>
            {t('windows.deselectAll')}
          </button>
          <span className="floating-spacer" />
          <button
            type="button"
            className="primary-button"
            disabled={busy}
            onClick={() => openItemsClean(selected)}
          >
            {t('windows.removeSelected', { bytes: formatBytes(selected.reduce((sum, i) => sum + i.total_bytes, 0)) })}
          </button>
        </div>
      )}
    </div>
  );
}
