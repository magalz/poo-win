import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import fixture from '../fixtures/report.json';
import { parseReport, notInUseItems, type CleanResult } from '../model';
import type { PooOutput, RunCleanOptions, RunOptions } from '../api';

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
    },
  };
});

import App from '../App';
import { api, PooError } from '../api';

const mockedApi = vi.mocked(api);
const report = parseReport(fixture);
const FIXED_NOW = (fixture.scanned_at + 120) * 1000;

function cloneFixture(): typeof fixture {
  return JSON.parse(JSON.stringify(fixture)) as typeof fixture;
}

function planOutput(id: string): PooOutput {
  const items = notInUseItems(report);
  const parsed = { plan: id, name: 'Not in use', description: '', bytes: 11_720_000_000, count: 5, items };
  return { runId: 'plan', code: 0, stdout: JSON.stringify(parsed), parsed };
}

function defaultPlanPreview(id: string): Promise<PooOutput> {
  return Promise.resolve(planOutput(id));
}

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
  mockedApi.runScan.mockImplementation((opts?: RunOptions): Promise<PooOutput> =>
    Promise.resolve({ runId: opts?.runId ?? 'run', code: 0, stdout: JSON.stringify(fixture), parsed: fixture }),
  );
  mockedApi.runPlanPreview.mockImplementation((id: string): Promise<PooOutput> => defaultPlanPreview(id));
  mockedApi.runClean.mockResolvedValue({ runId: 'clean', code: 0, stdout: '{}', parsed: {} });
  mockedApi.cancel.mockResolvedValue(true);
  mockedApi.openPath.mockResolvedValue(undefined);
});

