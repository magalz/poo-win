import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import fixture from '../fixtures/report.json';
import type { PooOutput, PooStatus } from '../api';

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
      setNotificationStrings: vi.fn(),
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

function out(value: unknown): PooOutput {
  return { runId: 'test', code: 0, stdout: JSON.stringify(value), parsed: value };
}

const status: PooStatus = {
  cliFound: true,
  cliPath: 'C:\\poo\\poo.exe',
  cliVersion: '0.1.0',
  appVersion: '0.1.0',
  configDir: 'C:\\Users\\dev\\AppData\\Roaming\\poo',
  stateDir: 'C:\\Users\\dev\\AppData\\Local\\poo\\state',
  reportPath: 'C:\\Users\\dev\\AppData\\Local\\poo\\state\\report.json',
  homeDir: 'C:\\Users\\dev',
  platform: 'windows',
};

function config(overrides: Record<string, unknown> = {}) {
  return {
    roots: [],
    setup: { completed_at: 1, by: 'Poo for Windows', notes: null },
    safety: { auto_max_tier: 'idle', keep: ['C:\\Users\\dev\\keep'], check_first: [], disposable: [] },
    scan: {
      pace: 'default',
      hot_minutes: 60,
      warm_days: 7,
      idle_days: 3,
      keep_recent_checkouts: 2,
      idle_hours: 6,
      landed_idle_hours: 1,
      worktree_idle_hours: 4,
      pr_lookup: true,
    },
    backup: {
      config_files: true,
      ignored_data: false,
      max_file_bytes: 1_000_000,
      max_total_bytes: 50_000_000,
      stash_dirty: true,
      rescue_branches: true,
      use_trash: false,
      auto_prune_days: 90,
      auto_prune_git: false,
      max_backup_bytes: 2_000_000_000,
    },
    agents: { auto_clean_max_tier: 'cold' },
    hooks: { on_agent_done: 'landed', remove_landed_worktrees: false, notify: true },
    updates: { check: true, auto: true },
    telemetry: { enabled: false },
    hints: { enabled: false },
    projects: {},
    ...overrides,
  };
}

const backups = {
  backups: [
    {
      id: 'cfg-1',
      at: fixture.scanned_at - 3600,
      kind: 'files',
      label: 'atlas-api/.env',
      source: 'C:\\Users\\dev\\Projects\\atlas-api',
      path: 'C:\\Users\\dev\\AppData\\Local\\poo\\state\\backups\\cfg-1',
      files: 2,
      bytes: 4096,
      exists: true,
    },
  ],
  total_bytes: 4096,
  dir: 'C:\\Users\\dev\\AppData\\Local\\poo\\state\\backups',
  budget_bytes: 2_000_000_000,
  auto_prune_days: 90,
};

const schedules = {
  schedules: [
    {
      schedule: {
        id: 'nightly',
        plan: 'stale',
        every: '1d',
        at: '03:30',
        when_free_below: null,
        target_free: null,
        max_bytes: null,
        enabled: true,
        notify: true,
      },
      last_run: { at: fixture.scanned_at - 86400, status: 'ran', freed_bytes: 1_000_000, cleaned: 1, skipped: 0, failed: 0, message: '' },
      next_run: fixture.scanned_at + 86400,
    },
  ],
  agent_installed: false,
  agent_loaded: false,
  last_tick: null,
};

const integrations = {
  targets: [
    { id: 'claude', name: 'Claude Code', detected: true, skill_installed: false, skill_current: false, mcp_registered: false },
  ],
  version: 2,
};

const hooks = {
  targets: [{ id: 'claude', name: 'Claude Code', detected: true, installed: false, file: '~/.claude/settings.json' }],
  on_agent_done: 'landed',
  remove_landed_worktrees: false,
};

