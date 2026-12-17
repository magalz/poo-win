import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import fixture from '../fixtures/report.json';
import { browseItems, DEFAULT_BROWSE_FILTER } from '../browse';
import { parseReport } from '../model';
import type { PooOutput } from '../api';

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
import { api } from '../api';

const mockedApi = vi.mocked(api);
const report = parseReport(fixture);
const FIXED_NOW = (fixture.scanned_at + 120) * 1000;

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
  mockedApi.runScan.mockImplementation((opts?: { runId?: string }): Promise<PooOutput> =>
    Promise.resolve({ runId: opts?.runId ?? 'run', code: 0, stdout: JSON.stringify(fixture), parsed: fixture }),
  );
  mockedApi.runPlanPreview.mockResolvedValue({ runId: 'plan', code: 0, stdout: '{}', parsed: {} });
  mockedApi.runClean.mockResolvedValue({ runId: 'clean', code: 0, stdout: '{}', parsed: {} });
  mockedApi.cancel.mockResolvedValue(true);
  mockedApi.openPath.mockResolvedValue(undefined);
});

async function openBrowse(user: ReturnType<typeof userEvent.setup>) {
  const view = render(<App initialLocale="en" />);
  await screen.findByText(/free of/);
  await user.click(screen.getByRole('button', { name: 'Browse' }));
  await screen.findByRole('heading', { name: 'Browse', level: 1 });
  await screen.findByRole('searchbox', { name: 'Search items by name or path' });
  return view;
}

function rowNames(container: HTMLElement): string[] {
  return [...container.querySelectorAll('.browse-row .row-name')].map((el) => el.textContent ?? '');
}

function rowFor(container: HTMLElement, name: string): HTMLElement {
  const row = [...container.querySelectorAll('.browse-row')].find((el) =>
    [...el.querySelectorAll('.row-name')].some((n) => n.textContent === name),
  );
  if (!row) throw new Error(`no row named ${name}`);
  return row as HTMLElement;
}

describe('Browse', () => {
  it('lists cleanable items, hides report-only items and keeps the inspector empty at first', async () => {
    const user = userEvent.setup();
    const { container } = await openBrowse(user);

    await waitFor(() => expect(container.querySelectorAll('.browse-row')).toHaveLength(8));
    expect(screen.getAllByText('Rust cache').length).toBeGreaterThan(0);
    expect(screen.queryByText('Photos Library')).toBeNull();
    expect(screen.getByText('No item selected')).toBeTruthy();
    expect(screen.getAllByText(/8 items · 19.72 GB/).length).toBeGreaterThan(0);
  });

  it('filters by search text, status chip and bucket', async () => {
    const user = userEvent.setup();
    const { container } = await openBrowse(user);
    const search = screen.getByRole('searchbox', { name: 'Search items by name or path' });

    await user.type(search, 'cargo');
    expect(rowNames(container)).toEqual(['Rust cache']);

    await user.clear(search);
    await user.click(screen.getByRole('button', { name: 'In use' }));
    expect(rowNames(container)).toEqual(['target']);

    await user.click(screen.getByRole('button', { name: 'In use' }));
    await user.selectOptions(screen.getByRole('combobox', { name: 'Bucket' }), 'deps');
    expect(rowNames(container)).toEqual(['node_modules']);

    await user.selectOptions(screen.getByRole('combobox', { name: 'Bucket' }), '');
    await user.type(search, 'nothing matches this');
    expect(container.querySelectorAll('.browse-row')).toHaveLength(0);
    expect(screen.getByRole('heading', { name: 'Nothing matches these filters' })).toBeTruthy();
    await user.click(screen.getByRole('button', { name: 'Show Everything' }));
    expect(container.querySelectorAll('.browse-row')).toHaveLength(8);
  });

  it('sorts by age, tier and name through the toolbar selects', async () => {
    const user = userEvent.setup();
    const { container } = await openBrowse(user);
    await user.selectOptions(screen.getByRole('combobox', { name: 'Group by' }), 'none');
    const sort = screen.getByRole('combobox', { name: 'Sort by' });
    const expected = (sortValue: 'age' | 'tier' | 'name' | 'size') => {
      const result = browseItems(report, {
        ...DEFAULT_BROWSE_FILTER,
        statuses: [],
        sort: sortValue,
        grouping: 'none',
      });
      return result.items.map((item) => item.name);
    };

    await user.selectOptions(sort, 'age');
    expect(rowNames(container)).toEqual(expected('age'));
    expect(rowNames(container)[0]).toBe('data');

    await user.selectOptions(sort, 'tier');
    expect(rowNames(container)).toEqual(expected('tier'));
    expect(rowNames(container)[0]).toBe('logs');

    await user.selectOptions(sort, 'name');
    expect(rowNames(container)).toEqual(expected('name'));
    expect(rowNames(container)[0]).toBe('.next');

    await user.selectOptions(sort, 'size');
    expect(rowNames(container)[0]).toBe('target');
  });

  it('opens the inspector for a row and shows details, reveal and selection', async () => {
    const user = userEvent.setup();
    const { container } = await openBrowse(user);

    const row = rowFor(container, 'Rust cache');
    await user.click(within(row).getByRole('button', { name: /Rust cache/ }));

    const inspector = screen.getByRole('complementary', { name: 'Inspector' });
    expect(within(inspector).getByRole('heading', { name: 'Rust cache' })).toBeTruthy();
    expect(within(inspector).getByText('~\\AppData\\Local\\cargo')).toBeTruthy();
    expect(within(inspector).getByText('cargo fetch')).toBeTruthy();
    expect(within(inspector).getByText('Regrows within days')).toBeTruthy();
    expect(within(inspector).getByText('41,000')).toBeTruthy();
    expect(within(inspector).getByText('registry')).toBeTruthy();

    await user.click(within(inspector).getByRole('button', { name: 'Show in Explorer' }));
    await waitFor(() => expect(mockedApi.openPath).toHaveBeenCalledWith('C:\\Users\\dev\\AppData\\Local\\cargo'));

    await user.click(screen.getByRole('checkbox', { name: 'Select Rust cache' }));
    const selectionBar = screen.getByRole('region', { name: '1 selected' });
    expect(within(selectionBar).getByRole('button', { name: 'Clean selected (2.2 GB)…' })).toBeTruthy();
    await user.click(within(selectionBar).getByRole('button', { name: 'Deselect all' }));
    expect(screen.queryByRole('region', { name: '1 selected' })).toBeNull();
  });

  it('reports a refused open path as an error banner', async () => {
    const user = userEvent.setup();
    mockedApi.openPath.mockRejectedValue({ kind: 'not_found', message: 'That folder no longer exists.' });
    const { container } = await openBrowse(user);
    const row = rowFor(container, 'Rust cache');
    await user.click(within(row).getByRole('button', { name: /Rust cache/ }));
    const inspector = screen.getByRole('complementary', { name: 'Inspector' });
    await user.click(within(inspector).getByRole('button', { name: 'Show in Explorer' }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('That folder no longer exists.');
  });
});
