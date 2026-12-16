import { cleanPath } from './paths';
// TypeScript mirror of the poo JSON contract (src/model.rs, app/Sources/Poo/Model.swift).
// The CLI emits snake_case; unknown fields are ignored and additive fields stay optional.

export type Tier = 'junk' | 'cold' | 'idle' | 'warm' | 'hot' | 'review' | 'protected';
export type ItemStatus = 'notInUse' | 'inUse' | 'needsLook';
export type CleanMode = 'safe' | 'in-use' | 'dangerous';

export const TIERS: Tier[] = ['junk', 'cold', 'idle', 'warm', 'hot', 'review', 'protected'];
export const TIER_ORDER: Record<Tier, number> = {
  junk: 0,
  cold: 1,
  idle: 2,
  warm: 3,
  hot: 4,
  review: 5,
  protected: 6,
};
export const STATUS_TIERS: Record<ItemStatus, Tier[]> = {
  notInUse: ['junk', 'cold', 'idle'],
  inUse: ['warm', 'hot'],
  needsLook: ['review', 'protected'],
};
/** English source strings for tier labels, translated through the exported string catalog. */
export const TIER_LABEL_KEY: Record<Tier, string> = {
  junk: 'Junk',
  cold: 'Unused',
  idle: 'Idle',
  warm: 'In use',
  hot: 'Active now',
  review: 'Check first',
  protected: 'Kept',
};
export const TIER_EXPLANATION_KEY: Record<Tier, string> = {
  junk: 'Leftovers nothing needs. Nothing to rebuild.',
  cold: 'Unused for days, orphaned, or its work already landed. Safe to clean.',
  idle: 'Nothing is using it right now. Costs a rebuild if you come back.',
  warm: 'You are working with this. Poo leaves it alone unless you include items in use.',
  hot: 'A build or app is using this right now. Poo leaves it alone.',
  review: "Poo isn't sure about this one. Take a look before cleaning.",
  protected: 'Kept on purpose. Poo never cleans it on its own.',
};
export const STATUS_LABEL_KEY: Record<ItemStatus, string> = {
  notInUse: 'Not in use',
  inUse: 'In use',
  needsLook: 'Check first',
};
export const CLEAN_MODE_RANK: Record<CleanMode, number> = { safe: 0, 'in-use': 1, dangerous: 2 };

export interface DiskInfo {
  total: number;
  free: number;
  used: number;
}

export interface GroupSummary {
  name: string;
  bytes: number;
  count: number;
}

export interface BucketSummary {
  id: string;
  name: string;
  order: number;
  color: string;
  symbol: string;
  description: string;
  hidden: boolean;
  report_only?: boolean;
  bytes: number;
  count: number;
  tiers: Record<string, number>;
  groups: GroupSummary[];
}

export interface PlanSummary {
  id: string;
  name: string;
  description: string;
  bytes: number;
  count: number;
  target_bytes?: number;
}

export interface Project {
  path: string;
  name: string;
  kind: string;
  repo?: string | null;
  agent?: string | null;
  branch?: string | null;
  stacks: string[];
  last_activity?: number | null;
  artifact_bytes: number;
  item_count: number;
  policy: string;
  status: string;
  dirty?: boolean | null;
  merged?: boolean | null;
  recency_rank?: number | null;
  active?: string[];
}

export interface Risk {
  tag: string;
  level: string;
  message: string;
}

export interface ItemAction {
  kind: string;
  command?: string[] | null;
}

export interface Child {
  name: string;
  bytes: number;
}

export interface Item {
  id: string;
  path: string;
  name: string;
  rule: string;
  bucket: string;
  group: string;
  tags?: string[];
  bytes: number;
  total_bytes: number;
  frees?: number;
  files: number;
  last_used?: number | null;
  tier: Tier;
  cost: string;
  reasons: string[];
  rebuild?: string | null;
  project?: string | null;
  repo?: string | null;
  agent?: string | null;
  action: ItemAction;
  risks?: Risk[];
  safeguards?: string[];
  children?: Child[];
  meta?: Record<string, unknown>;
  report_only?: boolean;
  recommend?: string | null;
}

export interface Growth {
  day_bytes?: number | null;
  week_bytes?: number | null;
  [key: string]: unknown;
}

export interface Report {
  schema: number;
  version: string;
  scanned_at: number;
  duration_ms: number;
  disk: DiskInfo;
  roots: string[];
  total_bytes: number;
  buckets: BucketSummary[];
  plans: PlanSummary[];
  projects: Project[];
  items: Item[];
  warnings: string[];
  detected?: string[];
  rule_hits?: Record<string, [number, number]>;
  report_only_bytes?: number;
  growth?: Growth | null;
}