beforeEach(() => {
  vi.spyOn(Date, 'now').mockReturnValue(FIXED_NOW);
  mockedApi.status.mockResolvedValue(status);
  mockedApi.readReport.mockResolvedValue(fixture);
  mockedApi.onScanNow.mockResolvedValue(() => {});
  mockedApi.onUpdateProgress.mockResolvedValue(() => {});
  mockedApi.onReportChanged.mockResolvedValue(() => {});
  mockedApi.setNotificationStrings.mockResolvedValue(undefined);
  mockedApi.pickFolder.mockResolvedValue(null);
  mockedApi.terminalCliStatus.mockResolvedValue({
    state: 'not_installed',
    path: 'C:\\Users\\dev\\AppData\\Local\\Programs\\Poo\\bin\\poo.exe',
  });
  mockedApi.installTerminalCli.mockResolvedValue({
    state: 'installed',
    path: 'C:\\Users\\dev\\AppData\\Local\\Programs\\Poo\\bin\\poo.exe',
  });
  mockedApi.runScan.mockResolvedValue(out(fixture));
  mockedApi.runPlanPreview.mockResolvedValue(out({}));
  mockedApi.runClean.mockResolvedValue(out({}));
  mockedApi.cancel.mockResolvedValue(true);
  mockedApi.openPath.mockResolvedValue(undefined);
  mockedApi.readConfig.mockResolvedValue(out(config()));
  mockedApi.completeSetup.mockResolvedValue(out({ ok: true }));
  mockedApi.getLoginItem.mockResolvedValue({ enabled: false, command: null });
  mockedApi.setLoginItem.mockResolvedValue({ enabled: true, command: '"C:\\Program Files\\Poo\\poo-app.exe"' });
  mockedApi.listRoots.mockResolvedValue(out({ roots: ['~/dev'], detected: true, worktree_homes: [] }));
  mockedApi.addRoot.mockResolvedValue(out({ ok: true }));
  mockedApi.removeRoot.mockResolvedValue(out({ ok: true }));
  mockedApi.setConfig.mockResolvedValue(out({ ok: true }));
  mockedApi.setConfigs.mockResolvedValue(out({ ok: true }));
  mockedApi.editSafetyList.mockResolvedValue(out({ ok: true }));
  mockedApi.checkUpdates.mockResolvedValue(out({ update_available: true, latest: '0.2.0', current: '0.1.0', managed_by: null }));
  mockedApi.checkAppUpdate.mockResolvedValue({
    status: 'available',
    currentVersion: '0.1.0',
    version: '0.2.0',
    notes: 'Faster scans',
    message: null,
  });
  mockedApi.installAppUpdate.mockResolvedValue(null);
  mockedApi.listProjects.mockResolvedValue(out({ projects: fixture.projects }));
  mockedApi.setProjectPolicy.mockResolvedValue(out({ ok: true }));
  mockedApi.listWorktrees.mockResolvedValue(
    out({
      repos: [
        {
          repo: 'C:\\Users\\dev\\Projects\\atlas-api',
          checkouts: 2,
          build_bytes: 12_000_000_000,
          worktrees: [
            {
              path: 'C:\\Users\\dev\\Projects\\atlas-api',
              kind: 'repo',
              branch: 'main',
              agent: null,
              last_activity: fixture.scanned_at - 3600,
              status: 'active',
              policy: 'auto',
              build_bytes: 10_900_000_000,
              dirty: false,
              merged: null,
              item: null,
            },
            {
              path: 'C:\\Users\\dev\\work\\atlas-feature',
              kind: 'worktree',
              branch: 'feat/cache',
              agent: 'claude',
              last_activity: fixture.scanned_at - 7200,
              status: 'idle',
              policy: 'auto',
              build_bytes: 1_100_000_000,
              dirty: true,
              merged: false,
              item: { id: 'build:target:atlas-feature', tier: 'warm', total_bytes: 1_100_000_000, reasons: [] },
            },
          ],
        },
      ],
    }),
  );
  mockedApi.listBackups.mockResolvedValue(out(backups));
  mockedApi.pruneBackups.mockResolvedValue(out({ pruned: ['cfg-1'], failed: [], freed_bytes: 4096, dry_run: false }));
  mockedApi.restoreBackup.mockResolvedValue(out({ ok: true, message: 'Restored 2 files', files: 2 }));
  mockedApi.listHistory.mockImplementation((rebuilt?: boolean) =>
    Promise.resolve(
      rebuilt
        ? out({
            rebuilt: [
              {
                path: 'C:\\Users\\dev\\Projects\\atlas-api\\target',
                rule: 'rust.target',
                bucket: 'build',
                actor: 'app',
                tier: 'cold',
                cleaned_at: fixture.scanned_at - 86400 * 3,
                back_after_secs: 3600,
                bytes_now: 2_000_000_000,
                project: 'C:\\Users\\dev\\Projects\\atlas-api',
              },
            ],
          })
        : out({
            history: [
              {
                at: fixture.scanned_at - 3600,
                bytes: 1_200_000_000,
                actor: 'app',
                path: 'C:\\Users\\dev\\Projects\\atlas-api\\target',
                rule: 'rust.target',
                tier: 'cold',
              },
            ],
          }),
    ),
  );
  mockedApi.listSchedules.mockResolvedValue(out(schedules));
  mockedApi.listSchedulePresets.mockResolvedValue(
    out({
      presets: [
        { id: 'nightly', description: 'Every night' },
        { id: 'quick', description: 'Every 6 hours' },
        { id: 'guard', description: 'Low disk' },
      ],
    }),
  );
  mockedApi.addSchedulePreset.mockResolvedValue(out({ ok: true }));
  mockedApi.setGuard.mockResolvedValue(out({ ok: true }));
  mockedApi.removeSchedule.mockResolvedValue(out({ ok: true }));
  mockedApi.enableSchedule.mockResolvedValue(out({ ok: true }));
  mockedApi.disableSchedule.mockResolvedValue(out({ ok: true }));
  mockedApi.runSchedule.mockResolvedValue(out({ status: 'ran', freed_bytes: 100 }));
  mockedApi.installScheduler.mockResolvedValue(out({ ok: true }));
  mockedApi.uninstallScheduler.mockResolvedValue(out({ ok: true }));
  mockedApi.scheduleLog.mockResolvedValue(out({ log: ['nightly: ran, freed 1 MB'] }));
  mockedApi.listHooks.mockResolvedValue(out(hooks));
  mockedApi.installHook.mockResolvedValue(out({ done: [] }));
  mockedApi.uninstallHook.mockResolvedValue(out({ done: [] }));
  mockedApi.hooksLog.mockResolvedValue(out({ log: ['hook ran'] }));
  mockedApi.integrationStatus.mockResolvedValue(out(integrations));
  mockedApi.installIntegration.mockResolvedValue(out({ done: [] }));
  mockedApi.uninstallIntegration.mockResolvedValue(out({ done: [] }));
  mockedApi.listRules.mockResolvedValue(
    out({
      rules: [
        { id: 'rust.target', name: 'Rust target', bucket: 'build', enabled: true, description: 'Cargo target folders', tags: ['rust'] },
      ],
    }),
  );
  mockedApi.toggleRule.mockResolvedValue(out({ ok: true }));
});

async function openView(user: ReturnType<typeof userEvent.setup>, name: string) {
  render(<App initialLocale="en" />);
  await screen.findByText('58.08 GB free of 523.24 GB');
  await user.click(screen.getByRole('button', { name }));
}

