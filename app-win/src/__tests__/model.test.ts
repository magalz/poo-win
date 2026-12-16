import { describe, expect, it } from 'vitest';
import fixture from '../fixtures/report.json';
import {
  allowedItemsForMode,
  cleanIdsForMode,
  cleanModeFor,
  diskBreakdown,
  findItem,
  findPlan,
  isBigDownload,
  isCleanable,
  isReportOnly,
  itemStatus,
  largestItems,
  notInUseAreas,
  notInUseBytes,
  notInUseItems,
  parseCleanProgressLine,
  parseCleanResult,
  parsePlanResult,
  parseReport,
  parseScanProgressLine,
  planModes,
  reportBytesForStatus,
  tierStatus,
  visibleBuckets,
} from '../model';

const NOW = 1797424513;

describe('parseReport', () => {
  it('parses the report fixture and keeps additive fields', () => {
    const report = parseReport(fixture);
    expect(report.schema).toBe(2);
    expect(report.items).toHaveLength(9);
    expect(report.buckets.length).toBeGreaterThan(5);
    expect(report.plans.map((p) => p.id)).toEqual(['quick', 'stale', 'deep', 'emergency']);
    expect(report.projects).toHaveLength(3);
    expect(report.roots).toHaveLength(2);
    expect(report.detected).toEqual(['rust', 'node', 'swift']);
    expect(report.growth).toEqual({ day_bytes: 120000000, week_bytes: -420000000 });
    expect((fixture as Record<string, unknown>).unknown_additive_field).toEqual({ from_a_newer_cli: true });
    expect(report.buckets.find((b) => b.id === 'elsewhere')?.report_only).toBe(true);
  });

  it('defaults optional arrays and normalizes items', () => {
    const minimal = {
      schema: 2,
      disk: { total: 1000, free: 400 },
      items: [{ id: 'a', path: 'C:\\a', name: 'a', rule: 'r', bucket: 'b', group: 'g', bytes: 10, tier: 'cold', cost: 'rebuild', reasons: [], action: { kind: 'delete' } }],
      buckets: [],
      plans: [],
    };
    const report = parseReport(minimal);
    expect(report.projects).toEqual([]);
    expect(report.warnings).toEqual([]);
    expect(report.disk.used).toBe(600);
    const item = report.items[0];
    expect(item.total_bytes).toBe(10);
    expect(item.files).toBe(0);
    expect(item.tier).toBe('cold');
    expect(report.growth).toBeNull();
  });

  it('rejects values that are not reports', () => {
    expect(() => parseReport(null)).toThrow();
    expect(() => parseReport({})).toThrow();
    expect(() => parseReport({ schema: 2 })).toThrow();
    expect(() => parseReport({ schema: 2, disk: { total: 1, free: 1, used: 0 }, items: {}, buckets: [], plans: [] })).toThrow();
    expect(() => parseReport({ schema: '2', disk: {}, items: [], buckets: [], plans: [] })).toThrow();
  });

  it('tolerates the overview shape from scan --json without progress', () => {
    const overview = {
      disk: { total: 1000, free: 400, used: 600 },
      scanned_at: 123,
      scan_age_seconds: 4,
      total_bytes: 100,
      report_only_bytes: 0,
      growth: { day_bytes: 1 },
      buckets: [{ id: 'build', name: 'Build output', bytes: 100, count: 1, hidden: false, tiers: { cold: 100 }, groups: [] }],
      plans: [{ id: 'stale', name: 'Not in use', description: '', bytes: 100, count: 1 }],
      top_items: [
        {
          id: 'build:target:atlas-api',
          name: 'target',
          path: 'C:\Users\dev\Projects\atlas-api\target',
          bytes: 100,
          total_bytes: 100,
          tier: 'cold',
          cost: 'rebuild',
          bucket: 'build',
          group: 'Rust',
          reasons: ['built 2w ago'],
          rule: 'rust-target',
        },
      ],
      warnings: [],
      roots: ['C:\Users\dev\Projects'],
    };
    const report = parseReport(overview);
    expect(report.schema).toBe(0);
    expect(report.items).toHaveLength(1);
    expect(report.items[0].name).toBe('target');
    expect(report.buckets[0].id).toBe('build');
    expect(report.plans[0].id).toBe('stale');
    expect(report.projects).toEqual([]);
    expect(isCleanable(report.items[0])).toBe(false);
  });
});

