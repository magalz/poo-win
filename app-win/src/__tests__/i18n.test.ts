import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import en from '../i18n/locales/en.json';
import de from '../i18n/locales/de.json';
import es from '../i18n/locales/es.json';
import fr from '../i18n/locales/fr.json';
import itLocale from '../i18n/locales/it.json';
import ja from '../i18n/locales/ja.json';
import ko from '../i18n/locales/ko.json';
import ptBR from '../i18n/locales/pt-BR.json';
import ru from '../i18n/locales/ru.json';
import zhHans from '../i18n/locales/zh-Hans.json';
import zhHant from '../i18n/locales/zh-Hant.json';
import windowsDe from '../i18n/windows/de.json';
import windowsEn from '../i18n/windows/en.json';
import windowsEs from '../i18n/windows/es.json';
import windowsFr from '../i18n/windows/fr.json';
import windowsIt from '../i18n/windows/it.json';
import windowsJa from '../i18n/windows/ja.json';
import windowsKo from '../i18n/windows/ko.json';
import windowsPtBR from '../i18n/windows/pt-BR.json';
import windowsRu from '../i18n/windows/ru.json';
import windowsZhHans from '../i18n/windows/zh-Hans.json';
import windowsZhHant from '../i18n/windows/zh-Hant.json';
import { LOCALES, catalogs, detectLocale, getLocale, setLocale, t, translate, windowsBundles } from '../i18n';
import { STATUS_LABEL_KEY, TIER_EXPLANATION_KEY, TIER_LABEL_KEY } from '../model';

const LOCALE_BUNDLES: Record<string, Record<string, unknown>> = {
  en,
  de,
  es,
  fr,
  it: itLocale,
  ja,
  ko,
  'pt-BR': ptBR,
  ru,
  'zh-Hans': zhHans,
  'zh-Hant': zhHant,
};

const WINDOWS_EN = windowsEn as Record<string, string>;
const WINDOWS_PT = windowsPtBR as Record<string, string>;
const WINDOWS_BUNDLES: Record<string, Record<string, string>> = {
  en: WINDOWS_EN,
  de: windowsDe,
  es: windowsEs,
  fr: windowsFr,
  it: windowsIt,
  ja: windowsJa,
  ko: windowsKo,
  'pt-BR': WINDOWS_PT,
  ru: windowsRu,
  'zh-Hans': windowsZhHans,
  'zh-Hant': windowsZhHant,
};
const EN = en as Record<string, unknown>;

function placeholders(text: string): string[] {
  const out: string[] = [];
  const re = /\{([A-Za-z_][A-Za-z0-9_]*)\}|%(?:(\d+)\$)?(lld|ld|d|@|f|u|s|lu|llu)/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(text)) !== null) out.push(match[1] ? `{${match[1]}}` : `%${match[3]}`);
  return out.sort();
}

function collectSourceFiles(dir: string): string[] {
  const out: string[] = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      if (entry === '__tests__' || entry === 'i18n' || entry === 'fixtures') continue;
      out.push(...collectSourceFiles(full));
    } else if (/\.(ts|tsx)$/.test(entry)) {
      out.push(full);
    }
  }
  return out;
}

describe('detectLocale', () => {
  it('maps browser and Windows language tags to the supported catalogs', () => {
    expect(detectLocale('en-US')).toBe('en');
    expect(detectLocale('de-AT')).toBe('de');
    expect(detectLocale('pt-BR')).toBe('pt-BR');
    expect(detectLocale('pt')).toBe('pt-BR');
    expect(detectLocale('pt_PT')).toBe('pt-BR');
    expect(detectLocale('zh-CN')).toBe('zh-Hans');
    expect(detectLocale('zh-TW')).toBe('zh-Hant');
    expect(detectLocale('zh-HK')).toBe('zh-Hant');
    expect(detectLocale('ja-JP')).toBe('ja');
    expect(detectLocale('nl-NL')).toBe('en');
    expect(detectLocale('')).toBe('en');
    expect(detectLocale(null)).toBe('en');
    expect(detectLocale(undefined)).toBe('en');
  });
});

describe('translate', () => {
  it('uses the exported catalog, falling back to English and then the key', () => {
    expect(translate('en', 'Overview')).toBe('Overview');
    expect(translate('pt-BR', 'Overview')).toBe('Visão Geral');
    expect(translate('pt-BR', 'Build output')).toBe('Saída de build');
    expect(translate('de', 'Overview')).toBe('Übersicht');
    expect(translate('pt-BR', 'not a key in any catalog')).toBe('not a key in any catalog');
  });

  it('translates Windows-only strings with a windows namespace and falls back to en', () => {
    expect(translate('en', 'windows.scan')).toBe('Scan');
    expect(translate('pt-BR', 'windows.scan')).toBe('Analisar');
    expect(translate('de', 'windows.scan')).toBe('Scannen');
    expect(translate('fr', 'windows.freeOf', { free: '1 GB', total: '10 GB' })).toBe(
      '1 GB disponibles sur 10 GB',
    );
    expect(translate('pt-BR', 'windows.freeOf', { free: '1 GB', total: '10 GB' })).toBe('1 GB livres de 10 GB');
    expect(translate('en', 'windows.doesNotExist')).toBe('windows.doesNotExist');
  });

  it('interpolates variables and leaves unknown placeholders alone', () => {
    expect(translate('en', 'windows.cleanPlan', { bytes: '2 GB' })).toBe('Clean 2 GB…');
    expect(translate('en', 'windows.cleanPlan', {})).toBe('Clean {bytes}…');
    expect(translate('en', 'windows.selectedCount', { count: 3, extra: 'x' })).toBe('3 selected');
  });

  it('selects plural forms from catalog entries when count is provided', () => {
    expect(translate('en', 'windows.itemCount', { count: 1 })).toBe('1 item');
    expect(translate('en', 'windows.itemsCount', { count: 4 })).toBe('4 items');
  });

  it('keeps the module-level helper in sync with setLocale', () => {
    const before = getLocale();
    setLocale('pt-BR');
    expect(t('windows.scan')).toBe('Analisar');
    setLocale('en');
    expect(t('windows.scan')).toBe('Scan');
    setLocale(before);
  });
});

