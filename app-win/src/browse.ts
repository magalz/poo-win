// Pure Browse filtering, sorting and grouping, mirroring app/Sources/Poo/BrowseView.swift.

import {
  isCleanable,
  isReportOnly,
  itemStatus,
  TIER_ORDER,
  type BucketSummary,
  type Item,
  type ItemStatus,
  type Report,
  type Tier,
} from './model';

export type BrowseSort = 'size' | 'age' | 'tier' | 'name';
export type BrowseGrouping = 'bucket' | 'status' | 'none';

export interface BrowseFilterState {
  query: string;
  statuses: ItemStatus[];
  bucket: string | null;
  group: string | null;
  tier: Tier | 'all';
  sort: BrowseSort;
  grouping: BrowseGrouping;
}

export const DEFAULT_BROWSE_FILTER: BrowseFilterState = {
  query: '',
  statuses: [],
  bucket: null,
  group: null,
  tier: 'all',
  sort: 'size',
  grouping: 'bucket',
};

export interface ItemGroup {
  id: string;
  /** Group title: a rule group, bucket name, status label key, or "All items". */
  title: string;
  /** Localized data key for the subtitle, or null. */
  subtitle?: string | null;
  bucketId?: string;
  bucketColor?: string;
  status?: ItemStatus;
  items: Item[];
  /** Disjoint bytes, so nested items (inside worktrees) are not counted twice. */
  bytes: number;
  cleanableIds: string[];
}

/** Report-only items live in Overview elsewhere, not in the cleanable Browse list. */
export function filterItems(report: Report, filter: BrowseFilterState): Item[] {
  const buckets = new Map<string, BucketSummary>(report.buckets.map((b) => [b.id, b]));
  const q = filter.query.trim().toLowerCase();
  const statuses = new Set(filter.statuses);
  return report.items.filter((item) => {
    if (isReportOnly(item)) return false;
    if (filter.bucket) {
      if (item.bucket !== filter.bucket) return false;
    } else if (buckets.get(item.bucket)?.hidden === true) {
      return false;
    }
    if (filter.group !== null && item.group !== filter.group) return false;
    if (statuses.size > 0 && !statuses.has(itemStatus(item))) return false;
    if (filter.tier !== 'all' && item.tier !== filter.tier) return false;
    if (q && !item.name.toLowerCase().includes(q) && !item.path.toLowerCase().includes(q)) return false;
    return true;
  });
}

export function sortItems(items: Item[], sort: BrowseSort): Item[] {
  const out = items.slice();
  switch (sort) {
    case 'size':
      out.sort((a, b) => b.total_bytes - a.total_bytes || a.name.localeCompare(b.name));
      break;
    case 'age':
      out.sort((a, b) => {
        const at = a.last_used ?? Number.POSITIVE_INFINITY;
        const bt = b.last_used ?? Number.POSITIVE_INFINITY;
        return at - bt || b.total_bytes - a.total_bytes;
      });
      break;
    case 'tier':
      out.sort(
        (a, b) => TIER_ORDER[a.tier] - TIER_ORDER[b.tier] || b.total_bytes - a.total_bytes || a.name.localeCompare(b.name),
      );
      break;
    case 'name':
      out.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }));
      break;
  }
  return out;
}

export function groupItems(items: Item[], grouping: BrowseGrouping, buckets: BucketSummary[]): ItemGroup[] {
  const byBucket = new Map(buckets.map((b) => [b.id, b]));
  const make = (
    id: string,
    title: string,
    its: Item[],
    extra: Partial<ItemGroup> = {},
  ): ItemGroup => ({
    id,
    title,
    items: its,
    bytes: its.reduce((sum, i) => sum + i.bytes, 0),
    cleanableIds: its.filter((i) => itemStatus(i) === 'notInUse' && isCleanable(i)).map((i) => i.id),
    ...extra,
  });

  if (grouping === 'none') {
    return items.length === 0 ? [] : [make('all', 'All items', items)];
  }

  if (grouping === 'status') {
    const order: ItemStatus[] = ['notInUse', 'inUse', 'needsLook'];
    return order
      .map((status) => {
        const its = items.filter((i) => itemStatus(i) === status);
        if (its.length === 0) return null;
        return make(status, 'status', its, { status });
      })
      .filter((g): g is ItemGroup => g !== null);
  }

  const order: string[] = [];
  const acc = new Map<string, Item[]>();
  for (const item of items) {
    const key = `${item.bucket}/${item.group}`;
    let list = acc.get(key);
    if (!list) {
      list = [];
      acc.set(key, list);
      order.push(key);
    }
    list.push(item);
  }
  const groups = order.map((key) => {
    const its = acc.get(key) ?? [];
    const bucket = byBucket.get(its[0]?.bucket ?? '');
    return make(key, its[0]?.group ?? key, its, {
      subtitle: bucket?.name ?? null,
      bucketId: bucket?.id,
      bucketColor: bucket?.color,
      status: undefined,
    });
  });
  return groups.sort((a, b) => b.bytes - a.bytes);
}

export interface BrowseResult {
  items: Item[];
  groups: ItemGroup[];
  totalBytes: number;
}

export function browseItems(report: Report, filter: BrowseFilterState): BrowseResult {
  const items = sortItems(filterItems(report, filter), filter.sort);
  const groups = groupItems(items, filter.grouping, report.buckets);
  return { items, groups, totalBytes: items.reduce((sum, i) => sum + i.bytes, 0) };
}
