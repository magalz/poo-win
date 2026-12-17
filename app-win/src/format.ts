// Display formatting shared by the views. Byte sizes use decimal units, like the Swift app's
// ByteCountFormatter (.file) and the CLI.

import { translate } from './i18n';

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
export type Translator = (key: string, vars?: Record<string, string | number>) => string;
const english: Translator = (key, vars) => translate('en', key, vars);

/** "0 KB", "420 MB", "1.2 GB", "28.36 GB": decimal units with at most two decimals. */
export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes)) return '–';
  const n = Math.max(0, bytes);
  if (n === 0) return '0 KB';
  if (n < 1000) return `${Math.round(n)} B`;
  let unit = Math.min(Math.floor(Math.log10(n) / 3), UNITS.length - 1);
  let value = n / 1000 ** unit;
  let rounded = Number(value.toFixed(2));
  if (rounded >= 1000 && unit < UNITS.length - 1) {
    unit += 1;
    value = n / 1000 ** unit;
    rounded = Number(value.toFixed(2));
  }
  return `${rounded} ${UNITS[unit]}`;
}

/** Abbreviated relative age, localized through the `windows.age*` keys, or "–" when unknown. */
export function formatAge(
  lastUsedSeconds: number | null | undefined,
  nowMs: number = Date.now(),
  t: Translator = english,
): string {
  if (lastUsedSeconds === null || lastUsedSeconds === undefined || !Number.isFinite(lastUsedSeconds)) return '–';
  const diff = Math.max(0, Math.floor(nowMs / 1000 - lastUsedSeconds));
  if (diff < 60) return t('windows.ageJustNow');
  if (diff < 3600) return t('windows.ageMinutesAgo', { count: Math.floor(diff / 60) });
  if (diff < 86_400) return t('windows.ageHoursAgo', { count: Math.floor(diff / 3600) });
  if (diff < 7 * 86_400) return t('windows.ageDaysAgo', { count: Math.floor(diff / 86_400) });
  if (diff < 30 * 86_400) return t('windows.ageWeeksAgo', { count: Math.floor(diff / (7 * 86_400)) });
  if (diff < 365 * 86_400) return t('windows.ageMonthsAgo', { count: Math.floor(diff / (30 * 86_400)) });
  return t('windows.ageYearsAgo', { count: Math.floor(diff / (365 * 86_400)) });
}

/** Abbreviated duration for scan progress ("340ms", "2.1s", "1m 05s"). */
export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return '0ms';
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  const m = Math.floor(ms / 60_000);
  const s = Math.floor((ms % 60_000) / 1000);
  return `${m}m ${String(s).padStart(2, '0')}s`;
}

/** Replaces the user's home prefix with `~` and drops the Windows verbatim prefix for display. */
export function tildePath(path: string, home?: string | null): string {
  let out = path;
  if (out.startsWith('\\\\?\\UNC\\')) out = `\\\\${out.slice(8)}`;
  else if (out.startsWith('\\\\?\\')) out = out.slice(4);
  if (home) {
    const normalizedHome = home.replace(/[\\/]+$/, '');
    if (normalizedHome && out.toLowerCase().startsWith(normalizedHome.toLowerCase())) {
      return `~${out.slice(normalizedHome.length)}`;
    }
  }
  return out;
}

/** Last path segment for display ("atlas-api/target" -> "target"). */
export function baseName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '');
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}

/** Counts get one plural key per state, like the Swift app's "\(n) items". */
export function countLabel(t: (key: string, vars?: Record<string, string | number>) => string, n: number): string {
  return t(n === 1 ? 'windows.itemCount' : 'windows.itemsCount', { count: n });
}
