// The only module that talks to the Tauri shell. Components and the store go through `api`,
// so tests (and a browser preview) can replace this module without touching Tauri.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { CleanMode } from './model';
import type {
  HookAgentValue,
  IntegrationAgentValue,
  PolicyValue,
  SafetyListValue,
  SchedulePresetValue,
  SettingKeyValue,
} from './data';

export const EVENTS = {
  stderr: 'poo://stderr',
  exit: 'poo://exit',
  scanNow: 'poo://scan-now',
  reportChanged: 'poo://report-changed',
  updateProgress: 'poo://update-progress',
  guardStatus: 'poo://guard-status',
} as const;

export type AppUpdateStatus = 'available' | 'upToDate' | 'notConfigured' | 'error';

export interface AppUpdateState {
  status: AppUpdateStatus;
  currentVersion: string;
  version: string | null;
  notes: string | null;
  message: string | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
  done: boolean;
}

export interface TerminalCliStatus {
  state: 'installed' | 'separate' | 'not_installed' | 'unavailable';
  path: string | null;
}

export interface PooStatus {
  cliFound: boolean;
  cliPath: string | null;
  cliVersion: string | null;
  appVersion: string;
  configDir: string;
  stateDir: string;
  reportPath: string;
  homeDir: string;
  platform: string;
}

export interface PooFailure {
  kind: string;
  message: string;
  hint?: string | null;
  output?: string | null;
}

export class PooError extends Error {
  readonly kind: string;
  readonly hint: string | null;
  readonly output: string | null;

  constructor(failure: PooFailure) {
    super(failure.message);
    this.name = 'PooError';
    this.kind = failure.kind || 'error';
    this.hint = failure.hint ?? null;
    this.output = failure.output ?? null;
  }
}

export interface PooOutput {
  runId: string;
  code: number;
  stdout: string;
  parsed: unknown | null;
}

export interface RunOptions {
  runId?: string;
  onStderrLine?: (line: string) => void;
  onExit?: (code: number) => void;
}

export type RunScanOptions = RunOptions & { full?: boolean };

export interface RunCleanOptions extends RunOptions {
  plan?: string;
  ids?: string[];
  mode: CleanMode;
  dryRun: boolean;
  trash?: boolean;
}

export function toPooError(error: unknown): PooError {
  if (error instanceof PooError) return error;
  if (error && typeof error === 'object') {
    const record = error as Record<string, unknown>;
    const message =
      typeof record.message === 'string' ? record.message : typeof error === 'object' ? String(error) : String(error);
    return new PooError({
      kind: typeof record.kind === 'string' ? record.kind : 'error',
      message,
      hint: typeof record.hint === 'string' ? record.hint : null,
      output: typeof record.output === 'string' ? record.output : null,
    });
  }
  return new PooError({ kind: 'error', message: typeof error === 'string' ? error : 'Something went wrong.' });
}

/** Full message for banners: the CLI's message plus its hint, when there is one. */
export function errorText(error: unknown): string {
  const e = toPooError(error);
  return e.hint ? `${e.message}\n${e.hint}` : e.message;
}