describe('report helpers', () => {
  const report = parseReport(fixture);

  it('classifies tiers into the three plain-language states', () => {
    expect(tierStatus('junk')).toBe('notInUse');
    expect(tierStatus('cold')).toBe('notInUse');
    expect(tierStatus('idle')).toBe('notInUse');
    expect(tierStatus('warm')).toBe('inUse');
    expect(tierStatus('hot')).toBe('inUse');
    expect(tierStatus('review')).toBe('needsLook');
    expect(tierStatus('protected')).toBe('needsLook');
  });

  it('sums not-in-use bytes over visible buckets only', () => {
    expect(notInUseBytes(report)).toBe(11_720_000_000);
    expect(reportBytesForStatus(report, 'inUse')).toBe(4_100_000_000);
    expect(reportBytesForStatus(report, 'needsLook')).toBe(7_300_000_000);
    expect(visibleBuckets(report).map((b) => b.id)).not.toContain('ai');
    expect(visibleBuckets(report).map((b) => b.id)).toContain('elsewhere');
  });

  it('finds plans and items', () => {
    expect(findPlan(report, 'stale')?.count).toBe(5);
    expect(findPlan(report, 'missing')).toBeUndefined();
    expect(findItem(report, 'caches:cargo:registry')?.name).toBe('Rust cache');
    expect(findItem(report, null)).toBeUndefined();
    expect(findItem(report, 'nope')).toBeUndefined();
  });

  it('treats report-only items as never cleanable', () => {
    const photos = findItem(report, 'elsewhere:photos')!;
    expect(isReportOnly(photos)).toBe(true);
    expect(isCleanable(photos)).toBe(false);
    expect(itemStatus(photos)).toBe('needsLook');
    const logs = findItem(report, 'junk:logs')!;
    expect(isCleanable(logs)).toBe(true);
    expect(isBigDownload(findItem(report, 'xcode:runtime:ios-18.2')!)).toBe(true);
    expect(isBigDownload(logs)).toBe(false);
  });

  it('lists cleanable not-in-use items and areas, biggest first', () => {
    const items = notInUseItems(report);
    expect(items.map((i) => i.id)).toEqual([
      'build:target:atlas-api',
      'caches:cargo:registry',
      'build:next:orbit-web',
      'deps:node_modules:orbit-web',
      'junk:logs',
    ]);
    expect(items.reduce((sum, i) => sum + i.total_bytes, 0)).toBe(findPlan(report, 'stale')!.bytes);
    const areas = notInUseAreas(report);
    expect(areas).toHaveLength(5);
    expect(areas[0].bucket.id).toBe('build');
    expect(areas[0].group).toBe('Rust');
    expect(areas[0].reclaim).toBe(6_800_000_000);
    expect(areas[0].total).toBe(10_900_000_000);
    expect(areas[0].count).toBe(1);
    expect(areas.map((a) => a.group)).not.toContain('Runtimes');
  });

  it('excludes report-only items from the largest list', () => {
    const largest = largestItems(report, 3);
    expect(largest.map((i) => i.id)).toEqual([
      'build:target:atlas-api',
      'build:target:ledger-api',
      'xcode:runtime:ios-18.2',
    ]);
  });

  it('derives the clean mode needed from item risks', () => {
    expect(cleanModeFor([])).toBe('safe');
    expect(cleanModeFor(notInUseItems(report))).toBe('safe');
    expect(cleanModeFor([findItem(report, 'build:target:ledger-api')!])).toBe('in-use');
    expect(cleanModeFor([findItem(report, 'other:ledger-data')!])).toBe('dangerous');
    expect(
      cleanModeFor([findItem(report, 'other:ledger-data')!, findItem(report, 'build:target:ledger-api')!]),
    ).toBe('dangerous');
  });

  it('filters selectable items by the chosen clean mode and lists the available modes', () => {
    const warm = findItem(report, 'build:target:ledger-api')!;
    const danger = findItem(report, 'other:ledger-data')!;
    const safe = findItem(report, 'junk:logs')!;
    expect(allowedItemsForMode([safe, warm, danger], 'safe').map((i) => i.id)).toEqual(['junk:logs']);
    expect(allowedItemsForMode([safe, warm, danger], 'in-use').map((i) => i.id)).toEqual([
      'junk:logs',
      'build:target:ledger-api',
    ]);
    expect(cleanIdsForMode([safe, warm, danger], 'dangerous')).toEqual([
      'junk:logs',
      'build:target:ledger-api',
      'other:ledger-data',
    ]);
    expect(planModes('quick')).toEqual(['safe']);
    expect(planModes('deep')).toEqual(['safe', 'in-use']);
  });
});