describe('Projects', () => {
  it('lists projects and confirms a policy change before running it', async () => {
    const user = userEvent.setup();
    await openView(user, 'Projects');
    expect(await screen.findByText('atlas-api')).toBeTruthy();
    expect(screen.getByText('~\\Projects\\atlas-api')).toBeTruthy();

    await user.selectOptions(screen.getByRole('combobox', { name: 'Policy for atlas-api' }), 'protected');
    expect(mockedApi.setProjectPolicy).not.toHaveBeenCalled();
    const dialog = await screen.findByRole('dialog', { name: 'Change project policy?' });
    expect(within(dialog).getByText(/Protected/)).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() =>
      expect(mockedApi.setProjectPolicy).toHaveBeenCalledWith('C:\\Users\\dev\\Projects\\atlas-api', 'protected', ''),
    );
    expect(mockedApi.listProjects).toHaveBeenCalledTimes(2);
  });

  it('sends an empty note when the user clears a project note', async () => {
    const user = userEvent.setup();
    mockedApi.readConfig.mockResolvedValue(
      out(
        config({
          projects: {
            'C:\\Users\\dev\\Projects\\atlas-api': { policy: 'protected', note: 'keep this' },
          },
        }),
      ),
    );
    mockedApi.listProjects.mockResolvedValue(
      out({
        projects: fixture.projects.map((project, index) =>
          index === 0 ? { ...project, policy: 'protected' } : project,
        ),
      }),
    );
    await openView(user, 'Projects');
    const note = (await screen.findByRole('textbox', { name: 'Note for atlas-api' })) as HTMLInputElement;
    expect(note.value).toBe('keep this');
    await user.clear(note);
    const row = note.closest('li');
    expect(row).toBeTruthy();
    await user.click(within(row as HTMLElement).getByRole('button', { name: 'Save note' }));
    const dialog = await screen.findByRole('dialog', { name: 'Change project policy?' });
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() =>
      expect(mockedApi.setProjectPolicy).toHaveBeenCalledWith('C:\\Users\\dev\\Projects\\atlas-api', 'protected', ''),
    );
  });

  it('shows a load error while keeping the report projects as a fallback', async () => {
    const user = userEvent.setup();
    mockedApi.listProjects.mockRejectedValue(new PooError({ kind: 'error', message: 'projects failed' }));
    await openView(user, 'Projects');
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('projects failed');
    expect(screen.getByText('atlas-api')).toBeTruthy();
  });
});