export function newRunId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  return `run-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function inTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function invokeCommand(command: string, payload?: Record<string, unknown>): Promise<PooOutput> {
  if (!inTauri()) {
    throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
  }
  try {
    return await invoke<PooOutput>(command, payload);
  } catch (error) {
    throw toPooError(error);
  }
}

async function listenFor<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

async function invokeWithEvents(
  command: string,
  payload: Record<string, unknown>,
  opts: RunOptions,
): Promise<PooOutput> {
  if (!inTauri()) {
    throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
  }
  const runId = opts.runId ?? newRunId();
  const unlisteners: UnlistenFn[] = [];
  const release = () => {
    for (const unlisten of unlisteners.splice(0)) {
      try {
        unlisten();
      } catch {
        // Listener already detached.
      }
    }
  };
  try {
    if (opts.onStderrLine) {
      unlisteners.push(
        await listenFor<{ runId: string; line: string }>(EVENTS.stderr, (event) => {
          if (event.runId === runId) opts.onStderrLine?.(event.line);
        }),
      );
    }
    if (opts.onExit) {
      unlisteners.push(
        await listenFor<{ runId: string; code: number }>(EVENTS.exit, (event) => {
          if (event.runId === runId) opts.onExit?.(event.code);
        }),
      );
    }
    return await invoke<PooOutput>(command, { ...payload, runId });
  } catch (error) {
    throw toPooError(error);
  } finally {
    release();
  }
}

export const api = {
  async status(): Promise<PooStatus> {
    return invoke<PooStatus>('poo_status');
  },

  async terminalCliStatus(): Promise<TerminalCliStatus> {
    return invoke<TerminalCliStatus>('poo_terminal_cli_status');
  },

  async installTerminalCli(): Promise<TerminalCliStatus> {
    return invoke<TerminalCliStatus>('poo_terminal_cli_install');
  },

  /** Reads `<state dir>/report.json` read-only; null when no report exists yet. */
  async readReport(): Promise<unknown | null> {
    return invoke<unknown | null>('poo_read_report');
  },

  /**
   * Runs `poo scan --progress --json` (with `--full` when asked). The shell builds argv; the
   * renderer cannot pass roots or arbitrary flags.
   */
  async runScan(opts: RunScanOptions = {}): Promise<PooOutput> {
    return invokeWithEvents('run_scan', { full: opts.full ?? false }, opts);
  },

  /** Previews a known plan id in the typed clean mode (`poo plan <id> [mode] --json`). */
  async runPlanPreview(plan: string, mode: CleanMode = 'safe'): Promise<PooOutput> {
    if (!inTauri()) {
      throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
    }
    try {
      return await invoke<PooOutput>('run_plan_preview', { plan, mode });
    } catch (error) {
      throw toPooError(error);
    }
  },

  /**
   * Runs a confirmed clean or dry run. The shell builds argv, adds `--yes` only for real cleans
   * and maps the typed mode to its flag. Stderr lines arrive through `onStderrLine`.
   */
  async runClean(opts: RunCleanOptions): Promise<PooOutput> {
    return invokeWithEvents(
      'run_clean_confirmed',
      {
        plan: opts.plan ?? null,
        ids: opts.ids ?? null,
        mode: opts.mode,
        dryRun: opts.dryRun,
        trash: opts.trash ?? false,
      },
      opts,
    );
  },

  /** Creates the cancel file of a running clean. Returns false when that run already finished. */
  async cancel(runId: string): Promise<boolean> {
    return invoke<boolean>('poo_cancel', { runId });
  },

  /** Reveals an item's folder in Explorer (selecting the item when it is a file). */
  async openPath(path: string): Promise<void> {
    await invoke<void>('poo_open_path', { path });
  },

  async readConfig(): Promise<PooOutput> {
    return invokeCommand('poo_config_show');
  },

  async completeSetup(): Promise<PooOutput> {
    return invokeCommand('poo_complete_setup');
  },

  async listProjects(): Promise<PooOutput> {
    return invokeCommand('poo_projects_ls');
  },

  async setProjectPolicy(path: string, policy: PolicyValue, note?: string): Promise<PooOutput> {
    return invokeCommand('poo_project_set', { path, policy, note: note ?? null });
  },

  async listWorktrees(): Promise<PooOutput> {
    return invokeCommand('poo_worktrees');
  },

  async listRoots(): Promise<PooOutput> {
    return invokeCommand('poo_roots_ls');
  },

  async addRoot(path: string): Promise<PooOutput> {
    return invokeCommand('poo_root_add', { path });
  },

  async removeRoot(path: string): Promise<PooOutput> {
    return invokeCommand('poo_root_rm', { path });
  },

  async listHistory(rebuilt = false, limit = 100): Promise<PooOutput> {
    return invokeCommand('poo_history', { rebuilt, limit });
  },

  async listBackups(): Promise<PooOutput> {
    return invokeCommand('poo_backups_ls');
  },

  async pruneBackups(opts: {
    ids?: string[];
    olderThanDays?: number;
    all?: boolean;
    dryRun?: boolean;
  }): Promise<PooOutput> {
    return invokeCommand('poo_backups_prune', {
      ids: opts.ids ?? null,
      olderThanDays: opts.olderThanDays ?? null,
      all: opts.all ?? false,
      dryRun: opts.dryRun ?? false,
    });
  },

  async restoreBackup(id: string, to?: string): Promise<PooOutput> {
    return invokeCommand('poo_backups_restore', { id, to: to ?? null });
  },

  async listSchedules(): Promise<PooOutput> {
    return invokeCommand('poo_schedule_ls');
  },

  async listSchedulePresets(): Promise<PooOutput> {
    return invokeCommand('poo_schedule_presets');
  },

  async addSchedulePreset(preset: SchedulePresetValue): Promise<PooOutput> {
    return invokeCommand('poo_schedule_add_preset', { preset });
  },

  async setGuard(enabled: boolean, whenFreeBelow: string, targetFree: string): Promise<PooOutput> {
    return invokeCommand('poo_schedule_set_guard', { enabled, whenFreeBelow, targetFree });
  },

  async removeSchedule(id: string): Promise<PooOutput> {
    return invokeCommand('poo_schedule_remove', { id });
  },

  async enableSchedule(id: string): Promise<PooOutput> {
    return invokeCommand('poo_schedule_enable', { id });
  },

  async disableSchedule(id: string): Promise<PooOutput> {
    return invokeCommand('poo_schedule_disable', { id });
  },

  async runSchedule(id: string, dryRun = false, opts: RunOptions = {}): Promise<PooOutput> {
    return invokeWithEvents('poo_schedule_run', { id, dryRun }, opts);
  },

  async installScheduler(): Promise<PooOutput> {
    return invokeCommand('poo_schedule_install');
  },

  async uninstallScheduler(): Promise<PooOutput> {
    return invokeCommand('poo_schedule_uninstall');
  },

  async scheduleLog(limit = 50): Promise<PooOutput> {
    return invokeCommand('poo_schedule_log', { limit });
  },

  async listHooks(): Promise<PooOutput> {
    return invokeCommand('poo_hooks_status');
  },

  async installHook(agent: HookAgentValue): Promise<PooOutput> {
    return invokeCommand('poo_hooks_install', { agent });
  },

  async uninstallHook(agent: HookAgentValue): Promise<PooOutput> {
    return invokeCommand('poo_hooks_uninstall', { agent });
  },

  async hooksLog(limit = 50): Promise<PooOutput> {
    return invokeCommand('poo_hooks_log', { limit });
  },

  async integrationStatus(): Promise<PooOutput> {
    return invokeCommand('poo_integration_status');
  },

  async installIntegration(agent: IntegrationAgentValue): Promise<PooOutput> {
    return invokeCommand('poo_integration_install', { agent });
  },

  async uninstallIntegration(agent: IntegrationAgentValue): Promise<PooOutput> {
    return invokeCommand('poo_integration_uninstall', { agent });
  },

  async listRules(): Promise<PooOutput> {
    return invokeCommand('poo_rules_ls');
  },

  async toggleRule(id: string, enabled: boolean): Promise<PooOutput> {
    return invokeCommand('poo_rule_toggle', { id, enabled });
  },

  async setConfig(key: SettingKeyValue, value: string): Promise<PooOutput> {
    return invokeCommand('poo_set_config', { key, value });
  },

  async setConfigs(updates: Array<{ key: SettingKeyValue; value: string }>): Promise<PooOutput> {
    return invokeCommand('poo_set_config_batch', { updates });
  },

  async editSafetyList(listName: SafetyListValue, entry: string, add: boolean): Promise<PooOutput> {
    return invokeCommand('poo_config_list_edit', { list: listName, entry, add });
  },

  async checkUpdates(): Promise<PooOutput> {
    return invokeCommand('poo_check_updates');
  },

  /** Checks the signed Tauri app update without downloading it. */
  async checkAppUpdate(): Promise<AppUpdateState> {
    if (!inTauri()) {
      throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
    }
    try {
      return await invoke<AppUpdateState>('check_app_update');
    } catch (error) {
      throw toPooError(error);
    }
  },

  /** Downloads and installs the pending signed app update; the app restarts afterwards. */
  async installAppUpdate(): Promise<null> {
    if (!inTauri()) {
      throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
    }
    try {
      return await invoke<null>('install_app_update');
    } catch (error) {
      throw toPooError(error);
    }
  },

  async onUpdateProgress(handler: (progress: UpdateProgress) => void): Promise<UnlistenFn> {
    if (!inTauri()) return () => {};
    return listenFor<UpdateProgress>(EVENTS.updateProgress, handler);
  },

  /** Low-disk guard refreshed the cached report or history. */
  async onReportChanged(handler: () => void): Promise<UnlistenFn> {
    if (!inTauri()) return () => {};
    return listenFor<null>(EVENTS.reportChanged, () => handler());
  },

  /** Sends the translated low-disk guard notification and tray templates to the backend. */
  async setNotificationStrings(strings: Record<string, string>): Promise<void> {
    if (!inTauri()) return;
    try {
      await invoke('poo_set_notification_strings', { strings });
    } catch {
      // Localization is best-effort; the backend falls back to English templates.
    }
  },

  /** Native Windows folder picker; null when the user cancels. */
  async pickFolder(title?: string): Promise<string | null> {
    if (!inTauri()) {
      throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
    }
    try {
      return await invoke<string | null>('poo_pick_folder', { title: title ?? null });
    } catch (error) {
      throw toPooError(error);
    }
  },

  async getLoginItem(): Promise<{ enabled: boolean; command: string | null }> {
    if (!inTauri()) {
      throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
    }
    try {
      return await invoke<{ enabled: boolean; command: string | null }>('poo_login_item_get');
    } catch (error) {
      throw toPooError(error);
    }
  },

  async setLoginItem(enabled: boolean): Promise<{ enabled: boolean; command: string | null }> {
    if (!inTauri()) {
      throw new PooError({ kind: 'missing', message: 'The Poo desktop shell is not available in a browser.' });
    }
    try {
      return await invoke<{ enabled: boolean; command: string | null }>('poo_login_item_set', { enabled });
    } catch (error) {
      throw toPooError(error);
    }
  },

  /** Tray "Scan Now": the shell shows the window and asks the UI to scan. */
  async onScanNow(handler: () => void): Promise<UnlistenFn> {
    if (!inTauri()) return () => {};
    return listenFor<null>(EVENTS.scanNow, () => handler());
  },
};