describe('diskBreakdown', () => {
  const report = parseReport(fixture);

  it('splits the disk into five segments that add up to its capacity', () => {
    const b = diskBreakdown(report);
    expect(b.total).toBe(report.disk.total);
    expect(b.free).toBe(report.disk.free);
    expect(b.segments.map((s) => s.kind)).toEqual(['notInUse', 'inUse', 'checkKept', 'other', 'free']);
    expect(b.segments.reduce((sum, s) => sum + s.barBytes, 0)).toBe(report.disk.total);
    expect(b.tracked).toBe(11_720_000_000 + 4_100_000_000 + 7_300_000_000);
    expect(b.trackedExceedsUsed).toBe(false);
    expect(b.segments[0].bytes).toBe(11_720_000_000);
    expect(b.segments[3].bytes).toBe(report.disk.used - b.tracked);
  });

  it('clamps segments when Poo tracks more than the disk reports as used', () => {
    const small = parseReport({
      ...fixture,
      disk: { total: 1000, free: 500, used: 500 },
    });
    const b = diskBreakdown(small);
    expect(b.trackedExceedsUsed).toBe(true);
    expect(b.segments.reduce((sum, s) => sum + s.barBytes, 0)).toBe(1000);
    expect(b.segments[3].bytes).toBe(0);
  });
});

describe('progress line parsing', () => {
  it('parses scan progress events and ignores other lines', () => {
    const line = JSON.stringify({
      event: 'progress',
      progress: { phase: 'classifying', detail: 'C:\\proj', files: 120, bytes: 99, items: 3, elapsed_ms: 420 },
    });
    expect(parseScanProgressLine(line)).toEqual({
      phase: 'classifying',
      detail: 'C:\\proj',
      files: 120,
      bytes: 99,
      items: 3,
      elapsed_ms: 420,
    });
    expect(parseScanProgressLine('{"event":"clean-progress","done":1}')).toBeNull();
    expect(parseScanProgressLine('not json')).toBeNull();
    expect(parseScanProgressLine('{"event":"progress"}')).toBeNull();
  });

  it('parses clean progress events', () => {
    const line = JSON.stringify({
      event: 'clean-progress',
      done: 2,
      total: 5,
      freed_bytes: 1000,
      total_bytes: 5000,
      current: 'target',
      status: 'cleaning',
    });
    expect(parseCleanProgressLine(line)).toEqual({
      done: 2,
      total: 5,
      freed_bytes: 1000,
      total_bytes: 5000,
      current: 'target',
      status: 'cleaning',
    });
    expect(parseCleanProgressLine('{"event":"progress"}')).toBeNull();
    expect(parseCleanProgressLine('x')).toBeNull();
  });
});

describe('clean and plan contract edge shapes', () => {
  it('parses an empty clean result and keeps would-clean items out of failures', () => {
    expect(parseCleanResult({ freed_bytes: 0, results: [] })).toEqual(
      expect.objectContaining({ freed_bytes: 0, results: [], cancelled: false, dry_run: false }),
    );
    const dry = parseCleanResult({
      dry_run: true,
      freed_bytes: 100,
      cleaned: 1,
      skipped: 0,
      failed: 0,
      results: [{ id: 'a', path: 'C:\a', name: 'a', status: 'would-clean', bytes: 100 }],
    });
    expect(dry.dry_run).toBe(true);
    expect(dry.results?.[0].status).toBe('would-clean');
    expect(dry.failed).toBe(0);
    expect(parseCleanResult(null)).toEqual({});
  });

  it('normalizes plan preview results with missing optional fields', () => {
    const plan = parsePlanResult({
      plan: 'stale',
      name: 'Not in use',
      description: 'd',
      bytes: 10,
      count: 1,
      items: [{ id: 'a', path: 'C:\a', name: 'a', total_bytes: 10, tier: 'cold' }],
    });
    expect(plan.plan).toBe('stale');
    expect(plan.items).toHaveLength(1);
    expect(plan.items[0].name).toBe('a');
    expect(() => parsePlanResult('nope')).toThrow();
    const empty = parsePlanResult({ plan: 'stale', items: [] });
    expect(empty.count).toBe(0);
    expect(empty.items).toEqual([]);
  });
});

describe('fixture consistency', () => {
  it('has a scanned_at near NOW', () => {
    expect(NOW).toBe(fixture.scanned_at);
  });
});