describe('Worktrees and Elsewhere', () => {
  it('lists repos with dirty/merged/agent state and reveals a checkout', async () => {
    const user = userEvent.setup();
    await openView(user, 'Worktrees');
    expect(await screen.findByRole('heading', { name: '~\\Projects\\atlas-api' })).toBeTruthy();
    expect(screen.getByText('Main checkout')).toBeTruthy();
    expect(screen.getByText('feat/cache')).toBeTruthy();
    expect(screen.getByText(/uncommitted changes/)).toBeTruthy();
    expect(screen.getByText(/agent claude/)).toBeTruthy();
    const reveal = screen.getAllByRole('button', { name: 'Show in Explorer' });
    await user.click(reveal[1]);
    expect(mockedApi.openPath).toHaveBeenCalledWith('C:\\Users\\dev\\work\\atlas-feature');
  });

  it('shows an empty state when there are no worktrees', async () => {
    const user = userEvent.setup();
    mockedApi.listWorktrees.mockResolvedValue(out({ repos: [] }));
    await openView(user, 'Worktrees');
    expect(await screen.findByText('No extra worktrees')).toBeTruthy();
  });

  it('shows report-only items without any clean action and reveals them', async () => {
    const user = userEvent.setup();
    await openView(user, 'Elsewhere on this PC');
    expect(await screen.findByText('Photos Library')).toBeTruthy();
    expect(screen.queryByRole('button', { name: /Remove/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Clean/ })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Show in Explorer' }));
    expect(mockedApi.openPath).toHaveBeenCalledWith('C:\\Users\\dev\\Pictures\\Photos Library');
  });
});

describe('Big Downloads', () => {
  it('groups large downloads, expands details and opens the clean dialog for picked items', async () => {
    const user = userEvent.setup();
    await openView(user, 'Big Downloads');
    expect(await screen.findByText('iOS 18.2 runtime')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Details' }));
    expect(screen.getByText(/Get it back/)).toBeTruthy();
    await user.click(screen.getByRole('checkbox', { name: 'Select iOS 18.2 runtime' }));
    const remove = await screen.findByRole('button', { name: /Remove selected/ });
    await user.click(remove);
    const dialog = await screen.findByRole('dialog', { name: 'Clean selected items?' });
    expect(within(dialog).getByText(/iOS 18.2 runtime/)).toBeTruthy();
    expect(mockedApi.runClean).not.toHaveBeenCalled();
  });
});

describe('Backups', () => {
  it('confirms prune before deleting and restores to an optional folder', async () => {
    const user = userEvent.setup();
    await openView(user, 'Backups');
    expect(await screen.findByText('atlas-api/.env')).toBeTruthy();
    await user.click(screen.getByRole('checkbox', { name: 'Select atlas-api/.env' }));
    await user.click(screen.getByRole('button', { name: 'Prune 1 selected' }));
    const pruneDialog = await screen.findByRole('dialog', { name: 'Prune 1 backups?' });
    expect(mockedApi.pruneBackups).not.toHaveBeenCalled();
    await user.click(within(pruneDialog).getByRole('button', { name: 'Prune' }));
    await waitFor(() => expect(mockedApi.pruneBackups).toHaveBeenCalledWith({ ids: ['cfg-1'] }));

    await user.click(screen.getByRole('button', { name: 'Restore' }));
    const restoreDialog = await screen.findByRole('dialog', { name: 'Restore atlas-api/.env?' });
    await user.type(within(restoreDialog).getByLabelText('Restore to another folder (optional)'), 'D:/recovered');
    await user.click(within(restoreDialog).getByRole('button', { name: 'Restore' }));
    await waitFor(() => expect(mockedApi.restoreBackup).toHaveBeenCalledWith('cfg-1', 'D:/recovered'));

    await user.click(screen.getByRole('button', { name: 'Prune older than 30 days' }));
    const oldDialog = await screen.findByRole('dialog', { name: 'Prune backups older than 30 days?' });
    await user.click(within(oldDialog).getByRole('button', { name: 'Prune' }));
    await waitFor(() => expect(mockedApi.pruneBackups).toHaveBeenCalledWith({ olderThanDays: 30 }));
  });

  it('shows the empty state and an error banner when loading fails', async () => {
    const user = userEvent.setup();
    mockedApi.listBackups.mockRejectedValue(new PooError({ kind: 'error', message: 'backups failed' }));
    await openView(user, 'Backups');
    expect((await screen.findByRole('alert')).textContent).toContain('backups failed');
    expect(await screen.findByText('No backups yet')).toBeTruthy();
  });
});

describe('History', () => {
  it('lists cleans and switches to the rebuilt view', async () => {
    const user = userEvent.setup();
    await openView(user, 'History');
    expect(await screen.findByText('1.2 GB')).toBeTruthy();
    expect(screen.getByText(/Poo app/)).toBeTruthy();
    expect(mockedApi.listHistory).toHaveBeenCalledWith(false, 200);
    await user.click(screen.getByRole('tab', { name: 'Came back' }));
    expect(await screen.findByText(/back after 60m 00s/)).toBeTruthy();
    expect(mockedApi.listHistory).toHaveBeenCalledWith(true, 200);
  });
});

describe('Settings', () => {
  it('applies theme, text size and language and confirms the login item', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.selectOptions(await screen.findByRole('combobox', { name: 'Text size' }), 'large');
    expect(localStorage.getItem('poo.textSize')).toBe('large');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Language' }), 'pt-BR');
    expect(screen.getByRole('heading', { name: 'Configurações', level: 1 })).toBeTruthy();
    const themeSelects = screen.getAllByRole('combobox', { name: 'Tema de cores' });
    await user.selectOptions(themeSelects[themeSelects.length - 1], 'dark');
    expect(localStorage.getItem('poo.theme')).toBe('dark');

    await user.click(screen.getByRole('checkbox', { name: 'Abrir ao iniciar' }));
    const dialog = await screen.findByRole('dialog', { name: 'Abrir o Poo ao iniciar?' });
    expect(mockedApi.setLoginItem).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Ativar' }));
    await waitFor(() => expect(mockedApi.setLoginItem).toHaveBeenCalledWith(true));
  });

  it('checks the signed app update and installs only after confirmation', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Check for updates' }));
    expect(await screen.findByText('Poo 0.2.0 is available (you have 0.1.0).')).toBeTruthy();
    expect(screen.getByText('Faster scans')).toBeTruthy();
    expect(mockedApi.installAppUpdate).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Install update' }));
    const dialog = await screen.findByRole('dialog', { name: 'Install Poo 0.2.0?' });
    expect(mockedApi.installAppUpdate).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Install update' }));
    await waitFor(() => expect(mockedApi.installAppUpdate).toHaveBeenCalled());
  });

  it('keeps update progress and installing state across navigation and a progress event', async () => {
    const user = userEvent.setup();
    let progressHandler: ((progress: { downloaded: number; total: number | null; done: boolean }) => void) | undefined;
    mockedApi.onUpdateProgress.mockImplementation((handler) => {
      progressHandler = handler;
      return Promise.resolve(() => {});
    });
    let resolveInstall: (() => void) | undefined;
    mockedApi.installAppUpdate.mockImplementation(
      () =>
        new Promise<null>((resolve) => {
          resolveInstall = () => resolve(null);
        }),
    );
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Check for updates' }));
    expect(await screen.findByText('Poo 0.2.0 is available (you have 0.1.0).')).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Install update' }));
    const dialog = await screen.findByRole('dialog', { name: 'Install Poo 0.2.0?' });
    await user.click(within(dialog).getByRole('button', { name: 'Install update' }));
    await waitFor(() => expect(mockedApi.installAppUpdate).toHaveBeenCalled());
    act(() => progressHandler?.({ downloaded: 50, total: 100, done: false }));
    expect(await screen.findByText('Downloading update… 50%')).toBeTruthy();
    const firstWorking = screen.getAllByRole('button', { name: 'Working…' }) as HTMLButtonElement[];
    expect(firstWorking.length).toBeGreaterThan(0);
    expect(firstWorking.every((button) => button.disabled)).toBe(true);

    await user.click(screen.getByRole('button', { name: 'Overview' }));
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    expect(await screen.findByText('Downloading update… 50%')).toBeTruthy();
    const working = screen.getAllByRole('button', { name: 'Working…' }) as HTMLButtonElement[];
    expect(working.length).toBeGreaterThan(0);
    expect(working.every((button) => button.disabled)).toBe(true);
    await act(async () => {
      resolveInstall?.();
    });
  });

  it('disables installing an update while a scan is running and explains why', async () => {
    const user = userEvent.setup();
    let resolveScan: ((value: PooOutput) => void) | undefined;
    mockedApi.runScan.mockImplementation(
      () =>
        new Promise<PooOutput>((resolve) => {
          resolveScan = resolve;
        }),
    );
    render(<App initialLocale="en" />);
    await screen.findByText('58.08 GB free of 523.24 GB');
    await user.click(screen.getByRole('button', { name: 'Scan' }));
    await screen.findByRole('button', { name: 'Scanning…' });
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await user.click(await screen.findByRole('button', { name: 'Check for updates' }));
    const install = (await screen.findByRole('button', { name: 'Install update' })) as HTMLButtonElement;
    expect(install.disabled).toBe(true);
    expect(
      await screen.findByText('A clean, scan, guard or update is running. Wait for it to finish, then install the update.'),
    ).toBeTruthy();
    await act(async () => {
      resolveScan?.(out(fixture));
    });
  });

  it('sends localized guard notification and tray templates to the shell', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await waitFor(() => expect(mockedApi.setNotificationStrings).toHaveBeenCalled());
    const english = mockedApi.setNotificationStrings.mock.calls.at(-1)?.[0] as Record<string, string>;
    expect(english.guardNotifyLowSpaceTitle).toBe('Space is getting low');
    expect(english.guardTrayLow).toBe('Poo - {free} free (low on space)');
    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await user.selectOptions(await screen.findByRole('combobox', { name: 'Language' }), 'pt-BR');
    await waitFor(() => {
      const latest = mockedApi.setNotificationStrings.mock.calls.at(-1)?.[0] as Record<string, string>;
      expect(latest.guardNotifyLowSpaceTitle).toBe('O espaço está acabando');
    });
  });

  it('reloads the cached report, history and schedules after a guard report change', async () => {
    const user = userEvent.setup();
    let reportHandler: (() => void) | undefined;
    mockedApi.onReportChanged.mockImplementation((handler) => {
      reportHandler = handler;
      return Promise.resolve(() => {});
    });
    render(<App initialLocale="en" />);
    await screen.findByText('58.08 GB free of 523.24 GB');
    await user.click(screen.getByRole('button', { name: 'History' }));
    await screen.findByText('1.2 GB');
    const historyCalls = mockedApi.listHistory.mock.calls.length;
    const reportCalls = mockedApi.readReport.mock.calls.length;
    act(() => reportHandler?.());
    await waitFor(() => expect(mockedApi.listHistory.mock.calls.length).toBeGreaterThan(historyCalls));
    expect(mockedApi.readReport.mock.calls.length).toBeGreaterThan(reportCalls);

    await user.click(screen.getByRole('button', { name: 'Settings' }));
    await user.click(await screen.findByRole('tab', { name: 'Schedules' }));
    await waitFor(() => expect(mockedApi.listSchedules).toHaveBeenCalled());
    const scheduleCalls = mockedApi.listSchedules.mock.calls.length;
    act(() => reportHandler?.());
    await waitFor(() => expect(mockedApi.listSchedules.mock.calls.length).toBeGreaterThan(scheduleCalls));
  });

  it('surfaces not-configured builds clearly and keeps the read-only CLI check', async () => {
    const user = userEvent.setup();
    mockedApi.checkAppUpdate.mockResolvedValue({
      status: 'notConfigured',
      currentVersion: '0.1.0',
      version: null,
      notes: null,
      message: 'not configured',
    });
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Check for updates' }));
    expect(await screen.findByText(/not configured for automatic updates/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Install update' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Check CLI updates' }));
    expect(await screen.findByText(/poo 0.2.0 is available/)).toBeTruthy();
    expect(mockedApi.checkUpdates).toHaveBeenCalled();
  });

  it('uses the native folder picker for dev folders', async () => {
    const user = userEvent.setup();
    mockedApi.pickFolder.mockResolvedValue('D:\\picked');
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Browse…' }));
    await waitFor(() => expect(mockedApi.pickFolder).toHaveBeenCalledWith('Add folder'));
    expect((screen.getByLabelText('Add folder') as HTMLInputElement).value).toBe('D:\\picked');
  });

  it('installs the bundled CLI in the terminal from settings', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Install command-line tool' }));
    await waitFor(() => expect(mockedApi.installTerminalCli).toHaveBeenCalled());
    expect(await screen.findByText('Installed. Open a new terminal and type poo.')).toBeTruthy();
  });

  it('leaves a separate poo install alone instead of offering the bundled one', async () => {
    const user = userEvent.setup();
    mockedApi.terminalCliStatus.mockResolvedValue({
      state: 'separate',
      path: 'C:\\Tools\\poo-cli\\bin\\poo.exe',
    });
    await openView(user, 'Settings');
    expect(await screen.findByText(/already installed at C:\\Tools\\poo-cli\\bin\\poo\.exe/)).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Install command-line tool' })).toBeNull();
  });

  it('shows an already-installed terminal CLI without the install button', async () => {
    const user = userEvent.setup();
    mockedApi.terminalCliStatus.mockResolvedValue({ state: 'installed', path: 'C:/Poo/bin/poo.exe' });
    await openView(user, 'Settings');
    expect(await screen.findByText('Installed. Open a new terminal and type poo.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Install command-line tool' })).toBeNull();
  });

  it('explains when the build has no bundled CLI', async () => {
    const user = userEvent.setup();
    mockedApi.terminalCliStatus.mockResolvedValue({ state: 'unavailable', path: null });
    await openView(user, 'Settings');
    expect(await screen.findByText('This build has no bundled CLI.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Install command-line tool' })).toBeNull();
  });

  it('keeps the install button available after an install error', async () => {
    const user = userEvent.setup();
    mockedApi.installTerminalCli.mockRejectedValueOnce(new PooError({ kind: 'error', message: 'install failed' }));
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Install command-line tool' }));
    expect(await screen.findByText('install failed')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Install command-line tool' })).toBeTruthy();
  });

  it('disables the install button while the install is running', async () => {
    const user = userEvent.setup();
    let resolveInstall: (value: { state: 'installed'; path: string }) => void = () => {};
    mockedApi.installTerminalCli.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveInstall = resolve;
      }),
    );
    await openView(user, 'Settings');
    await user.click(await screen.findByRole('button', { name: 'Install command-line tool' }));
    const working = await screen.findByRole('button', { name: 'Working…' });
    expect((working as HTMLButtonElement).disabled).toBe(true);
    resolveInstall({ state: 'installed', path: 'C:/Poo/bin/poo.exe' });
    expect(await screen.findByText('Installed. Open a new terminal and type poo.')).toBeTruthy();
  });

  it('confirms cleaning settings and safety list changes', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Cleaning' }));
    expect(await screen.findByText('C:\\Users\\dev\\keep')).toBeTruthy();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Schedules and the low-disk guard clean' }), 'warm');
    const tierDialog = await screen.findByRole('dialog', { name: 'Save this setting?' });
    await user.click(within(tierDialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(mockedApi.setConfig).toHaveBeenCalledWith('safety.auto_max_tier', 'warm'));

    const hot = screen.getByLabelText('Schedules and the low-disk guard clean');
    expect(hot).toBeTruthy();
    const numberInputs = screen.getAllByRole('spinbutton') as HTMLInputElement[];
    await user.clear(numberInputs[0]);
    await user.type(numberInputs[0], '30');
    await user.click(screen.getAllByRole('button', { name: 'Save changes' })[0]);
    const scanDialog = await screen.findByRole('dialog', { name: 'Save cleaning settings?' });
    await user.click(within(scanDialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(mockedApi.setConfig).toHaveBeenCalledWith('scan.hot_minutes', '30'));

    const addInput = screen.getByLabelText('Add to Disposable');
    await user.type(addInput, 'bucket:deps');
    await user.click(screen.getAllByRole('button', { name: 'Add' }).at(-1)!);
    const safetyDialog = await screen.findByRole('dialog', { name: 'Add to safety list?' });
    await user.click(within(safetyDialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(mockedApi.editSafetyList).toHaveBeenCalledWith('disposable', 'bucket:deps', true));
  });

  it('manages schedules, presets, the guard and the scheduler task with confirmations', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Schedules' }));
    expect(await screen.findByText('nightly')).toBeTruthy();
    expect(screen.getByText(/freed 1 MB/)).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Install scheduler' }));
    const installDialog = await screen.findByRole('dialog', { name: 'Install the Windows scheduler task?' });
    await user.click(within(installDialog).getByRole('button', { name: 'Install' }));
    await waitFor(() => expect(mockedApi.installScheduler).toHaveBeenCalled());

    await user.click(screen.getByRole('button', { name: 'Add quick' }));
    const addDialog = await screen.findByRole('dialog', { name: 'Add schedule quick?' });
    await user.click(within(addDialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(mockedApi.addSchedulePreset).toHaveBeenCalledWith('quick'));

    const runButtons = screen.getAllByRole('button', { name: 'Run now' });
    await user.click(runButtons[0]);
    const runDialog = await screen.findByRole('dialog', { name: 'Run schedule nightly now?' });
    await user.click(within(runDialog).getByRole('button', { name: 'Run now' }));
    await waitFor(() =>
      expect(mockedApi.runSchedule).toHaveBeenCalledWith(
        'nightly',
        false,
        expect.objectContaining({ runId: expect.any(String) }),
      ),
    );

    await user.click(screen.getByRole('button', { name: 'Show log' }));
    expect(await screen.findByText(/nightly: ran/)).toBeTruthy();
  });

  it('installs hooks and integrations and toggles rules only after confirmation', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Hooks & agents' }));
    expect((await screen.findAllByText('Claude Code')).length).toBeGreaterThan(0);
    await user.click(screen.getAllByRole('button', { name: 'Install' })[0]);
    const integrationDialog = await screen.findByRole('dialog', { name: 'Install for Claude Code?' });
    await user.click(within(integrationDialog).getByRole('button', { name: 'Install' }));
    await waitFor(() => expect(mockedApi.installIntegration).toHaveBeenCalledWith('claude'));

    await user.click(screen.getAllByRole('button', { name: 'Install' })[1]);
    const hookDialog = await screen.findByRole('dialog', { name: 'Install hook for Claude Code?' });
    await user.click(within(hookDialog).getByRole('button', { name: 'Install' }));
    await waitFor(() => expect(mockedApi.installHook).toHaveBeenCalledWith('claude'));

    await user.click(screen.getByRole('tab', { name: 'Rules' }));
    expect(await screen.findByText('Rust target')).toBeTruthy();
    await user.click(screen.getByRole('checkbox', { name: 'Enable Rust target' }));
    const ruleDialog = await screen.findByRole('dialog', { name: 'Disable Rust target?' });
    await user.click(within(ruleDialog).getByRole('button', { name: 'Disable' }));
    await waitFor(() => expect(mockedApi.toggleRule).toHaveBeenCalledWith('rust.target', false));
  });

  it('refreshes the scheduler task state after adding a preset and states the task effect in the dialog', async () => {
    const user = userEvent.setup();
    let installed = false;
    mockedApi.listSchedules.mockImplementation(async () =>
      out({
        schedules: installed
          ? [
              ...schedules.schedules,
              {
                schedule: {
                  id: 'quick',
                  plan: 'quick',
                  every: '6h',
                  at: null,
                  when_free_below: null,
                  target_free: null,
                  max_bytes: null,
                  enabled: true,
                  notify: true,
                },
                last_run: null,
                next_run: null,
              },
            ]
          : schedules.schedules,
        agent_installed: installed,
        agent_loaded: installed,
        last_tick: null,
      }),
    );
    mockedApi.addSchedulePreset.mockImplementation(async () => {
      installed = true;
      return out({ ok: true });
    });
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Schedules' }));
    expect(await screen.findByText('nightly')).toBeTruthy();
    expect(screen.getByText(/The scheduler task is not installed/)).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Add quick' }));
    const addDialog = await screen.findByRole('dialog', { name: 'Add schedule quick?' });
    expect(within(addDialog).getByText(/installs or updates the Windows Task Scheduler task/)).toBeTruthy();
    await user.click(within(addDialog).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(mockedApi.addSchedulePreset).toHaveBeenCalledWith('quick'));
    expect(await screen.findByText('The scheduler task is installed and running.')).toBeTruthy();
    expect(mockedApi.listSchedules).toHaveBeenCalledTimes(2);
  });

  it('enables a disabled guard with the chosen thresholds', async () => {
    const user = userEvent.setup();
    mockedApi.listSchedules.mockResolvedValue(
      out({
        schedules: [
          {
            schedule: {
              id: 'guard',
              plan: 'stale',
              every: '15m',
              at: null,
              when_free_below: '10G',
              target_free: '50G',
              max_bytes: null,
              enabled: false,
              notify: true,
            },
            last_run: null,
            next_run: null,
          },
        ],
        agent_installed: false,
        agent_loaded: false,
        last_tick: null,
      }),
    );
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Schedules' }));
    const enable = await screen.findByRole('button', { name: 'Enable guard' });
    await user.click(enable);
    const dialog = await screen.findByRole('dialog', { name: 'Save the low-disk guard?' });
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(mockedApi.setGuard).toHaveBeenCalledWith(true, '10G', '50G'));
  });

  it('lets a running schedule run be stopped cooperatively', async () => {
    const user = userEvent.setup();
    const pending: { finish?: () => void } = {};
    mockedApi.runSchedule.mockImplementation(
      (_id: string, _dryRun?: boolean, opts?: { runId?: string }) =>
        new Promise<PooOutput>((resolve) => {
          pending.finish = () => resolve(out({ status: 'ran' }));
          expect(opts?.runId).toEqual(expect.any(String));
        }),
    );
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Schedules' }));
    const runButtons = await screen.findAllByRole('button', { name: 'Run now' });
    await user.click(runButtons[0]);
    const dialog = await screen.findByRole('dialog', { name: 'Run schedule nightly now?' });
    await user.click(within(dialog).getByRole('button', { name: 'Run now' }));
    const stop = await within(dialog).findByRole('button', { name: 'Stop after this item' });
    await user.click(stop);
    await waitFor(() => expect(mockedApi.cancel).toHaveBeenCalledWith(expect.any(String)));
    pending.finish?.();
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('rejects invalid scan drafts before sending any config command', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Cleaning' }));
    const numberInputs = (await screen.findAllByRole('spinbutton')) as HTMLInputElement[];
    await user.clear(numberInputs[0]);
    await user.type(numberInputs[0], '1');
    await user.click(screen.getAllByRole('button', { name: 'Save changes' })[0]);
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('not valid for');
    expect(screen.queryByRole('dialog', { name: 'Save cleaning settings?' })).toBeNull();
    expect(mockedApi.setConfig).not.toHaveBeenCalled();
    expect(mockedApi.setConfigs).not.toHaveBeenCalled();
  });

  it('saves multi-setting scan changes in one validated batch', async () => {
    const user = userEvent.setup();
    await openView(user, 'Settings');
    await user.click(screen.getByRole('tab', { name: 'Cleaning' }));
    const numberInputs = (await screen.findAllByRole('spinbutton')) as HTMLInputElement[];
    await user.clear(numberInputs[0]);
    await user.type(numberInputs[0], '30');
    await user.clear(numberInputs[1]);
    await user.type(numberInputs[1], '14');
    await user.click(screen.getAllByRole('button', { name: 'Save changes' })[0]);
    const dialog = await screen.findByRole('dialog', { name: 'Save cleaning settings?' });
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    await waitFor(() =>
      expect(mockedApi.setConfigs).toHaveBeenCalledWith([
        { key: 'scan.hot_minutes', value: '30' },
        { key: 'scan.warm_days', value: '14' },
      ]),
    );
    expect(mockedApi.setConfig).not.toHaveBeenCalled();
  });

  it('reloads saved settings when a batch save fails midway', async () => {
    const user = userEvent.setup();
    mockedApi.setConfigs.mockRejectedValue(new PooError({ kind: 'error', message: 'disk full' }));
    await openView(user, 'Settings');
    const readsBefore = mockedApi.readConfig.mock.calls.length;
    await user.click(screen.getByRole('tab', { name: 'Cleaning' }));
    const numberInputs = (await screen.findAllByRole('spinbutton')) as HTMLInputElement[];
    await user.clear(numberInputs[0]);
    await user.type(numberInputs[0], '30');
    await user.clear(numberInputs[1]);
    await user.type(numberInputs[1], '14');
    await user.click(screen.getAllByRole('button', { name: 'Save changes' })[0]);
    const dialog = await screen.findByRole('dialog', { name: 'Save cleaning settings?' });
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('disk full');
    expect(alert.textContent).toContain('Some settings may not have changed');
    await waitFor(() => expect(mockedApi.readConfig.mock.calls.length).toBeGreaterThan(readsBefore));
    expect((screen.getAllByRole('spinbutton')[0] as HTMLInputElement).value).toBe('60');
  });

  it('shows an error when the login item cannot be read', async () => {
    const user = userEvent.setup();
    mockedApi.getLoginItem.mockRejectedValue(new PooError({ kind: 'error', message: 'access denied' }));
    await openView(user, 'Settings');
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('access denied');
    expect((screen.getByRole('checkbox', { name: 'Open at login' }) as HTMLInputElement).disabled).toBe(true);
  });
});

