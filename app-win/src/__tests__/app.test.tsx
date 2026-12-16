import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import fixture from '../fixtures/report.json';
import type { PooOutput, RunScanOptions } from '../api';

vi.mock('../api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../api')>();
  return {
    ...actual,
    api: {
      status: vi.fn(),
      readReport: vi.fn(),
      runScan: vi.fn(),
      runPlanPreview: vi.fn(),
      runClean: vi.fn(),
      cancel: vi.fn(),
      openPath: vi.fn(),
      onScanNow: vi.fn(),
      readConfig: vi.fn(),
      completeSetup: vi.fn(),
      getLoginItem: vi.fn(),
      setLoginItem: vi.fn(),
      listRoots: vi.fn(),
      addRoot: vi.fn(),
      removeRoot: vi.fn(),
      setConfig: vi.fn(),
      setConfigs: vi.fn(),
      editSafetyList: vi.fn(),
      checkUpdates: vi.fn(),
      checkAppUpdate: vi.fn(),
      installAppUpdate: vi.fn(),
      onUpdateProgress: vi.fn(),
      onReportChanged: vi.fn(),
      pickFolder: vi.fn(),
      terminalCliStatus: vi.fn(),
      installTerminalCli: vi.fn(),
      listProjects: vi.fn(),
      setProjectPolicy: vi.fn(),
      listWorktrees: vi.fn(),
      listBackups: vi.fn(),
      pruneBackups: vi.fn(),
      restoreBackup: vi.fn(),
      listHistory: vi.fn(),
      listSchedules: vi.fn(),
      listSchedulePresets: vi.fn(),
      addSchedulePreset: vi.fn(),
      setGuard: vi.fn(),
      removeSchedule: vi.fn(),
      enableSchedule: vi.fn(),
      disableSchedule: vi.fn(),
      runSchedule: vi.fn(),
      installScheduler: vi.fn(),
      uninstallScheduler: vi.fn(),
      scheduleLog: vi.fn(),
      listHooks: vi.fn(),
      installHook: vi.fn(),
      uninstallHook: vi.fn(),
      hooksLog: vi.fn(),
      integrationStatus: vi.fn(),
      installIntegration: vi.fn(),
      uninstallIntegration: vi.fn(),
      listRules: vi.fn(),
      toggleRule: vi.fn(),
    },
  };
});

import App from '../App';
import { api, PooError } from '../api';

const mockedApi = vi.mocked(api);
const FIXED_NOW = (fixture.scanned_at + 120) * 1000;

function cloneFixture(): typeof fixture {
  return JSON.parse(JSON.stringify(fixture)) as typeof fixture;
}

function scanOutput(report: unknown, runId = 'run'): PooOutput {
  return { runId, code: 0, stdout: JSON.stringify(report), parsed: report };
}

function output(value: unknown): PooOutput {
  return { runId: 'test', code: 0, stdout: JSON.stringify(value), parsed: value };
}

const completedConfig = {
  setup: { completed_at: 1, by: 'Poo for Windows', notes: null },
  safety: { auto_max_tier: 'idle', keep: [], check_first: [], disposable: [] },
  scan: { pace: 'default', hot_minutes: 60, warm_days: 7, idle_days: 3, keep_recent_checkouts: 2, idle_hours: 6, landed_idle_hours: 1, worktree_idle_hours: 4, pr_lookup: true },
  backup: {},
  agents: { auto_clean_max_tier: 'cold' },
  hooks: { on_agent_done: 'landed', remove_landed_worktrees: false, notify: true },
  updates: { check: true, auto: true },
  telemetry: { enabled: false },
  hints: { enabled: false },
  projects: {},
};

