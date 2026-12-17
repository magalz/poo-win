import { describe, expect, it } from 'vitest';
import { baseName, countLabel, formatAge, formatBytes, formatDuration, tildePath } from '../format';
import { translate } from '../i18n';

describe('formatBytes', () => {
  it('uses decimal units with at most two decimals', () => {
    expect(formatBytes(0)).toBe('0 KB');
    expect(formatBytes(420)).toBe('420 B');
    expect(formatBytes(420_000_000)).toBe('420 MB');
    expect(formatBytes(1_200_000_000)).toBe('1.2 GB');
    expect(formatBytes(28_360_000_000)).toBe('28.36 GB');
    expect(formatBytes(58_075_271_168)).toBe('58.08 GB');
    expect(formatBytes(523_238_240_256)).toBe('523.24 GB');
    expect(formatBytes(1_000_000_000_000)).toBe('1 TB');
    expect(formatBytes(-5)).toBe('0 KB');
    expect(formatBytes(undefined)).toBe('–');
  });

  it('promotes values that round up to the next unit', () => {
    expect(formatBytes(999_999_999)).toBe('1 GB');
  });
});

describe('formatAge', () => {
  const now = 1_797_424_513 * 1000;
  it('uses abbreviated relative ages', () => {
    expect(formatAge(undefined, now)).toBe('–');
    expect(formatAge(null, now)).toBe('–');
    expect(formatAge(now / 1000 - 10, now)).toBe('just now');
    expect(formatAge(now / 1000 - 29 * 60, now)).toBe('29m ago');
    expect(formatAge(now / 1000 - 4 * 3600, now)).toBe('4h ago');
    expect(formatAge(now / 1000 - 3 * 86_400, now)).toBe('3d ago');
    expect(formatAge(now / 1000 - 14 * 86_400, now)).toBe('2w ago');
    expect(formatAge(now / 1000 - 45 * 86_400, now)).toBe('1mo ago');
    expect(formatAge(now / 1000 - 400 * 86_400, now)).toBe('1y ago');
  });

  it('treats future timestamps as just now', () => {
    expect(formatAge(now / 1000 + 500, now)).toBe('just now');
  });

  it('uses the active locale catalog when a translator is passed', () => {
    const pt = (key: string, vars?: Record<string, string | number>) => translate('pt-BR', key, vars);
    expect(formatAge(now / 1000 - 10, now, pt)).toBe('agora mesmo');
    expect(formatAge(now / 1000 - 4 * 3600, now, pt)).toBe('há 4h');
    expect(formatAge(now / 1000 - 400 * 86_400, now, pt)).toBe('há 1a');
    const de = (key: string, vars?: Record<string, string | number>) => translate('de', key, vars);
    expect(formatAge(now / 1000 - 29 * 60, now, de)).toBe('vor 29 Min.');
  });
});

describe('other formatters', () => {
  it('formats scan durations', () => {
    expect(formatDuration(340)).toBe('340ms');
    expect(formatDuration(2100)).toBe('2.1s');
    expect(formatDuration(65_000)).toBe('1m 05s');
  });

  it('shortens home paths and strips the Windows verbatim prefix', () => {
    expect(tildePath('\\\\?\\C:\\Users\\dev\\Projects\\app', 'C:\\Users\\dev')).toBe('~\\Projects\\app');
    expect(tildePath('\\\\?\\UNC\\server\\share\\dir', 'C:\\Users\\dev')).toBe('\\\\server\\share\\dir');
    expect(tildePath('C:\\Program Files\\Poo', 'C:\\Users\\dev')).toBe('C:\\Program Files\\Poo');
    expect(tildePath('C:\\Users\\dev', 'C:\\Users\\dev\\')).toBe('~');
  });

  it('extracts base names', () => {
    expect(baseName('C:\\Users\\dev\\Projects\\orbit-web\\node_modules')).toBe('node_modules');
    expect(baseName('C:\\Users\\dev\\Projects\\orbit-web\\')).toBe('orbit-web');
  });

  it('chooses singular and plural count labels', () => {
    const t = (key: string, vars?: Record<string, string | number>) =>
      key === 'windows.itemCount' ? `${vars?.count} item` : `${vars?.count} items`;
    expect(countLabel(t, 1)).toBe('1 item');
    expect(countLabel(t, 5)).toBe('5 items');
    expect(countLabel(t, 0)).toBe('0 items');
  });
});
