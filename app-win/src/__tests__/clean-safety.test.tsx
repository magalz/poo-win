import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import fixture from '../fixtures/report.json';
import { notInUseItems, parseReport } from '../model';
import type { PooOutput, RunCleanOptions, RunScanOptions } from '../api';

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

function stalePlanOutput(): PooOutput {
  const items = notInUseItems(report);
  const parsed = { plan: 'stale', name: 'Not in use', description: '', bytes: 11_720_000_000, count: 5, items };
  return { runId: 'plan', code: 0, stdout: JSON.stringify(parsed), parsed };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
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
  mockedApi.runScan.mockImplementation((opts?: RunScanOptions): Promise<PooOutput> =>
    Promise.resolve({ runId: opts?.runId ?? 'run', code: 0, stdout: JSON.stringify(fixture), parsed: fixture }),
  );
  mockedApi.runPlanPreview.mockResolvedValue(stalePlanOutput());
  mockedApi.runClean.mockResolvedValue({ runId: 'clean', code: 0, stdout: '{}', parsed: {} });
  mockedApi.cancel.mockResolvedValue(true);
  mockedApi.openPath.mockResolvedValue(undefined);
});

async function openStaleDialog(user: ReturnType<typeof userEvent.setup>) {
  render(<App initialLocale="en" />);
  await screen.findByRole('heading', { name: 'Overview' });
  await user.click(await screen.findByRole('button', { name: /Clean Not in Use…/ }));
  return screen.findByRole('dialog', { name: 'Clean Not in use?' });
}