export interface ScanProgress {
  phase: string;
  detail: string;
  files: number;
  bytes: number;
  items: number;
  elapsed_ms: number;
}

export interface CleanProgressEvent {
  done: number;
  total: number;
  freed_bytes: number;
  total_bytes?: number | null;
  current?: string | null;
  status?: string | null;
}

export interface CleanItemResult {
  id: string;
  path: string;
  name: string;
  status: string;
  bytes: number;
  reason?: string | null;
  warnings?: string[];
  notes?: string[];
}

export interface CleanResult {
  dry_run?: boolean;
  freed_bytes?: number;
  cleaned?: number;
  skipped?: number;
  failed?: number;
  disk_free_after?: number;
  disk_free_before?: number;
  erasing_bytes?: number;
  results?: CleanItemResult[];
  snapshot_note?: string | null;
  cancelled?: boolean;
}

export interface PlanResult {
  plan: string;
  name: string;
  description: string;
  bytes: number;
  count: number;
  target_bytes?: number;
  items: Item[];
}

export interface HistoryEntry {
  at: number;
  bytes: number;
}

export interface HistoryList {
  history: HistoryEntry[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function num(value: unknown, fallback = 0): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

function str(value: unknown, fallback = ''): string {
  return typeof value === 'string' ? value : fallback;
}

function arr<T>(value: unknown): T[] {
  return Array.isArray(value) ? (value as T[]) : [];
}

function normalizeBucket(raw: unknown): BucketSummary {
  const b = isRecord(raw) ? raw : {};
  const tiers: Record<string, number> = {};
  if (isRecord(b.tiers)) {
    for (const [key, value] of Object.entries(b.tiers)) {
      if (typeof value === 'number') tiers[key] = value;
    }
  }
  return {
    ...(b as unknown as BucketSummary),
    id: str(b.id),
    name: str(b.name),
    order: num(b.order),
    color: str(b.color),
    symbol: str(b.symbol),
    description: str(b.description),
    hidden: b.hidden === true,
    report_only: b.report_only === true ? true : undefined,
    bytes: num(b.bytes),
    count: num(b.count),
    tiers,
    groups: arr<GroupSummary>(b.groups).map((g) => ({
      name: str(g?.name),
      bytes: num(g?.bytes),
      count: num(g?.count),
    })),
  };
}

function normalizeItem(raw: unknown): Item {
  const i = isRecord(raw) ? raw : {};
  const tier = (TIERS as string[]).includes(str(i.tier)) ? (i.tier as Tier) : 'review';
  return {
    ...(i as unknown as Item),
    ...(typeof i.project === 'string' ? { project: cleanPath(i.project) } : {}),
    ...(typeof i.repo === 'string' ? { repo: cleanPath(i.repo) } : {}),
    id: str(i.id),
    path: cleanPath(str(i.path)),
    name: str(i.name),
    rule: str(i.rule),
    bucket: str(i.bucket),
    group: str(i.group),
    bytes: num(i.bytes),
    total_bytes: num(i.total_bytes, num(i.bytes)),
    files: num(i.files),
    tier,
    cost: str(i.cost, 'none'),
    reasons: arr<string>(i.reasons).filter((r) => typeof r === 'string'),
    action: isRecord(i.action)
      ? { kind: str(i.action.kind, 'none'), command: Array.isArray(i.action.command) ? i.action.command : null }
      : { kind: 'none' },
    tags: arr<string>(i.tags),
    risks: arr<Risk>(i.risks),
    safeguards: arr<string>(i.safeguards),
    children: arr<Child>(i.children),
  };
}

function normalizePlan(raw: unknown): PlanSummary {
  const p = isRecord(raw) ? raw : {};
  return {
    id: str(p.id),
    name: str(p.name),
    description: str(p.description),
    bytes: num(p.bytes),
    count: num(p.count),
    target_bytes: typeof p.target_bytes === 'number' ? p.target_bytes : undefined,
  };
}

/**
 * Parses a report from the CLI or the cached `report.json`. Additive fields are kept, optional
 * arrays default to empty and a non-report value throws rather than rendering an empty report.
 * The overview shape (`poo scan --json` without `--progress`) has `top_items` instead of
 * `items` and no `schema`; it is accepted as a partial report whose compact items are not
 * cleanable, so a CLI that omits the full report still renders instead of failing.
 */
export function parseReport(value: unknown): Report {
  if (!isRecord(value)) throw new Error('The cached report is not a JSON object.');
  if ('schema' in value && typeof value.schema !== 'number') {
    throw new Error('The cached report has no schema version.');
  }
  if (!isRecord(value.disk)) throw new Error('The cached report has no disk information.');
  const hasItems = Array.isArray(value.items);
  const hasOverviewItems = !hasItems && Array.isArray(value.top_items);
  if (!hasItems && !hasOverviewItems) throw new Error('The cached report has no item list.');
  if (!Array.isArray(value.buckets)) throw new Error('The cached report has no buckets.');
  if (!Array.isArray(value.plans)) throw new Error('The cached report has no plans.');
  const disk = value.disk;
  return {
    schema: typeof value.schema === 'number' ? value.schema : 0,
    version: str(value.version),
    scanned_at: num(value.scanned_at),
    duration_ms: num(value.duration_ms),
    disk: {
      total: num(disk.total),
      free: num(disk.free),
      used: num(disk.used, Math.max(0, num(disk.total) - num(disk.free))),
    },
    roots: arr<string>(value.roots).filter((r) => typeof r === 'string'),
    total_bytes: num(value.total_bytes),
    buckets: arr<unknown>(value.buckets).map(normalizeBucket),
    plans: arr<unknown>(value.plans).map(normalizePlan),
    projects: arr<Project>(value.projects).filter(isRecord),
    items: arr<unknown>(hasItems ? value.items : value.top_items).map(normalizeItem),
    warnings: arr<string>(value.warnings).filter((w) => typeof w === 'string'),
    detected: arr<string>(value.detected),
    rule_hits: isRecord(value.rule_hits) ? (value.rule_hits as Record<string, [number, number]>) : undefined,
    report_only_bytes: typeof value.report_only_bytes === 'number' ? value.report_only_bytes : undefined,
    growth: isRecord(value.growth) ? (value.growth as Growth) : null,
  };
}

export function tierStatus(tier: Tier): ItemStatus {
  if (tier === 'junk' || tier === 'cold' || tier === 'idle') return 'notInUse';
  if (tier === 'warm' || tier === 'hot') return 'inUse';
  return 'needsLook';
}

export function itemStatus(item: Item): ItemStatus {
  return tierStatus(item.tier);
}

export function isReportOnly(item: Item): boolean {
  return item.report_only === true;
}

/** Report-only items are never cleanable, whatever action the CLI attached. */
export function isCleanable(item: Item): boolean {
  return item.action.kind !== 'none' && !isReportOnly(item);
}

export function isVirtual(item: Item): boolean {
  return item.path.includes('://');
}

export function isWorktree(item: Item): boolean {
  return item.action.kind === 'worktree-remove';
}

/** A heavy download Poo marks check first: only ever removed when the user picks it. */
export function isBigDownload(item: Item): boolean {
  return item.tier === 'review' && item.cost === 'redownload' && isCleanable(item);
}

export function freeable(item: Item): number {
  return item.frees ?? item.total_bytes;
}

export function freesDiffers(item: Item): boolean {
  if (item.frees === undefined) return false;
  const d = Math.abs(item.frees - item.total_bytes);
  return d >= 50_000_000 && d >= item.total_bytes * 0.1;
}

export function visibleBuckets(report: Report): BucketSummary[] {
  return report.buckets.filter((b) => !b.hidden && b.count > 0);
}

export function bucketBytesForStatus(bucket: BucketSummary, status: ItemStatus): number {
  return STATUS_TIERS[status].reduce((sum, tier) => sum + (bucket.tiers[tier] ?? 0), 0);
}

export function notInUseBytes(report: Report): number {
  return visibleBuckets(report).reduce((sum, b) => sum + bucketBytesForStatus(b, 'notInUse'), 0);
}

export function reportBytesForStatus(report: Report, status: ItemStatus): number {
  return visibleBuckets(report).reduce((sum, b) => sum + bucketBytesForStatus(b, status), 0);
}

export function findPlan(report: Report | null, id: string): PlanSummary | undefined {
  return report?.plans.find((p) => p.id === id);
}

export function findItem(report: Report | null, id: string | null): Item | undefined {
  if (!report || !id) return undefined;
  return report.items.find((i) => i.id === id);
}

/** Highest clean mode required by the items' risks (`safe` when none need more). */
export function cleanModeFor(items: Item[]): CleanMode {
  let mode: CleanMode = 'safe';
  for (const item of items) {
    for (const risk of item.risks ?? []) {
      const normalized = normalizeRiskLevel(risk.level);
      if (normalized && CLEAN_MODE_RANK[normalized] > CLEAN_MODE_RANK[mode]) mode = normalized;
    }
  }
  return mode;
}

export function normalizeRiskLevel(level: string): CleanMode | null {
  switch (level) {
    case 'safe':
    case 'standard':
      return 'safe';
    case 'in-use':
    case 'force':
      return 'in-use';
    case 'dangerous':
    case 'danger':
      return 'dangerous';
    default:
      return null;
  }
}

export function cleanModeFlag(mode: CleanMode): string | null {
  if (mode === 'in-use') return '--include-in-use';
  if (mode === 'dangerous') return '--dangerously-include-protected';
  return null;
}

/** The clean modes a user may pick, from safe up to the highest mode the items need. */
export function modesUpTo(mode: CleanMode): CleanMode[] {
  const all: CleanMode[] = ['safe', 'in-use', 'dangerous'];
  return all.filter((m) => CLEAN_MODE_RANK[m] <= CLEAN_MODE_RANK[mode]);
}

/** Plan ids the app may preview; deep and emergency can include items in use. */
export function planModes(planId: string): CleanMode[] {
  if (planId === 'deep' || planId === 'emergency') return modesUpTo('in-use');
  return ['safe'];
}

/** Items whose risks are all accepted by `mode`; the rest stay skipped in this mode. */
export function allowedItemsForMode(items: Item[], mode: CleanMode): Item[] {
  return items.filter((item) =>
    (item.risks ?? []).every((risk) => {
      const needed = normalizeRiskLevel(risk.level);
      return needed === null || CLEAN_MODE_RANK[needed] <= CLEAN_MODE_RANK[mode];
    }),
  );
}

export function cleanIdsForMode(items: Item[], mode: CleanMode): string[] {
  return allowedItemsForMode(items, mode).map((item) => item.id);
}

export type DiskSegmentKind = 'notInUse' | 'inUse' | 'checkKept' | 'other' | 'free';

export interface DiskSegment {
  kind: DiskSegmentKind;
  labelKey: string;
  helpKey: string;
  bytes: number;
  barBytes: number;
}

export interface DiskBreakdown {
  total: number;
  used: number;
  free: number;
  tracked: number;
  trackedExceedsUsed: boolean;
  segments: DiskSegment[];
}

/** The whole disk in five parts that add up to its capacity, mirroring DiskBreakdown.swift. */
export function diskBreakdown(report: Report): DiskBreakdown {
  const notInUse = reportBytesForStatus(report, 'notInUse');
  const inUse = reportBytesForStatus(report, 'inUse');
  const checkKept = reportBytesForStatus(report, 'needsLook');
  const tracked = notInUse + inUse + checkKept;
  const total = report.disk.total;
  const used = Math.min(report.disk.used, total);
  const other = used > tracked ? used - tracked : 0;
  const free = report.disk.free;
  const trackedExceedsUsed = tracked > used;

  let left = total;
  const take = (b: number) => {
    const t = Math.min(b, left);
    left -= t;
    return t;
  };
  const bNot = take(notInUse);
  const bIn = take(inUse);
  const bCheck = take(checkKept);
  const bOther = take(other);
  const bFree = left;

  return {
    total,
    used,
    free,
    tracked,
    trackedExceedsUsed,
    segments: [
      {
        kind: 'notInUse',
        labelKey: 'Not in use',
        helpKey: 'windows.segmentNotInUseHelp',
        bytes: notInUse,
        barBytes: bNot,
      },
      {
        kind: 'inUse',
        labelKey: 'In use',
        helpKey: 'windows.segmentInUseHelp',
        bytes: inUse,
        barBytes: bIn,
      },
      {
        kind: 'checkKept',
        labelKey: 'Check first & kept',
        helpKey: 'windows.segmentCheckKeptHelp',
        bytes: checkKept,
        barBytes: bCheck,
      },
      {
        kind: 'other',
        labelKey: 'Other files',
        helpKey: 'windows.segmentOtherHelp',
        bytes: other,
        barBytes: bOther,
      },
      {
        kind: 'free',
        labelKey: 'Free',
        helpKey: 'windows.segmentFreeHelp',
        bytes: free,
        barBytes: bFree,
      },
    ],
  };
}

export interface AreaSummary {
  bucket: BucketSummary;
  group: string;
  reclaim: number;
  total: number;
  count: number;
}

/** Areas with something not in use, biggest first (Overview). */
export function notInUseAreas(report: Report, limit = 8): AreaSummary[] {
  const visible = new Set(visibleBuckets(report).map((b) => b.id));
  const byId = new Map(report.buckets.map((b) => [b.id, b]));
  const areas = new Map<string, AreaSummary>();
  for (const item of report.items) {
    if (!visible.has(item.bucket)) continue;
    const bucket = byId.get(item.bucket);
    if (!bucket) continue;
    const key = `${item.bucket}/${item.group}`;
    let area = areas.get(key);
    if (!area) {
      area = { bucket, group: item.group, reclaim: 0, total: 0, count: 0 };
      areas.set(key, area);
    }
    area.total += item.bytes;
    if (itemStatus(item) === 'notInUse') {
      area.reclaim += item.bytes;
      area.count += 1;
    }
  }
  return [...areas.values()]
    .filter((a) => a.reclaim > 0)
    .sort((a, b) => b.reclaim - a.reclaim || a.group.localeCompare(b.group))
    .slice(0, limit);
}

/** Cleanable items nothing is using, biggest first. */
export function notInUseItems(report: Report): Item[] {
  return report.items
    .filter((i) => itemStatus(i) === 'notInUse' && isCleanable(i))
    .sort((a, b) => b.total_bytes - a.total_bytes);
}

/** The biggest items Poo can act on, for the overview. */
export function largestItems(report: Report, limit = 12): Item[] {
  return report.items
    .filter((i) => !isReportOnly(i))
    .slice()
    .sort((a, b) => b.total_bytes - a.total_bytes)
    .slice(0, limit);
}

/** Reads `event: "progress"` JSON lines from `poo scan --progress` stderr. */
export function parseScanProgressLine(line: string): ScanProgress | null {
  try {
    const value: unknown = JSON.parse(line);
    if (!isRecord(value) || value.event !== 'progress' || !isRecord(value.progress)) return null;
    const p = value.progress;
    return {
      phase: str(p.phase),
      detail: str(p.detail),
      files: num(p.files),
      bytes: num(p.bytes),
      items: num(p.items),
      elapsed_ms: num(p.elapsed_ms),
    };
  } catch {
    return null;
  }
}

/** Reads `event: "clean-progress"` JSON lines from `poo clean --progress` stderr. */
export function parseCleanProgressLine(line: string): CleanProgressEvent | null {
  try {
    const value: unknown = JSON.parse(line);
    if (!isRecord(value) || value.event !== 'clean-progress') return null;
    return {
      done: num(value.done),
      total: num(value.total),
      freed_bytes: num(value.freed_bytes),
      total_bytes: typeof value.total_bytes === 'number' ? value.total_bytes : null,
      current: typeof value.current === 'string' ? value.current : null,
      status: typeof value.status === 'string' ? value.status : null,
    };
  } catch {
    return null;
  }
}

function optNum(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

/** Tolerates the minimal `{ freed_bytes: 0, results: [] }` shape and missing optional fields. */
export function parseCleanResult(value: unknown): CleanResult {
  if (!isRecord(value)) return {};
  const rawResults = Array.isArray(value.results) ? value.results : [];
  const results: CleanItemResult[] = rawResults.filter(isRecord).map((raw) => ({
    id: str(raw.id),
    path: cleanPath(str(raw.path)),
    name: str(raw.name),
    status: str(raw.status),
    bytes: num(raw.bytes),
    reason: typeof raw.reason === 'string' ? raw.reason : null,
    warnings: arr<string>(raw.warnings).filter((w) => typeof w === 'string'),
    notes: arr<string>(raw.notes).filter((n) => typeof n === 'string'),
  }));
  return {
    ...(value as unknown as CleanResult),
    dry_run: value.dry_run === true,
    freed_bytes: num(value.freed_bytes),
    cleaned: optNum(value.cleaned),
    skipped: optNum(value.skipped),
    failed: optNum(value.failed),
    results,
    cancelled: value.cancelled === true,
    snapshot_note: typeof value.snapshot_note === 'string' ? value.snapshot_note : null,
  };
}

/** Normalizes a `poo plan <id> --json` preview result. */
export function parsePlanResult(value: unknown): PlanResult {
  if (!isRecord(value)) throw new Error('The plan preview is not a JSON object.');
  const items = arr<unknown>(value.items).map(normalizeItem);
  return {
    plan: str(value.plan),
    name: str(value.name),
    description: str(value.description),
    bytes: num(value.bytes, items.reduce((sum, item) => sum + item.total_bytes, 0)),
    count: typeof value.count === 'number' && Number.isFinite(value.count) ? value.count : items.length,
    target_bytes: typeof value.target_bytes === 'number' ? value.target_bytes : undefined,
    items,
  };
}