describe('Overview', () => {
  it('renders the cached report: free space, disk legend, plans and the clean button', async () => {
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    expect(await screen.findByText('58.08 GB free of 523.24 GB')).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Quick sweep' })).toBeTruthy();
    expect(screen.getByRole('heading', { level: 3, name: 'Not in use' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Deep clean' })).toBeTruthy();

    const staleCard = screen.getByRole('article', { name: 'Not in use' });
    expect(within(staleCard).getByText('11.72 GB')).toBeTruthy();
    expect(within(staleCard).getByText('5 items')).toBeTruthy();

    const cleanStale = screen.getByRole('button', { name: /Clean Not in Use…/ }) as HTMLButtonElement;
    expect(cleanStale.disabled).toBe(false);
    expect(cleanStale.textContent).toContain('11.72 GB');

    const previewButtons = ['Quick sweep', 'Not in use', 'Deep clean'].map(
      (name) => within(screen.getByRole('article', { name })).getByRole('button', { name: `Preview ${name}` }) as HTMLButtonElement,
    );
    expect(previewButtons.every((b) => !b.disabled)).toBe(true);
    const cleanButtons = ['Quick sweep', 'Not in use', 'Deep clean'].map(
      (name) =>
        within(screen.getByRole('article', { name })).getByRole('button', { name: /^Clean .*… / }) as HTMLButtonElement,
    );
    expect(cleanButtons.every((b) => !b.disabled)).toBe(true);

    expect(screen.getByText('Not in use · 11.72 GB')).toBeTruthy();
    expect(within(screen.getByRole('list', { name: /Not in use ·/ })).getAllByRole('button')).toHaveLength(5);
    expect(screen.getByText('Skipped 2 folders Poo can\'t read.')).toBeTruthy();
    expect(screen.queryByText(/poo walks the dev folders it found/)).toBeNull();
  });

  it('disables plan actions when a plan has nothing to clean', async () => {
    const emptyStale = cloneFixture();
    const stale = emptyStale.plans.find((p) => p.id === 'stale')!;
    stale.count = 0;
    stale.bytes = 0;
    mockedApi.readReport.mockResolvedValue(emptyStale);
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /Clean Not in Use…/ })).toBeNull();
    });
    expect(screen.getByText('Nothing to clean')).toBeTruthy();
    const staleCard = screen.getByRole('article', { name: 'Not in use' });
    expect((within(staleCard).getByRole('button', { name: 'Preview Not in use' }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(staleCard).getByRole('button', { name: /^Clean .*… Not in use$/ }) as HTMLButtonElement).disabled).toBe(true);
    const quickCard = screen.getByRole('article', { name: 'Quick sweep' });
    expect((within(quickCard).getByRole('button', { name: 'Preview Quick sweep' }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('opens the plan preview dialog and starts a dry run through the adapter', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    await user.click(screen.getByRole('button', { name: /Clean Not in Use…/ }));

    const dialog = await screen.findByRole('dialog', { name: 'Clean Not in use?' });
    expect(mockedApi.runPlanPreview).toHaveBeenCalledWith('stale', 'safe');
    await within(dialog).findByText('Rust cache');
    expect(dialog.querySelectorAll('.preview-list li')).toHaveLength(5);
    expect(within(dialog).queryByText('iOS 18.2 runtime')).toBeNull();

    await user.click(within(dialog).getByRole('button', { name: 'Dry run' }));
    await waitFor(() => {
      expect(mockedApi.runClean).toHaveBeenCalledWith(
        expect.objectContaining({
          plan: 'stale',
          mode: 'safe',
          dryRun: true,
          runId: expect.any(String),
        }),
      );
    });
  });

  it('shows a failed plan preview error in the banner', async () => {
    const user = userEvent.setup();
    mockedApi.runPlanPreview.mockRejectedValue(new PooError({ kind: 'not_found', message: 'no plan `stale`', hint: 'run poo plan' }));
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    await user.click(screen.getByRole('button', { name: /Clean Not in Use…/ }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('no plan `stale`');
    expect(alert.textContent).toContain('run poo plan');
  });

  it('streams clean progress, requests cooperative cancel and shows the canceled result', async () => {
    const user = userEvent.setup();
    let resolveClean: ((value: PooOutput) => void) | null = null;
    let cleanOpts: RunCleanOptions | undefined;
    mockedApi.runClean.mockImplementation((opts) => {
      cleanOpts = opts;
      return new Promise<PooOutput>((resolve) => {
        resolveClean = resolve;
      });
    });

    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    await user.click(screen.getByRole('button', { name: /Clean Not in Use…/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Clean Not in use?' });
    await within(dialog).findByText('Rust cache');
    await user.click(within(dialog).getByRole('button', { name: 'Clean' }));

    await waitFor(() => expect(cleanOpts).toBeDefined());
    expect(cleanOpts?.runId).toEqual(expect.any(String));
    expect(cleanOpts).toEqual(
      expect.objectContaining({ plan: 'stale', mode: 'safe', dryRun: false }),
    );

    act(() => {
      cleanOpts?.onStderrLine?.(
        JSON.stringify({ event: 'clean-progress', done: 1, total: 5, freed_bytes: 1_200_000_000, current: '.next', status: 'working' }),
      );
    });
    expect(await within(dialog).findByText('1 of 5 · 1.2 GB freed')).toBeTruthy();
    expect(within(dialog).getByText('.next')).toBeTruthy();

    const stop = within(dialog).getByRole('button', { name: 'Stop after this item' }) as HTMLButtonElement;
    expect(stop.disabled).toBe(false);
    await user.click(stop);
    await waitFor(() => expect(mockedApi.cancel).toHaveBeenCalledWith(cleanOpts?.runId));
    expect(await within(dialog).findByRole('button', { name: 'Stopping after the current item…' })).toBeTruthy();

    const result: CleanResult = {
      dry_run: false,
      freed_bytes: 1_200_000_000,
      cleaned: 1,
      skipped: 0,
      failed: 0,
      results: [{ id: 'build:next:orbit-web', path: 'x', name: '.next', status: 'cleaned', bytes: 1_200_000_000 }],
      cancelled: true,
    };
    await act(async () => {
      resolveClean?.({ runId: cleanOpts?.runId ?? 'run', code: 0, stdout: JSON.stringify(result), parsed: result });
    });
    expect(await within(dialog).findByText('Stopped after the current item. 1.2 GB freed before stopping.')).toBeTruthy();
    expect(within(dialog).getByText('4 items stayed because the clean was stopped.')).toBeTruthy();
    expect(within(dialog).getByText('Rust cache')).toBeTruthy();
    expect(within(dialog).queryByText('.next')).toBeNull();
    const close = within(dialog).getByRole('button', { name: 'Close' });
    await user.click(close);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(mockedApi.runScan).toHaveBeenCalled();
  });
});