describe('CleanDialog safety', () => {
  it('keeps selection mode at safe by default and requires mode choice plus acknowledgement for dangerous', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });

    await user.click(screen.getByRole('checkbox', { name: 'Select data' }));
    await user.click(screen.getByRole('checkbox', { name: 'Select logs' }));
    await user.click(screen.getByRole('button', { name: /Clean selected/ }));

    const dialog = await screen.findByRole('dialog', { name: 'Clean selected items?' });
    expect((within(dialog).getByRole('radio', { name: 'Only safe items' }) as HTMLInputElement).checked).toBe(true);
    expect((within(dialog).getByRole('radio', { name: 'Also include protected items' }) as HTMLInputElement).checked).toBe(false);
    expect(within(dialog).getByText(/Deleted folders skip the Trash/)).toBeTruthy();
    expect(within(dialog).getByText("Holds data Poo can't recreate")).toBeTruthy();
    expect(within(dialog).getByText('Backed up 3 config files before removing')).toBeTruthy();
    expect(within(dialog).getByText('Skipped in this mode')).toBeTruthy();

    const clean = within(dialog).getByRole('button', { name: 'Clean' }) as HTMLButtonElement;
    expect(clean.disabled).toBe(false);

    await user.click(within(dialog).getByRole('radio', { name: 'Also include protected items' }));
    const dangerClean = within(dialog).getByRole('button', { name: 'Clean' }) as HTMLButtonElement;
    expect(dangerClean.disabled).toBe(true);
    expect(within(dialog).getByText(/Also cleans protected items/)).toBeTruthy();

    const ack = within(dialog).getByRole('checkbox', {
      name: 'I understand these items may hold work, data or running builds',
    });
    await user.click(ack);
    expect((within(dialog).getByRole('button', { name: 'Clean' }) as HTMLButtonElement).disabled).toBe(false);

    await user.click(within(dialog).getByRole('button', { name: 'Clean' }));
    await waitFor(() => expect(mockedApi.runClean).toHaveBeenCalled());
    const call = mockedApi.runClean.mock.calls[0][0] as RunCleanOptions;
    expect(call).toEqual(
      expect.objectContaining({
        plan: undefined,
        mode: 'dangerous',
        dryRun: false,
        ids: expect.arrayContaining(['other:ledger-data', 'junk:logs']),
      }),
    );
  });

  it('disables Clean and Dry run while the plan preview is loading', async () => {
    const user = userEvent.setup();
    const pending = deferred<PooOutput>();
    mockedApi.runPlanPreview.mockReturnValue(pending.promise);
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    await user.click(await screen.findByRole('button', { name: /Clean Not in Use…/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Clean Not in use?' });

    expect((within(dialog).getByRole('button', { name: 'Dry run' }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(dialog).getByRole('button', { name: 'Clean' }) as HTMLButtonElement).disabled).toBe(true);
    expect(within(dialog).getByText('Loading what this plan would clean…')).toBeTruthy();

    await act(async () => {
      pending.resolve(stalePlanOutput());
    });
    await within(dialog).findByText('Rust cache');
    expect((within(dialog).getByRole('button', { name: 'Dry run' }) as HTMLButtonElement).disabled).toBe(false);
    expect((within(dialog).getByRole('button', { name: 'Clean' }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('fetches a deep plan preview again when a higher mode is chosen', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    const deepCard = screen.getByRole('article', { name: 'Deep clean' });
    await user.click(within(deepCard).getByRole('button', { name: 'Preview Deep clean' }));
    const dialog = await screen.findByRole('dialog', { name: 'Clean Deep clean?' });
    await within(dialog).findByText('Rust cache');
    expect(mockedApi.runPlanPreview).toHaveBeenCalledWith('deep', 'safe');
    expect((within(dialog).getByRole('radio', { name: 'Only safe items' }) as HTMLInputElement).checked).toBe(true);
    expect((within(dialog).getByRole('radio', { name: 'Also include items in use' }) as HTMLInputElement).checked).toBe(false);

    await user.click(within(dialog).getByRole('radio', { name: 'Also include items in use' }));
    await waitFor(() => expect(mockedApi.runPlanPreview).toHaveBeenLastCalledWith('deep', 'in-use'));
    await within(dialog).findByText('Rust cache');
    await waitFor(() =>
      expect(
        (within(dialog).getByRole('radio', { name: 'Also include items in use' }) as HTMLInputElement).checked,
      ).toBe(true),
    );
  });

  it('disables Clean and Dry run when the plan preview fails', async () => {
    const user = userEvent.setup();
    mockedApi.runPlanPreview.mockRejectedValue(
      new PooError({ kind: 'not_found', message: 'no plan `stale`', hint: 'run poo plan' }),
    );
    const dialog = await openStaleDialog(user);

    await within(dialog).findByText(/no plan `stale`/);
    expect((within(dialog).getByRole('button', { name: 'Dry run' }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(dialog).getByRole('button', { name: 'Clean' }) as HTMLButtonElement).disabled).toBe(true);
    expect(await screen.findByRole('alert')).toBeTruthy();
  });

  it('does not count would-clean dry-run results as failures', async () => {
    const user = userEvent.setup();
    mockedApi.runClean.mockResolvedValue({
      runId: 'dry',
      code: 0,
      stdout: '{}',
      parsed: {
        dry_run: true,
        freed_bytes: 420_000_000,
        cleaned: 1,
        skipped: 0,
        failed: 0,
        results: [{ id: 'junk:logs', path: 'C:\\logs', name: 'logs', status: 'would-clean', bytes: 420_000_000 }],
      },
    });
    const dialog = await openStaleDialog(user);
    await within(dialog).findByText('Rust cache');
    await user.click(within(dialog).getByRole('button', { name: 'Dry run' }));

    await within(dialog).findByText('Dry run complete: 1 items would free 420 MB. Nothing was removed.');
    expect(within(dialog).queryByText('would-clean')).toBeNull();
    expect(within(dialog).queryByText(/failed/)).toBeNull();
  });

  it('tolerates the minimal empty clean result shape', async () => {
    const user = userEvent.setup();
    mockedApi.runClean.mockResolvedValue({
      runId: 'empty',
      code: 0,
      stdout: '{"freed_bytes":0,"results":[]}',
      parsed: { freed_bytes: 0, results: [] },
    });
    const dialog = await openStaleDialog(user);
    await within(dialog).findByText('Rust cache');
    await user.click(within(dialog).getByRole('button', { name: 'Dry run' }));

    await within(dialog).findByText('Dry run complete: 0 items would free 0 KB. Nothing was removed.');
    expect(within(dialog).queryByText(/failed/)).toBeNull();
  });

  it('traps focus inside the dialog and restores it when closed', async () => {
    const user = userEvent.setup();
    render(<App initialLocale="en" />);
    await screen.findByRole('heading', { name: 'Overview' });
    const trigger = await screen.findByRole('button', { name: /Clean Not in Use…/ });
    trigger.focus();
    await user.click(trigger);
    const dialog = await screen.findByRole('dialog', { name: 'Clean Not in use?' });
    await within(dialog).findByText('Rust cache');
    expect(dialog.contains(document.activeElement)).toBe(true);

    for (let i = 0; i < 12; i += 1) {
      await user.tab();
      expect(dialog.contains(document.activeElement), `tab ${i}`).toBe(true);
    }

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });
});