describe('catalog completeness', () => {
  it('ships all 11 locales and every locale has every English key', () => {
    expect(LOCALES).toHaveLength(11);
    const enKeys = Object.keys(EN).sort();
    for (const locale of LOCALES) {
      const bundle = LOCALE_BUNDLES[locale];
      expect(Object.keys(bundle).sort(), `keys of ${locale}`).toEqual(enKeys);
      expect(Object.keys(catalogs[locale]).length).toBe(enKeys.length);
    }
  });

  it('keeps placeholders consistent between English source keys and translations', () => {
    const problems: string[] = [];
    for (const locale of LOCALES) {
      if (locale === 'en') continue;
      const bundle = LOCALE_BUNDLES[locale];
      for (const [key, source] of Object.entries(EN)) {
        const value = bundle[key];
        if (typeof source === 'object' || typeof value === 'object') {
          const sourceForms = source as Record<string, string | undefined>;
          const valueForms = value as Record<string, string | undefined> | undefined;
          for (const category of ['one', 'other'] as const) {
            const s = sourceForms?.[category];
            const v = valueForms?.[category];
            if (s && v && placeholders(s).join(',') !== placeholders(v).join(',')) {
              problems.push(`${locale}: ${key} [${category}] ${placeholders(s)} vs ${placeholders(v)}`);
            }
          }
          continue;
        }
        if (placeholders(key).join(',') !== placeholders(value as string).join(',')) {
          problems.push(`${locale}: ${key} ${placeholders(key)} vs ${placeholders(value as string)}`);
        }
      }
    }
    expect(problems).toEqual([]);
  });

  it('keeps Windows-only strings complete in all 11 locales with consistent placeholders', () => {
    expect(Object.keys(WINDOWS_BUNDLES).sort()).toEqual([...LOCALES].sort());
    const enKeys = Object.keys(WINDOWS_EN).sort();
    for (const locale of LOCALES) {
      const bundle = WINDOWS_BUNDLES[locale];
      expect(bundle, `windows bundle for ${locale}`).toBeDefined();
      expect(Object.keys(bundle).sort(), `windows keys of ${locale}`).toEqual(enKeys);
      for (const [key, value] of Object.entries(WINDOWS_EN)) {
        expect(bundle[key].trim(), `${locale} windows.${key}`).not.toBe('');
        expect(placeholders(bundle[key]).join(','), `${locale} placeholders of windows.${key}`).toBe(
          placeholders(value).join(','),
        );
      }
    }
  });

  it('ships a Windows bundle for every locale and translates windows.* through it', () => {
    for (const locale of LOCALES) {
      const bundle = windowsBundles[locale];
      expect(bundle, `windowsBundles.${locale}`).toBeDefined();
      const translated = translate(locale, 'windows.scan');
      expect(translated).toBe(WINDOWS_BUNDLES[locale].scan);
    }
  });

  it('covers tier and status keys used by the UI', () => {
    for (const key of [...Object.values(TIER_LABEL_KEY), ...Object.values(TIER_EXPLANATION_KEY), ...Object.values(STATUS_LABEL_KEY)]) {
      expect(EN[key], `catalog key ${key}`).toBeDefined();
    }
  });
});

describe('source keys', () => {
  const srcRoot = resolve(__dirname, '..');
  const files = collectSourceFiles(srcRoot);

  it('finds source files to check', () => {
    expect(files.length).toBeGreaterThan(8);
  });

  it('uses only existing windows.* keys and existing plain catalog keys', () => {
    const missingWindows = new Set<string>();
    const missingCatalog = new Set<string>();
    for (const file of files) {
      const source = readFileSync(file, 'utf16le').includes('\u0000') ? '' : readFileSync(file, 'utf8');
      if (readFileSync(file, 'utf8').length === 0 && relative(srcRoot, file)) {
        // empty files are fine, nothing to check
      }
      for (const match of source.matchAll(/['"`]windows\.([A-Za-z0-9_]+)['"`]/g)) {
        const key = match[1];
        if (!(key in WINDOWS_EN) || !(key in WINDOWS_PT)) missingWindows.add(`${relative(srcRoot, file)}: windows.${key}`);
      }
      for (const match of source.matchAll(/\bt\(\s*'([^']+)'/g)) {
        const key = match[1];
        if (key.startsWith('windows.')) {
          const sub = key.slice('windows.'.length);
          if (!(sub in WINDOWS_EN) || !(sub in WINDOWS_PT)) missingWindows.add(`${relative(srcRoot, file)}: ${key}`);
        } else if (!(key in EN)) {
          missingCatalog.add(`${relative(srcRoot, file)}: ${key}`);
        }
      }
    }
    expect([...missingWindows]).toEqual([]);
    expect([...missingCatalog]).toEqual([]);
  });
});