beforeEach(() => {
  vi.spyOn(Date, 'now').mockReturnValue(FIXED_NOW);
  mockedApi.status.mockResolvedValue({
    cliFound: true,
    cliPath: 'C:\\poo\\poo.exe',
    cliVersion: '0.1.0',
    appVersion: '0.1.0',
    configDir: 'C:\\Users\\dev\\AppData\\Roaming\\poo',
    stateDir: 'C:\\Users\\dev\\AppData\\Local\\poo\\state',
    reportPath: 'C:\\Users\\dev\\AppData\\Local\\poo\\state\\report.json',
    homeDir: 'C:\\Users\\dev',
    platform: 'windows',
  });
  mockedApi.readReport.mockResolvedValue(fixture);
  mockedApi.onScanNow.mockResolvedValue(() => {});
  mockedApi.runScan.mockImplementation((opts?: RunScanOptions) =>
    Promise.resolve(scanOutput(fixture, opts?.runId ?? 'run')),
  );
  mockedApi.runPlanPreview.mockResolvedValue({ runId: 'plan', code: 0, stdout: '{}', parsed: {} });
  mockedApi.runClean.mockResolvedValue({ runId: 'clean', code: 0, stdout: '{}', parsed: {} });
  mockedApi.cancel.mockResolvedValue(true);
  mockedApi.openPath.mockResolvedValue(undefined);
  mockedApi.readConfig.mockResolvedValue(output(completedConfig));
  mockedApi.listRoots.mockResolvedValue(output({ roots: [], detected: false, worktree_homes: [] }));
  mockedApi.getLoginItem.mockResolvedValue({ enabled: false, command: null });
  mockedApi.terminalCliStatus.mockResolvedValue({ state: 'unavailable', path: null });
  mockedApi.listSchedules.mockResolvedValue(output({ schedules: [], agent_installed: false, agent_loaded: false }));
  mockedApi.listSchedulePresets.mockResolvedValue(output({ presets: [] }));
  mockedApi.integrationStatus.mockResolvedValue(output({ targets: [] }));
  mockedApi.listHooks.mockResolvedValue(output({ targets: [], on_agent_done: 'landed', remove_landed_worktrees: false }));
  mockedApi.listRules.mockResolvedValue(output({ rules: [] }));
  mockedApi.listProjects.mockResolvedValue(output({ projects: fixture.projects }));
  mockedApi.listBackups.mockResolvedValue(output({ backups: [], total_bytes: 0, dir: null, budget_bytes: null, auto_prune_days: 90 }));
  mockedApi.listHistory.mockResolvedValue(output({ history: [] }));
});

