import { describe, expect, it } from 'vitest';
import fixture from '../fixtures/report.json';
import { browseItems, DEFAULT_BROWSE_FILTER, filterItems, groupItems, sortItems, type BrowseFilterState } from '../browse';
import { parseReport } from '../model';

const report = parseReport(fixture);
const filter = (patch: Partial<BrowseFilterState> = {}): BrowseFilterState => ({ ...DEFAULT_BROWSE_FILTER, ...patch });

describe('filterItems', () => {
  it('excludes report-only items and hidden buckets by default', () => {
    const items = filterItems(report, filter());
    expect(items.map((i) => i.id)).not.toContain('elsewhere:photos');
    expect(items).toHaveLength(8);
  });

  it('searches names and paths case-insensitively', () => {
    expect(filterItems(report, filter({ query: 'CARGO' })).map((i) => i.name)).toEqual(['Rust cache']);
    expect(filterItems(report, filter({ query: 'appdata\\local' })).map((i) => i.name)).toEqual([
      'Rust cache',
      'logs',
      'iOS 18.2 runtime',
    ]);
    expect(filterItems(report, filter({ query: 'no-such-thing' }))).toEqual([]);
  });

  it('filters by status, bucket, group and tier', () => {
    expect(filterItems(report, filter({ statuses: ['notInUse'] })).map((i) => i.id)).toEqual([
      'build:target:atlas-api',
      'build:next:orbit-web',
      'caches:cargo:registry',
      'deps:node_modules:orbit-web',
      'junk:logs',
    ]);
    expect(filterItems(report, filter({ statuses: ['inUse'] })).map((i) => i.id)).toEqual(['build:target:ledger-api']);
    expect(filterItems(report, filter({ statuses: ['notInUse', 'inUse'] }))).toHaveLength(6);
    expect(filterItems(report, filter({ bucket: 'build' })).map((i) => i.id)).toEqual([
      'build:target:atlas-api',
      'build:next:orbit-web',
      'build:target:ledger-api',
    ]);
    expect(filterItems(report, filter({ group: 'Rust' })).map((i) => i.id)).toEqual([
      'build:target:atlas-api',
      'build:target:ledger-api',
      'caches:cargo:registry',
    ]);
    expect(filterItems(report, filter({ tier: 'warm' })).map((i) => i.id)).toEqual(['build:target:ledger-api']);
  });
});

describe('sortItems', () => {
  const items = filterItems(report, filter());

  it('sorts by size, largest first', () => {
    expect(sortItems(items, 'size').map((i) => i.total_bytes)).toEqual([
      6_800_000_000, 4_100_000_000, 3_100_000_000, 2_200_000_000, 1_200_000_000, 1_100_000_000, 800_000_000, 420_000_000,
    ]);
  });

  it('sorts by age, least recently used first', () => {
    expect(sortItems(items, 'age').map((i) => i.id)).toEqual([
      'other:ledger-data',
      'xcode:runtime:ios-18.2',
      'build:target:atlas-api',
      'deps:node_modules:orbit-web',
      'caches:cargo:registry',
      'build:next:orbit-web',
      'junk:logs',
      'build:target:ledger-api',
    ]);
  });

  it('sorts by tier then size', () => {
    expect(sortItems(items, 'tier').map((i) => i.tier)).toEqual([
      'junk',
      'cold',
      'cold',
      'idle',
      'idle',
      'warm',
      'review',
      'protected',
    ]);
  });

  it('sorts by name with numeric ordering', () => {
    const names = sortItems(items, 'name').map((i) => i.name);
    expect(names).toEqual([...names].sort((a, b) => a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' })));
    expect(names.indexOf('.next')).toBe(0);
  });

  it('does not mutate the input', () => {
    const copy = items.slice();
    sortItems(items, 'name');
    expect(items).toEqual(copy);
  });
});

describe('groupItems', () => {
  const items = sortItems(filterItems(report, filter()), 'size');

  it('groups by bucket and rule group, biggest first', () => {
    const groups = groupItems(items, 'bucket', report.buckets);
    expect(groups.map((g) => `${g.bucketId}/${g.title}`)).toEqual([
      'build/Rust',
      'xcode/Runtimes',
      'caches/Rust',
      'build/Next.js',
      'deps/Node',
      'other/Data',
      'junk/Logs',
    ]);
    const rust = groups[0];
    expect(rust.subtitle).toBe('Build output');
    expect(rust.bytes).toBe(10_900_000_000);
    expect(rust.cleanableIds).toEqual(['build:target:atlas-api']);
  });

  it('groups by status in order and counts only not-in-use cleanable ids', () => {
    const groups = groupItems(items, 'status', report.buckets);
    expect(groups.map((g) => g.status)).toEqual(['notInUse', 'inUse', 'needsLook']);
    expect(groups[0].items).toHaveLength(5);
    expect(groups[0].cleanableIds).toHaveLength(5);
    expect(groups[1].cleanableIds).toEqual([]);
    expect(groups[2].cleanableIds).toEqual([]);
  });

  it('returns one flat group for none', () => {
    const groups = groupItems(items, 'none', report.buckets);
    expect(groups).toHaveLength(1);
    expect(groups[0].title).toBe('All items');
    expect(groups[0].items).toHaveLength(items.length);
    expect(groupItems([], 'none', report.buckets)).toEqual([]);
  });
});

describe('browseItems', () => {
  it('combines filtering, sorting and grouping', () => {
    const result = browseItems(report, filter({ statuses: ['notInUse'], grouping: 'status', sort: 'name' }));
    expect(result.items).toHaveLength(5);
    expect(result.groups).toHaveLength(1);
    expect(result.groups[0].status).toBe('notInUse');
    expect(result.totalBytes).toBe(11_720_000_000);
  });
});
