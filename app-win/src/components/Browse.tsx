import { useI18n } from '../i18n/context';
import { browseItems } from '../browse';
import { baseName, countLabel, formatAge, formatBytes } from '../format';
import { whyLabel } from '../itemText';
import {
  findItem,
  isCleanable,
  STATUS_LABEL_KEY,
  TIER_LABEL_KEY,
  TIERS,
  visibleBuckets,
  type Item,
  type ItemStatus,
} from '../model';
import { usePoo } from '../store';
import { EmptyState } from './EmptyState';
import { Icon } from './Icon';
import { EmptyInspector, ItemInspector } from './ItemInspector';
import { TierBadge } from './TierBadge';

const STATUSES: ItemStatus[] = ['notInUse', 'inUse', 'needsLook'];

function rowSubtitle(item: Item, t: (key: string, vars?: Record<string, string | number>) => string): string {
  const why = whyLabel(item, t);
  if (item.project) {
    const projectName = baseName(item.project);
    if (!item.name.startsWith(projectName)) return `${projectName} · ${why}`;
  }
  return why;
}

export function Browse() {
  const { t } = useI18n();
  const poo = usePoo();
  const {
    report,
    filter,
    setFilter,
    resetFilter,
    inspectedId,
    setInspectedId,
    selection,
    toggleSelect,
    selectItems,
    selectedItems,
    clearSelection,
    openSelectionClean,
    scanning,
    cleanRun,
  } = poo;

  if (!report) return <EmptyState />;

  const { groups, items, totalBytes } = browseItems(report, filter);
  const inspected = findItem(report, inspectedId);
  const busy = scanning || cleanRun?.status === 'running' || cleanRun?.status === 'canceling';
  const buckets = visibleBuckets(report).slice().sort((a, b) => b.bytes - a.bytes);
  const hasActiveFilter =
    filter.query.trim() !== '' || filter.statuses.length > 0 || filter.bucket !== null || filter.tier !== 'all';

  const toggleStatus = (status: ItemStatus) => {
    const has = filter.statuses.includes(status);
    setFilter({
      statuses: has ? filter.statuses.filter((s) => s !== status) : [...filter.statuses, status],
    });
  };

  const groupTitle = (group: (typeof groups)[number]): string => {
    if (group.status) return t(STATUS_LABEL_KEY[group.status]);
    if (group.id === 'all') return t('All items');
    return group.title;
  };

  const selectGroupNotInUse = (group: (typeof groups)[number]) => {
    const ids = new Set(group.cleanableIds);
    selectItems(group.items.filter((i) => ids.has(i.id)), true);
  };

  return (
    <div className="browse">
      <div className="filter-bar">
        <div className="filter-row">
          <label className="search-field">
            <Icon name="search" size={15} />
            <input
              type="search"
              value={filter.query}
              placeholder={t('Name or path')}
              aria-label={t('windows.searchItems')}
              onChange={(event) => setFilter({ query: event.target.value })}
            />
          </label>
          <div className="chips" role="group" aria-label={t('windows.filterStatus')}>
            <button
              type="button"
              className={`chip${filter.statuses.length === 0 ? ' active' : ''}`}
              aria-pressed={filter.statuses.length === 0}
              onClick={() => setFilter({ statuses: [] })}
            >
              {t('All')}
            </button>
            {STATUSES.map((status) => (
              <button
                key={status}
                type="button"
                className={`chip${filter.statuses.includes(status) ? ' active' : ''}`}
                aria-pressed={filter.statuses.includes(status)}
                onClick={() => toggleStatus(status)}
              >
                {t(STATUS_LABEL_KEY[status])}
              </button>
            ))}
          </div>
        </div>
        <div className="filter-row secondary">
          <label className="select-field">
            <span>{t('windows.bucket')}</span>
            <select
              value={filter.bucket ?? ''}
              aria-label={t('windows.bucket')}
              onChange={(event) => setFilter({ bucket: event.target.value === '' ? null : event.target.value, query: '' })}
            >
              <option value="">{t('All buckets')}</option>
              {buckets.map((bucket) => (
                <option key={bucket.id} value={bucket.id}>
                  {t(bucket.name)}
                </option>
              ))}
            </select>
          </label>
          <label className="select-field">
            <span>{t('windows.tier')}</span>
            <select
              value={filter.tier}
              aria-label={t('windows.tier')}
              onChange={(event) => setFilter({ tier: event.target.value as typeof filter.tier })}
            >
              <option value="all">{t('windows.tierAll')}</option>
              {TIERS.map((tier) => (
                <option key={tier} value={tier}>
                  {t(TIER_LABEL_KEY[tier])}
                </option>
              ))}
            </select>
          </label>
          <label className="select-field">
            <span>{t('Sort By')}</span>
            <select
              value={filter.sort}
              aria-label={t('windows.sortBy')}
              onChange={(event) => setFilter({ sort: event.target.value as typeof filter.sort })}
            >
              <option value="size">{t('Size')}</option>
              <option value="age">{t('windows.age')}</option>
              <option value="tier">{t('windows.tier')}</option>
              <option value="name">{t('Name')}</option>
            </select>
          </label>
          <label className="select-field">
            <span>{t('windows.groupBy')}</span>
            <select
              value={filter.grouping}
              aria-label={t('windows.groupBy')}
              onChange={(event) => setFilter({ grouping: event.target.value as typeof filter.grouping })}
            >
              <option value="bucket">{t('windows.groupBucket')}</option>
              <option value="status">{t('Status')}</option>
              <option value="none">{t('None')}</option>
            </select>
          </label>
          <span className="result-summary">
            {countLabel(t, items.length)} · {formatBytes(totalBytes)}
          </span>
          {hasActiveFilter && (
            <button type="button" className="link-button" onClick={resetFilter}>
              {t('windows.clearFilters')}
            </button>
          )}
          {filter.group && (
            <button
              type="button"
              className="chip active"
              onClick={() => setFilter({ group: null })}
              aria-label={`${t('Show every group')}: ${filter.group}`}
            >
              {filter.group} ×
            </button>
          )}
        </div>
      </div>

      <div className="browse-layout">
        <div className="browse-list">
          {groups.length === 0 ? (
            <div className="no-matches">
              <h2>{t('Nothing matches these filters')}</h2>
              <p>{t('windows.noMatchesBody')}</p>
              <button type="button" className="secondary-button" onClick={resetFilter}>
                {t('Show Everything')}
              </button>
            </div>
          ) : (
            groups.map((group) => {
              const title = groupTitle(group);
              const headingId = `group-${group.id.replace(/[^a-zA-Z0-9_-]/g, '_')}`;
              return (
                <section key={group.id} className="browse-group" aria-labelledby={headingId}>
                  <div className="group-head">
                    {group.bucketColor && (
                      <span className="bucket-dot" style={{ background: group.bucketColor }} aria-hidden="true" />
                    )}
                    {group.status && <span className={`status-dot status-${group.status}`} aria-hidden="true" />}
                    <h3 id={headingId} className="group-title">
                      {title}
                    </h3>
                    {group.subtitle && <span className="group-subtitle">{t(group.subtitle)}</span>}
                    <span className="group-count">{group.items.length}</span>
                    <span className="group-spacer" />
                    {group.cleanableIds.length > 0 && (
                      <button
                        type="button"
                        className="link-button small"
                        onClick={() => selectGroupNotInUse(group)}
                        title={t('windows.selectNotInUse')}
                        aria-label={`${t('windows.selectNotInUse')}: ${title}`}
                      >
                        {t('Select Not in Use')}
                      </button>
                    )}
                    <span className="group-bytes">{formatBytes(group.bytes)}</span>
                  </div>
                  <ul className="card dense-list">
                    {group.items.map((item) => {
                      const cleanable = isCleanable(item);
                      const checked = selection.has(item.id);
                      const active = inspectedId === item.id;
                      return (
                        <li key={item.id} className={`browse-row${active ? ' selected' : ''}`}>
                          <input
                            type="checkbox"
                            className="row-checkbox"
                            checked={checked}
                            disabled={!cleanable}
                            onChange={() => toggleSelect(item.id)}
                            aria-label={t('windows.selectItem', { name: item.name })}
                          />
                          <button
                            type="button"
                            className="row-main"
                            onClick={() => setInspectedId(item.id)}
                            aria-pressed={active}
                          >
                            <span className="row-name">{item.name}</span>
                            <span className="row-sub">{rowSubtitle(item, t)}</span>
                          </button>
                          <TierBadge tier={item.tier} />
                          <span className="row-age">{formatAge(item.last_used ?? null, Date.now(), t)}</span>
                          <span className="row-size">{formatBytes(item.total_bytes)}</span>
                        </li>
                      );
                    })}
                  </ul>
                </section>
              );
            })
          )}
        </div>

        <aside className="inspector" aria-label={t('Inspector')}>
          {inspected ? <ItemInspector item={inspected} /> : <EmptyInspector />}
        </aside>
      </div>

      {selectedItems.length > 0 && (
        <div
          className="selection-bar"
          role="region"
          aria-label={t('windows.selectedCount', { count: selectedItems.length })}
        >
          <span>{t('windows.selectedCount', { count: selectedItems.length })}</span>
          <span className="selection-bytes">
            {formatBytes(selectedItems.reduce((sum, item) => sum + item.total_bytes, 0))}
          </span>
          <button type="button" className="link-button" onClick={clearSelection}>
            {t('windows.deselectAll')}
          </button>
          <span className="group-spacer" />
          <button
            type="button"
            className="primary-button"
            onClick={openSelectionClean}
            disabled={busy}
            title={t('windows.cleanSelected', {
              bytes: formatBytes(selectedItems.reduce((sum, item) => sum + item.total_bytes, 0)),
            })}
          >
            {t('windows.cleanSelected', {
              bytes: formatBytes(selectedItems.reduce((sum, item) => sum + item.total_bytes, 0)),
            })}
          </button>
        </div>
      )}
    </div>
  );
}