describe('app shell', () => {
  it('shows the cached report on the first frame without starting a scan', async () => {
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview', level: 1 });
    expect(await screen.findByText('58.08 GB free of 523.24 GB')).toBeTruthy();
    expect(mockedApi.readReport).toHaveBeenCalledTimes(1);
    expect(mockedApi.runScan).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Overview' }).getAttribute('aria-current')).toBe('page');
  });

  it('refreshes from a scan and shows live progress from stderr lines', async () => {
    const user = userEvent.setup();
    let resolveScan: ((value: PooOutput) => void) | null = null;
    let scanOpts: RunScanOptions | undefined;
    mockedApi.runScan.mockImplementation((opts?: RunScanOptions) => {
      scanOpts = opts;
      return new Promise<PooOutput>((resolve) => {
        resolveScan = resolve;
      });
    });
    render(<App initialLocale="en" />);
    await screen.findByText('58.08 GB free of 523.24 GB');

    const scanButton = screen.getByRole('button', { name: 'Scan' }) as HTMLButtonElement;
    expect(scanButton.disabled).toBe(false);
    await user.click(scanButton);
    await waitFor(() => expect(scanOpts).toBeDefined());
    expect(mockedApi.runScan).toHaveBeenCalledWith(expect.objectContaining({ full: false, onStderrLine: expect.any(Function) }));

    expect(screen.getByRole('button', { name: 'Scanning…' })).toBeTruthy();

    act(() => {
      scanOpts?.onStderrLine?.(
        JSON.stringify({
          event: 'progress',
          progress: { phase: 'classifying', detail: 'C:\\Users\\dev\\Projects', files: 1200, bytes: 99, items: 7, elapsed_ms: 420 },
        }),
      );
    });
    const status = await screen.findByRole('status');
    expect(status.textContent).toContain('classifying');
    expect(status.textContent).toContain('1,200 files');
    expect(status.textContent).toContain('7 items');
    expect(status.textContent).toContain('C:\\Users\\dev\\Projects');

    const updated = cloneFixture();
    updated.disk.free = 70_000_000_000;
    updated.disk.used = updated.disk.total - updated.disk.free;
    updated.scanned_at = fixture.scanned_at + 120;
    await act(async () => {
      resolveScan?.(scanOutput(updated, scanOpts?.runId ?? 'run'));
    });
    expect(await screen.findByText('70 GB free of 523.24 GB')).toBeTruthy();
    await waitFor(() => expect(screen.queryByRole('status')).toBeNull());
    expect(screen.getByRole('button', { name: 'Scan' })).toBeTruthy();
  });

  it('shows a failed scan with its hint and dismisses it', async () => {
    const user = userEvent.setup();
    mockedApi.runScan.mockRejectedValue(
      new PooError({ kind: 'error', message: 'Scan could not read the disk', hint: 'Check your roots with poo roots' }),
    );
    render(<App initialLocale="en" />);
    await screen.findByText('58.08 GB free of 523.24 GB');

    await user.click(screen.getByRole('button', { name: 'Scan' }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Scan could not read the disk');
    expect(alert.textContent).toContain('Check your roots with poo roots');

    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
    expect(screen.getByText('58.08 GB free of 523.24 GB')).toBeTruthy();
  });

  it('shows onboarding when there is no cached report and skips into a scan', async () => {
    const user = userEvent.setup();
    let resolveScan: ((value: PooOutput) => void) | null = null;
    mockedApi.readReport.mockResolvedValue(null);
    mockedApi.runScan.mockImplementation(() => {
      return new Promise<PooOutput>((resolve) => {
        resolveScan = resolve;
      });
    });
    render(<App initialLocale="en" />);
    expect(await screen.findByRole('heading', { name: 'Welcome to Poo' })).toBeTruthy();
    expect(mockedApi.runScan).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Skip setup' }));
    expect(await screen.findByRole('heading', { name: 'No scan yet' })).toBeTruthy();
    expect(mockedApi.runScan).toHaveBeenCalledWith(expect.objectContaining({ full: false }));
    const busy = screen.getAllByRole('button', { name: 'Scanning…' }) as HTMLButtonElement[];
    expect(busy.every((button) => button.disabled)).toBe(true);

    await act(async () => {
      resolveScan?.(scanOutput(fixture));
    });
    expect(await screen.findByText('58.08 GB free of 523.24 GB')).toBeTruthy();
  });

  it('explains a missing CLI instead of failing to start', async () => {
    const user = userEvent.setup();
    mockedApi.status.mockResolvedValue({
      cliFound: false,
      cliPath: null,
      cliVersion: null,
      appVersion: '0.1.0',
      configDir: 'C:\\config',
      stateDir: 'C:\\state',
      reportPath: 'C:\\state\\report.json',
      homeDir: 'C:\\Users\\dev',
      platform: 'windows',
    });
    mockedApi.readReport.mockResolvedValue(null);
    render(<App initialLocale="en" />);
    expect(await screen.findByRole('heading', { name: 'The poo command-line tool was not found' })).toBeTruthy();
    expect(screen.getByText(/Reinstall Poo, or set POO_BIN/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Scan now' })).toBeNull();
    expect(mockedApi.runScan).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: /Settings/ }));
    await user.click(screen.getByRole('tab', { name: 'About this build' }));
    expect(await screen.findByText('Not found')).toBeTruthy();
    expect(screen.getByText('C:\\state\\report.json')).toBeTruthy();
  });

  it('navigates to the placeholder sections', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await screen.findByText('58.08 GB free of 523.24 GB');
    await user.click(screen.getByRole('button', { name: 'Projects' }));
    expect(screen.getByRole('heading', { name: 'Projects', level: 1 })).toBeTruthy();
    expect((await screen.findAllByText(fixture.projects[0].name)).length).toBeGreaterThan(0);
    await user.click(screen.getByRole('button', { name: 'Backups' }));
    expect(screen.getByRole('heading', { name: 'Backups', level: 1 })).toBeTruthy();
    expect(await screen.findByText('No backups yet')).toBeTruthy();
  });

  it('switches the theme preference to dark and updates the document', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await screen.findByText('58.08 GB free of 523.24 GB');
    const select = screen.getByRole('combobox', { name: 'Color theme' });
    await user.selectOptions(select, 'dark');
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('dark'));
    expect(localStorage.getItem('poo.theme')).toBe('dark');
    await user.selectOptions(select, 'light');
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('light'));
  });

  it('renders in the browser locale and switches when the catalog is selected', async () => {
    render(<App initialLocale="pt-BR" />);
    await screen.findByText(/livres de/);
    expect(screen.getByRole('heading', { name: 'Visão Geral', level: 1 })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Explorar' })).toBeTruthy();
  });
});
