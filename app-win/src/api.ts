// The only module that talks to the Tauri shell. Components and the store go through `api`,
// so tests (and a browser preview) can replace this module without touching Tauri.

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export const EVENTS = {
  stderr: 'poo://stderr',
  exit: 'poo://exit',
  scanNow: 'poo://scan-now',
} as const;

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
  json?: boolean;
  onStderrLine?: (line: string) => void;
  onExit?: (code: number) => void;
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

async function listenFor<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

export const api = {
  async status(): Promise<PooStatus> {
    return invoke<PooStatus>('poo_status');
  },

  /** Reads `<state dir>/report.json` read-only; null when no report exists yet. */
  async readReport(): Promise<unknown | null> {
    return invoke<unknown | null>('poo_read_report');
  },

  /**
   * Runs an allowlisted poo subcommand. Stderr lines arrive through `onStderrLine` (filtered by
   * run id) and the process exit through `onExit`. Rejections are always `PooError`.
   */
  async run(args: string[], opts: RunOptions = {}): Promise<PooOutput> {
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
          await listenFor<{ runId: string; line: string }>(EVENTS.stderr, (payload) => {
            if (payload.runId === runId) opts.onStderrLine?.(payload.line);
          }),
        );
      }
      if (opts.onExit) {
        unlisteners.push(
          await listenFor<{ runId: string; code: number }>(EVENTS.exit, (payload) => {
            if (payload.runId === runId) opts.onExit?.(payload.code);
          }),
        );
      }
      const out = await invoke<PooOutput>('poo_run', {
        args,
        json: opts.json ?? true,
        runId,
      });
      return out;
    } catch (error) {
      throw toPooError(error);
    } finally {
      release();
    }
  },

  /** Creates the cancel file of a running clean. Returns false when that run already finished. */
  async cancel(runId: string): Promise<boolean> {
    return invoke<boolean>('poo_cancel', { runId });
  },

  /** Reveals an item's folder in Explorer (selecting the item when it is a file). */
  async openPath(path: string): Promise<void> {
    await invoke<void>('poo_open_path', { path });
  },

  /** Tray "Scan Now": the shell shows the window and asks the UI to scan. */
  async onScanNow(handler: () => void): Promise<UnlistenFn> {
    if (!inTauri()) return () => {};
    return listenFor<null>(EVENTS.scanNow, () => handler());
  },
};
