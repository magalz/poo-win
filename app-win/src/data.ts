import { cleanPath, cleanPathOpt } from './paths';
// Types and defensive parsers for the additional CLI JSON shapes surfaced by the Tauri
// commands (projects, worktrees, backups, history, settings, schedules, hooks, integrations).

export function outputJson(out: { parsed?: unknown; stdout?: string }): unknown {
  if (out.parsed !== undefined && out.parsed !== null) return out.parsed;
  return JSON.parse(out.stdout ?? 'null');
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function str(value: unknown, fallback = ''): string {
  return typeof value === 'string' ? value : fallback;
}

export function optStr(value: unknown): string | null {
  return typeof value === 'string' ? value : null;
}

export function num(value: unknown, fallback = 0): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

export function optNum(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

export function bool(value: unknown, fallback = false): boolean {
  return typeof value === 'boolean' ? value : fallback;
}

export function list<T = unknown>(value: unknown): T[] {
  return Array.isArray(value) ? (value as T[]) : [];
}

export interface ProjectRecord {
  path: string;
  name: string;
  kind: string;
  repo: string | null;
  agent: string | null;
  branch: string | null;
  stacks: string[];
  last_activity: number | null;
  artifact_bytes: number;
  item_count: number;
  policy: string;
  status: string;
  dirty: boolean | null;
  merged: boolean | null;
}

export function parseProjects(value: unknown): ProjectRecord[] {
  const rows = isRecord(value) ? list(value.projects) : list(value);
  return rows.filter(isRecord).map((p) => ({
    path: cleanPath(str(p.path)),
    name: str(p.name, str(p.path)),
    kind: str(p.kind, 'folder'),
    repo: cleanPathOpt(optStr(p.repo)),
    agent: optStr(p.agent),
    branch: optStr(p.branch),
    stacks: list<string>(p.stacks).filter((s) => typeof s === 'string'),
    last_activity: optNum(p.last_activity),
    artifact_bytes: num(p.artifact_bytes),
    item_count: num(p.item_count),
    policy: str(p.policy, 'auto'),
    status: str(p.status, 'idle'),
    dirty: typeof p.dirty === 'boolean' ? p.dirty : null,
    merged: typeof p.merged === 'boolean' ? p.merged : null,
  }));
}

export interface WorktreeCheckout {
  path: string;
  kind: string;
  branch: string | null;
  agent: string | null;
  last_activity: number | null;
  status: string;
  policy: string;
  build_bytes: number;
  dirty: boolean | null;
  merged: boolean | null;
  item: { id: string; tier: string; total_bytes: number; reasons: string[] } | null;
}

export interface WorktreeRepo {
  repo: string;
  checkouts: number;
  build_bytes: number;
  worktrees: WorktreeCheckout[];
}

export function parseWorktrees(value: unknown): WorktreeRepo[] {
  const repos = isRecord(value) ? list(value.repos) : [];
  return repos.filter(isRecord).map((r) => ({
    repo: cleanPath(str(r.repo)),
    checkouts: num(r.checkouts),
    build_bytes: num(r.build_bytes),
    worktrees: list(r.worktrees)
      .filter(isRecord)
      .map((w) => {
        const item = isRecord(w.item) ? w.item : null;
        return {
          path: cleanPath(str(w.path)),
          kind: str(w.kind, 'worktree'),
          branch: optStr(w.branch),
          agent: optStr(w.agent),
          last_activity: optNum(w.last_activity),
          status: str(w.status, ''),
          policy: str(w.policy, 'auto'),
          build_bytes: num(w.build_bytes),
          dirty: typeof w.dirty === 'boolean' ? w.dirty : null,
          merged: typeof w.merged === 'boolean' ? w.merged : null,
          item: item
            ? {
                id: str(item.id),
                tier: str(item.tier),
                total_bytes: num(item.total_bytes),
                reasons: list<string>(item.reasons).filter((x) => typeof x === 'string'),
              }
            : null,
        };
      }),
  }));
}

export interface RootsInfo {
  roots: string[];
  detected: boolean;
  worktree_homes: Array<{ path: string; agent: string }>;
}

export function parseRoots(value: unknown): RootsInfo {
  const rec = isRecord(value) ? value : {};
  return {
    roots: list<string>(rec.roots).filter((r) => typeof r === 'string').map(cleanPath),
    detected: bool(rec.detected),
    worktree_homes: list(rec.worktree_homes)
      .filter(isRecord)
      .map((h) => ({ path: cleanPath(str(h.path)), agent: str(h.agent) })),
  };
}

export interface BackupRecord {
  id: string;
  at: number;
  kind: string;
  label: string | null;
  source: string | null;
  item: string | null;
  path: string | null;
  repo: string | null;
  ref: string | null;
  files: number;
  bytes: number;
  exists: boolean;
}

export interface BackupList {
  backups: BackupRecord[];
  total_bytes: number;
  dir: string | null;
  budget_bytes: number | null;
  auto_prune_days: number | null;
}

export function parseBackups(value: unknown): BackupList {
  const rec = isRecord(value) ? value : {};
  return {
    backups: list(rec.backups)
      .filter(isRecord)
      .map((b) => ({
        id: str(b.id),
        at: num(b.at),
        kind: str(b.kind, 'files'),
        label: optStr(b.label),
        source: optStr(b.source),
        item: optStr(b.item),
        path: cleanPathOpt(optStr(b.path)),
        repo: cleanPathOpt(optStr(b.repo)),
        ref: optStr(b.ref),
        files: num(b.files),
        bytes: num(b.bytes),
        exists: bool(b.exists, true),
      })),
    total_bytes: num(rec.total_bytes),
    dir: cleanPathOpt(optStr(rec.dir)),
    budget_bytes: optNum(rec.budget_bytes),
    auto_prune_days: optNum(rec.auto_prune_days),
  };
}

export interface HistoryEntry {
  at: number;
  bytes: number;
  actor: string | null;
  path: string | null;
  rule: string | null;
  tier: string | null;
  status: string | null;
}

export function parseHistory(value: unknown): HistoryEntry[] {
  const rows = isRecord(value) ? list(value.history) : [];
  return rows.filter(isRecord).map((h) => ({
    at: num(h.at),
    bytes: num(h.bytes),
    actor: optStr(h.actor),
    path: cleanPathOpt(optStr(h.path)),
    rule: optStr(h.rule),
    tier: optStr(h.tier),
    status: optStr(h.status),
  }));
}

export interface RebuiltEntry {
  path: string;
  rule: string;
  bucket: string;
  actor: string;
  tier: string;
  cleaned_at: number;
  back_after_secs: number;
  bytes_now: number;
  project: string | null;
}

export function parseRebuilt(value: unknown): RebuiltEntry[] {
  const rows = isRecord(value) ? list(value.rebuilt) : [];
  return rows.filter(isRecord).map((r) => ({
    path: cleanPath(str(r.path)),
    rule: str(r.rule),
    bucket: str(r.bucket),
    actor: str(r.actor),
    tier: str(r.tier),
    cleaned_at: num(r.cleaned_at),
    back_after_secs: num(r.back_after_secs),
    bytes_now: num(r.bytes_now),
    project: cleanPathOpt(optStr(r.project)),
  }));
}

export interface ScheduleSpec {
  id: string;
  plan: string;
  every: string;
  at: string | null;
  when_free_below: string | null;
  target_free: string | null;
  max_bytes: string | null;
  enabled: boolean;
  notify: boolean;
}

export interface ScheduleRun {
  at: number;
  status: string;
  freed_bytes: number;
  cleaned: number;
  skipped: number;
  failed: number;
  message: string;
}

export interface ScheduleEntry {
  schedule: ScheduleSpec;
  last_run: ScheduleRun | null;
  next_run: number | null;
}

export interface ScheduleList {
  schedules: ScheduleEntry[];
  agent_installed: boolean;
  agent_loaded: boolean;
  last_tick: number | null;
}

export function parseSchedules(value: unknown): ScheduleList {
  const rec = isRecord(value) ? value : {};
  return {
    schedules: list(rec.schedules)
      .filter(isRecord)
      .map((e) => {
        const s = isRecord(e.schedule) ? e.schedule : {};
        const last = isRecord(e.last_run) ? e.last_run : null;
        return {
          schedule: {
            id: str(s.id),
            plan: str(s.plan),
            every: str(s.every),
            at: optStr(s.at),
            when_free_below: optStr(s.when_free_below),
            target_free: optStr(s.target_free),
            max_bytes: optStr(s.max_bytes),
            enabled: bool(s.enabled, true),
            notify: bool(s.notify, true),
          },
          last_run: last
            ? {
                at: num(last.at),
                status: str(last.status),
                freed_bytes: num(last.freed_bytes),
                cleaned: num(last.cleaned),
                skipped: num(last.skipped),
                failed: num(last.failed),
                message: str(last.message),
              }
            : null,
          next_run: optNum(e.next_run),
        };
      }),
    agent_installed: bool(rec.agent_installed),
    agent_loaded: bool(rec.agent_loaded),
    last_tick: optNum(rec.last_tick),
  };
}

export interface SchedulePreset {
  id: string;
  description: string;
}

export function parseSchedulePresets(value: unknown): SchedulePreset[] {
  const rows = isRecord(value) ? list(value.presets) : [];
  return rows.filter(isRecord).map((p) => ({ id: str(p.id), description: str(p.description) }));
}

export interface HookTarget {
  id: string;
  name: string;
  detected: boolean;
  installed: boolean;
  file: string;
}

export interface HooksStatus {
  targets: HookTarget[];
  on_agent_done: string;
  remove_landed_worktrees: boolean;
}

export function parseHooks(value: unknown): HooksStatus {
  const rec = isRecord(value) ? value : {};
  return {
    targets: list(rec.targets)
      .filter(isRecord)
      .map((t) => ({
        id: str(t.id),
        name: str(t.name, str(t.id)),
        detected: bool(t.detected, true),
        installed: bool(t.installed),
        file: str(t.file),
      })),
    on_agent_done: str(rec.on_agent_done, 'landed'),
    remove_landed_worktrees: bool(rec.remove_landed_worktrees),
  };
}

export interface IntegrationTarget {
  id: string;
  name: string;
  detected: boolean;
  skill_installed: boolean;
  skill_current: boolean;
  mcp_registered: boolean;
}

export interface IntegrationStatus {
  targets: IntegrationTarget[];
  version: number | null;
}

export function parseIntegrations(value: unknown): IntegrationStatus {
  const rec = isRecord(value) ? value : {};
  return {
    targets: list(rec.targets)
      .filter(isRecord)
      .map((t) => ({
        id: str(t.id),
        name: str(t.name, str(t.id)),
        detected: bool(t.detected),
        skill_installed: bool(t.skill_installed),
        skill_current: bool(t.skill_current),
        mcp_registered: bool(t.mcp_registered),
      })),
    version: optNum(rec.version),
  };
}

export interface RuleRecord {
  id: string;
  name: string;
  bucket: string;
  enabled: boolean;
  description: string;
  tags: string[];
}

export function parseRules(value: unknown): RuleRecord[] {
  const rows = isRecord(value) ? list(value.rules) : [];
  return rows.filter(isRecord).map((r) => ({
    id: str(r.id),
    name: str(r.name, str(r.id)),
    bucket: str(r.bucket),
    enabled: bool(r.enabled, true),
    description: str(r.description),
    tags: list<string>(r.tags).filter((t) => typeof t === 'string'),
  }));
}

export interface SafetyConfig {
  auto_max_tier: string;
  keep: string[];
  check_first: string[];
  disposable: string[];
}

export interface ScanConfig {
  pace: string;
  hot_minutes: number;
  warm_days: number;
  idle_days: number;
  keep_recent_checkouts: number;
  idle_hours: number;
  landed_idle_hours: number;
  worktree_idle_hours: number;
  pr_lookup: boolean;
}

export interface BackupConfig {
  config_files: boolean;
  ignored_data: boolean;
  max_file_bytes: number;
  max_total_bytes: number;
  stash_dirty: boolean;
  rescue_branches: boolean;
  use_trash: boolean;
  auto_prune_days: number;
  auto_prune_git: boolean;
  max_backup_bytes: number;
}

export interface AppConfig {
  roots: string[];
  safety: SafetyConfig;
  scan: ScanConfig;
  backup: BackupConfig;
  agents: { auto_clean_max_tier: string };
  hooks: { on_agent_done: string; remove_landed_worktrees: boolean; notify: boolean };
  updates: { check: boolean; auto: boolean };
  telemetry: { enabled: boolean };
  hints: { enabled: boolean };
  setup: { completed_at: number | null; by: string | null; notes: string | null };
  projects: Record<string, { policy: string | null; note: string | null }>;
}

export function parseConfig(value: unknown): AppConfig {
  const rec = isRecord(value) ? value : {};
  const safety = isRecord(rec.safety) ? rec.safety : {};
  const scan = isRecord(rec.scan) ? rec.scan : {};
  const backup = isRecord(rec.backup) ? rec.backup : {};
  const agents = isRecord(rec.agents) ? rec.agents : {};
  const hooks = isRecord(rec.hooks) ? rec.hooks : {};
  const updates = isRecord(rec.updates) ? rec.updates : {};
  const telemetry = isRecord(rec.telemetry) ? rec.telemetry : {};
  const hints = isRecord(rec.hints) ? rec.hints : {};
  const setup = isRecord(rec.setup) ? rec.setup : {};
  const projects: AppConfig['projects'] = {};
  if (isRecord(rec.projects)) {
    for (const [path, p] of Object.entries(rec.projects)) {
      if (!isRecord(p)) continue;
      projects[path] = { policy: optStr(p.policy), note: optStr(p.note) };
    }
  }
  return {
    roots: list<string>(rec.roots).filter((r) => typeof r === 'string').map(cleanPath),
    safety: {
      auto_max_tier: str(safety.auto_max_tier, 'idle'),
      keep: list<string>(safety.keep).filter((x) => typeof x === 'string'),
      check_first: list<string>(safety.check_first).filter((x) => typeof x === 'string'),
      disposable: list<string>(safety.disposable).filter((x) => typeof x === 'string'),
    },
    scan: {
      pace: str(scan.pace, 'default'),
      hot_minutes: num(scan.hot_minutes, 60),
      warm_days: num(scan.warm_days, 7),
      idle_days: num(scan.idle_days, 3),
      keep_recent_checkouts: num(scan.keep_recent_checkouts, 2),
      idle_hours: num(scan.idle_hours, 6),
      landed_idle_hours: num(scan.landed_idle_hours, 1),
      worktree_idle_hours: num(scan.worktree_idle_hours, 4),
      pr_lookup: bool(scan.pr_lookup, true),
    },
    backup: {
      config_files: bool(backup.config_files, true),
      ignored_data: bool(backup.ignored_data),
      max_file_bytes: num(backup.max_file_bytes, 1_000_000),
      max_total_bytes: num(backup.max_total_bytes, 50_000_000),
      stash_dirty: bool(backup.stash_dirty, true),
      rescue_branches: bool(backup.rescue_branches, true),
      use_trash: bool(backup.use_trash),
      auto_prune_days: num(backup.auto_prune_days, 90),
      auto_prune_git: bool(backup.auto_prune_git),
      max_backup_bytes: num(backup.max_backup_bytes, 2_000_000_000),
    },
    agents: { auto_clean_max_tier: str(agents.auto_clean_max_tier, 'cold') },
    hooks: {
      on_agent_done: str(hooks.on_agent_done, 'landed'),
      remove_landed_worktrees: bool(hooks.remove_landed_worktrees),
      notify: bool(hooks.notify, true),
    },
    updates: { check: bool(updates.check, true), auto: bool(updates.auto, true) },
    telemetry: { enabled: bool(telemetry.enabled) },
    hints: { enabled: bool(hints.enabled) },
    setup: {
      completed_at: optNum(setup.completed_at),
      by: optStr(setup.by),
      notes: optStr(setup.notes),
    },
    projects,
  };
}

export interface UpdateCheck {
  update_available: boolean;
  latest: string;
  current: string;
  managed_by: string | null;
}

export function parseUpdateCheck(value: unknown): UpdateCheck | null {
  if (!isRecord(value)) return null;
  return {
    update_available: bool(value.update_available),
    latest: str(value.latest),
    current: str(value.current),
    managed_by: optStr(value.managed_by),
  };
}

export interface LoginItemStatus {
  state?: 'enabled' | 'disabled';
  enabled: boolean;
  command: string | null;
}

export function parseLoginItem(value: unknown): LoginItemStatus {
  const rec = isRecord(value) ? value : {};
  const enabled = bool(rec.enabled);
  const state =
    rec.state === 'enabled' || rec.state === 'disabled'
      ? rec.state
      : enabled
        ? 'enabled'
        : 'disabled';
  return { state, enabled, command: optStr(rec.command) };
}

export const POLICY_VALUES = ['auto', 'active', 'stale', 'protected'] as const;
export type PolicyValue = (typeof POLICY_VALUES)[number];

export const SCHEDULE_PRESETS = ['nightly', 'quick', 'guard', 'weekly'] as const;
export type SchedulePresetValue = (typeof SCHEDULE_PRESETS)[number];

export const HOOK_AGENTS = ['claude', 'codex', 'antigravity', 'all'] as const;
export type HookAgentValue = (typeof HOOK_AGENTS)[number];

export const INTEGRATION_AGENTS = [
  'claude',
  'codex',
  'antigravity',
  'cursor',
  'opencode',
  'gemini',
  'windsurf',
  'claude-desktop',
  'agents',
  'all',
] as const;
export type IntegrationAgentValue = (typeof INTEGRATION_AGENTS)[number];

export type SafetyListValue = 'keep' | 'check_first' | 'disposable';

export type SettingKeyValue =
  | 'safety.auto_max_tier'
  | 'agents.auto_clean_max_tier'
  | 'scan.pace'
  | 'scan.hot_minutes'
  | 'scan.warm_days'
  | 'scan.idle_days'
  | 'scan.idle_hours'
  | 'scan.keep_recent_checkouts'
  | 'scan.landed_idle_hours'
  | 'scan.worktree_idle_hours'
  | 'scan.pr_lookup'
  | 'updates.check'
  | 'updates.auto'
  | 'telemetry.enabled'
  | 'hints.enabled'
  | 'hooks.on_agent_done'
  | 'hooks.remove_landed_worktrees'
  | 'hooks.notify'
  | 'backup.config_files'
  | 'backup.ignored_data'
  | 'backup.stash_dirty'
  | 'backup.rescue_branches'
  | 'backup.use_trash'
  | 'backup.auto_prune_git'
  | 'backup.max_file_bytes'
  | 'backup.max_backup_bytes'
  | 'backup.auto_prune_days';

const INT_RANGES: Partial<Record<SettingKeyValue, [number, number]>> = {
  'scan.hot_minutes': [5, 720],
  'scan.warm_days': [1, 365],
  'scan.idle_days': [1, 90],
  'scan.idle_hours': [1, 168],
  'scan.keep_recent_checkouts': [0, 20],
  'scan.landed_idle_hours': [1, 168],
  'scan.worktree_idle_hours': [1, 168],
};

const ENUM_VALUES: Partial<Record<SettingKeyValue, readonly string[]>> = {
  'safety.auto_max_tier': ['junk', 'cold', 'idle', 'warm'],
  'agents.auto_clean_max_tier': ['junk', 'cold', 'idle', 'warm'],
  'scan.pace': ['relaxed', 'default', 'eager'],
  'hooks.on_agent_done': ['landed', 'always', 'off'],
};

const BOOL_KEYS: ReadonlySet<SettingKeyValue> = new Set([
  'scan.pr_lookup',
  'updates.check',
  'updates.auto',
  'telemetry.enabled',
  'hints.enabled',
  'hooks.remove_landed_worktrees',
  'hooks.notify',
  'backup.config_files',
  'backup.ignored_data',
  'backup.stash_dirty',
  'backup.rescue_branches',
  'backup.use_trash',
  'backup.auto_prune_git',
]);

const NUMBER_CHOICES: Partial<Record<SettingKeyValue, readonly number[]>> = {
  'backup.max_file_bytes': [1_000_000, 5_000_000, 10_000_000],
  'backup.max_backup_bytes': [500_000_000, 2_000_000_000, 10_000_000_000],
  'backup.auto_prune_days': [0, 30, 90, 180],
};

/** Mirrors the Rust allowlist so an invalid draft is rejected before any command is sent. */
export function isValidSettingValue(key: SettingKeyValue, value: string): boolean {
  const trimmed = value.trim();
  const range = INT_RANGES[key];
  if (range) {
    if (!/^\d+$/.test(trimmed)) return false;
    const parsed = Number(trimmed);
    return parsed >= range[0] && parsed <= range[1];
  }
  const choices = ENUM_VALUES[key];
  if (choices) return choices.includes(trimmed);
  if (BOOL_KEYS.has(key)) return trimmed === 'true' || trimmed === 'false';
  const numbers = NUMBER_CHOICES[key];
  if (numbers) {
    if (!/^\d+$/.test(trimmed)) return false;
    return numbers.includes(Number(trimmed));
  }
  return false;
}