describe('Onboarding', () => {
  const setupIncomplete = { setup: { completed_at: null, by: null, notes: null } };

  function routineSchedule(
    id: string,
    enabled: boolean,
    extra: Record<string, unknown> = {},
  ) {
    return {
      schedule: {
        id,
        plan: id === 'nightly' ? 'stale' : 'stale',
        every: id === 'guard' ? '15m' : '1d',
        at: id === 'nightly' ? '03:30' : null,
        when_free_below: id === 'guard' ? '5G' : null,
        target_free: id === 'guard' ? '20G' : null,
        max_bytes: null,
        enabled,
        notify: true,
        ...extra,
      },
      last_run: null,
      next_run: null,
    };
  }

  it('walks folders, routines and setup completion before scanning', async () => {
    const user = userEvent.setup();
    mockedApi.readConfig.mockResolvedValue(out(config(setupIncomplete)));
    mockedApi.listSchedules.mockResolvedValue(out({ schedules: [], agent_installed: false, agent_loaded: false, last_tick: null }));
    render(<App initialLocale="en" />);
    expect(await screen.findByRole('heading', { name: 'Welcome to Poo' })).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Get started' }));
    expect(await screen.findByRole('heading', { name: 'Where your code lives' })).toBeTruthy();
    expect(await screen.findByText('~/dev')).toBeTruthy();

    mockedApi.addRoot.mockRejectedValueOnce(new PooError({ kind: 'invalid', message: 'Enter a folder path like C:\\Users\\you\\dev.' }));
    await user.type(screen.getByLabelText('Add folder'), 'relative\\path');
    await user.click(screen.getByRole('button', { name: 'Add' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Enter a folder path');
    expect(mockedApi.addRoot).toHaveBeenCalledWith('relative\\path');

    await user.clear(screen.getByLabelText('Add folder'));
    await user.type(screen.getByLabelText('Add folder'), 'D:\\code');
    await user.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(mockedApi.addRoot).toHaveBeenCalledWith('D:\\code'));

    await user.click(screen.getByRole('button', { name: 'Remove' }));
    const removeDialog = await screen.findByRole('dialog', { name: 'Remove this dev folder?' });
    await user.click(within(removeDialog).getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(mockedApi.removeRoot).toHaveBeenCalledWith('~/dev'));

    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByRole('heading', { name: 'Keep it tidy' })).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    const routinesDialog = await screen.findByRole('dialog', { name: 'Save routine cleanups?' });
    expect(within(routinesDialog).getByText(/installs or updates the Windows Task Scheduler task/)).toBeTruthy();
    await user.click(within(routinesDialog).getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(mockedApi.addSchedulePreset).toHaveBeenCalledWith('nightly'));
    expect(mockedApi.setGuard).toHaveBeenCalledWith(true, '5G', '20G');
    expect(await screen.findByRole('heading', { name: "You're set" })).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Finish & scan' }));
    await waitFor(() => expect(mockedApi.completeSetup).toHaveBeenCalled());
    await waitFor(() => expect(mockedApi.runScan).toHaveBeenCalled());
  });

  it('refreshes routines after Back and disables schedules toggled off', async () => {
    const user = userEvent.setup();
    mockedApi.readConfig.mockResolvedValue(out(config(setupIncomplete)));
    const state: ReturnType<typeof routineSchedule>[] = [];
    let agentInstalled = false;
    mockedApi.listSchedules.mockImplementation(async () =>
      out({ schedules: state, agent_installed: agentInstalled, agent_loaded: agentInstalled, last_tick: null }),
    );
    mockedApi.addSchedulePreset.mockImplementation(async (preset: string) => {
      state.push(routineSchedule(preset, true));
      agentInstalled = true;
      return out({ ok: true });
    });
    mockedApi.setGuard.mockImplementation(async (enabled: boolean, below: string, target: string) => {
      const existing = state.find((entry) => entry.schedule.id === 'guard');
      if (existing) {
        existing.schedule.enabled = enabled;
        existing.schedule.when_free_below = below;
        existing.schedule.target_free = target;
      } else {
        state.push(routineSchedule('guard', enabled, { when_free_below: below, target_free: target }));
      }
      agentInstalled = enabled;
      return out({ ok: true });
    });
    mockedApi.disableSchedule.mockImplementation(async (id: string) => {
      const entry = state.find((item) => item.schedule.id === id);
      if (entry) entry.schedule.enabled = false;
      agentInstalled = state.some((item) => item.schedule.enabled);
      return out({ ok: true });
    });
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Welcome to Poo' });
    await user.click(screen.getByRole('button', { name: 'Get started' }));
    await screen.findByRole('heading', { name: 'Where your code lives' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: 'Keep it tidy' });
    await waitFor(() =>
      expect((screen.getByRole('checkbox', { name: /Nightly cleanup/ }) as HTMLInputElement).checked).toBe(true),
    );
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    let dialog = await screen.findByRole('dialog', { name: 'Save routine cleanups?' });
    await user.click(within(dialog).getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(mockedApi.setGuard).toHaveBeenCalledWith(true, '5G', '20G'));
    await screen.findByRole('heading', { name: "You're set" });

    await user.click(screen.getByRole('button', { name: 'Back' }));
    await screen.findByRole('heading', { name: 'Keep it tidy' });
    await waitFor(() =>
      expect((screen.getByRole('checkbox', { name: /Nightly cleanup/ }) as HTMLInputElement).checked).toBe(true),
    );
    await user.click(screen.getByRole('checkbox', { name: /Nightly cleanup/ }));
    await user.click(screen.getByRole('checkbox', { name: /Low-disk guard/ }));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    dialog = await screen.findByRole('dialog', { name: 'Save routine cleanups?' });
    expect(within(dialog).getByText(/Nightly cleanup: Disable/)).toBeTruthy();
    expect(within(dialog).getByText(/Low-disk guard: Disable/)).toBeTruthy();
    expect(within(dialog).getByText(/removes the Windows Task Scheduler task/)).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(mockedApi.disableSchedule).toHaveBeenCalledWith('nightly'));
    expect(mockedApi.disableSchedule).toHaveBeenCalledWith('guard');
    expect(mockedApi.setGuard).toHaveBeenCalledTimes(1);
    expect(agentInstalled).toBe(false);
  });

  it('enables a disabled guard without overwriting custom thresholds', async () => {
    const user = userEvent.setup();
    mockedApi.readConfig.mockResolvedValue(out(config(setupIncomplete)));
    const state = [
      routineSchedule('guard', false, { when_free_below: '10G', target_free: '50G' }),
    ];
    mockedApi.listSchedules.mockImplementation(async () =>
      out({ schedules: state, agent_installed: false, agent_loaded: false, last_tick: null }),
    );
    mockedApi.enableSchedule.mockImplementation(async (id: string) => {
      const entry = state.find((item) => item.schedule.id === id);
      if (entry) entry.schedule.enabled = true;
      return out({ ok: true });
    });
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Welcome to Poo' });
    await user.click(screen.getByRole('button', { name: 'Get started' }));
    await screen.findByRole('heading', { name: 'Where your code lives' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: 'Keep it tidy' });
    await waitFor(() =>
      expect((screen.getByRole('checkbox', { name: /Low-disk guard/ }) as HTMLInputElement).checked).toBe(false),
    );
    await user.click(screen.getByRole('checkbox', { name: /Low-disk guard/ }));
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    const dialog = await screen.findByRole('dialog', { name: 'Save routine cleanups?' });
    expect(within(dialog).getByText(/Low-disk guard: Enable/)).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: 'Continue' }));
    await waitFor(() => expect(mockedApi.enableSchedule).toHaveBeenCalledWith('guard'));
    expect(mockedApi.setGuard).not.toHaveBeenCalled();
    expect(state[0].schedule.when_free_below).toBe('10G');
    expect(state[0].schedule.target_free).toBe('50G');
  });

  it('starts a scan on entering Ready when there is no report', async () => {
    const user = userEvent.setup();
    mockedApi.readConfig.mockResolvedValue(out(config(setupIncomplete)));
    mockedApi.readReport.mockResolvedValue(null);
    mockedApi.listSchedules.mockResolvedValue(
      out({ schedules: [], agent_installed: false, agent_loaded: false, last_tick: null }),
    );
    let resolveScan: ((value: PooOutput) => void) | null = null;
    mockedApi.runScan.mockImplementation(
      () =>
        new Promise<PooOutput>((resolve) => {
          resolveScan = resolve;
        }),
    );
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Welcome to Poo' });
    expect(mockedApi.runScan).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: 'Get started' }));
    await screen.findByRole('heading', { name: 'Where your code lives' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: 'Keep it tidy' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    const dialog = await screen.findByRole('dialog', { name: 'Save routine cleanups?' });
    await user.click(within(dialog).getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: "You're set" });
    await waitFor(() => expect(mockedApi.runScan).toHaveBeenCalledTimes(1));
    expect(await screen.findByText(/Poo is looking through your folders/)).toBeTruthy();
    await act(async () => {
      resolveScan?.(out(fixture));
    });
    expect(await screen.findByText(/projects, .*items found/)).toBeTruthy();
  });

  it('can be skipped without saving setup', async () => {
    const user = userEvent.setup();
    mockedApi.readConfig.mockResolvedValue(out(config(setupIncomplete)));
    render(<App initialLocale="en" />);
    expect(await screen.findByRole('heading', { name: 'Welcome to Poo' })).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Skip setup' }));
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Welcome to Poo' })).toBeNull());
    expect(mockedApi.completeSetup).not.toHaveBeenCalled();
  });
});
