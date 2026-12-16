import en from './locales/en.json';
import de from './locales/de.json';
import es from './locales/es.json';
import fr from './locales/fr.json';
import it from './locales/it.json';
import ja from './locales/ja.json';
import ko from './locales/ko.json';
import ptBR from './locales/pt-BR.json';
import ru from './locales/ru.json';
import zhHans from './locales/zh-Hans.json';
import zhHant from './locales/zh-Hant.json';
import windowsDe from './windows/de.json';
import windowsEn from './windows/en.json';
import windowsEs from './windows/es.json';
import windowsFr from './windows/fr.json';
import windowsIt from './windows/it.json';
import windowsJa from './windows/ja.json';
import windowsKo from './windows/ko.json';
import windowsPtBR from './windows/pt-BR.json';
import windowsRu from './windows/ru.json';
import windowsZhHans from './windows/zh-Hans.json';
import windowsZhHant from './windows/zh-Hant.json';

export const LOCALES = ['en', 'de', 'es', 'fr', 'it', 'ja', 'ko', 'pt-BR', 'ru', 'zh-Hans', 'zh-Hant'] as const;
export type Locale = (typeof LOCALES)[number];

export type Vars = Record<string, string | number>;
export type PluralForms = { one?: string; other?: string; [category: string]: string | undefined };
export type Message = string | PluralForms;
export type Bundle = Record<string, Message>;

export const catalogs: Record<Locale, Bundle> = {
  en,
  de,
  es,
  fr,
  it,
  ja,
  ko,
  'pt-BR': ptBR,
  ru,
  'zh-Hans': zhHans,
  'zh-Hant': zhHant,
};

/** Windows-only strings live in their own namespace, one bundle for every supported locale. */
export const windowsBundles: Record<Locale, Bundle> = {
  en: windowsEn,
  de: windowsDe,
  es: windowsEs,
  fr: windowsFr,
  it: windowsIt,
  ja: windowsJa,
  ko: windowsKo,
  'pt-BR': windowsPtBR,
  ru: windowsRu,
  'zh-Hans': windowsZhHans,
  'zh-Hant': windowsZhHant,
};

const WINDOWS_PREFIX = 'windows.';

export function detectLocale(tag?: string | null): Locale {
  const lower = (tag ?? '').trim().toLowerCase().replace(/_/g, '-');
  if (!lower) return 'en';
  if (lower.startsWith('pt')) return 'pt-BR';
  if (lower === 'zh-hant' || lower.startsWith('zh-tw') || lower.startsWith('zh-hk') || lower.startsWith('zh-mo')) {
    return 'zh-Hant';
  }
  if (lower.startsWith('zh')) return 'zh-Hans';
  const base = lower.split('-')[0];
  const direct: Record<string, Locale> = {
    en: 'en',
    de: 'de',
    es: 'es',
    fr: 'fr',
    it: 'it',
    ja: 'ja',
    ko: 'ko',
    ru: 'ru',
  };
  return direct[base] ?? 'en';
}

function pickForm(message: Message | undefined, vars?: Vars): string | undefined {
  if (message === undefined) return undefined;
  if (typeof message === 'string') return message;
  const rawCount = vars?.count ?? vars?.n;
  const count = typeof rawCount === 'number' ? rawCount : Number(rawCount);
  if (Number.isFinite(count) && count === 1) return message.one ?? message.other ?? message['=1'];
  return message.other ?? message.one;
}

function interpolate(text: string, vars?: Vars): string {
  if (!vars) return text;
  return text.replace(/\{([a-zA-Z_][a-zA-Z0-9_]*)\}/g, (whole, name: string) => {
    const value = vars[name];
    return value === undefined ? whole : String(value);
  });
}

/**
 * Translates `key`. Catalog keys are English source strings; `windows.*` keys come from the
 * Windows namespace. Unknown keys and missing translations fall back to English.
 */
export function translate(locale: Locale, key: string, vars?: Vars): string {
  if (key.startsWith(WINDOWS_PREFIX)) {
    const sub = key.slice(WINDOWS_PREFIX.length);
    const own = windowsBundles[locale]?.[sub];
    const text = pickForm(own, vars) ?? pickForm(windowsBundles.en?.[sub], vars) ?? key;
    return interpolate(text, vars);
  }
  const own = catalogs[locale]?.[key];
  const text =
    pickForm(own, vars) ??
    pickForm(catalogs.en?.[key], vars) ??
    // An English source string is its own translation even when the key is not in the catalog.
    key;
  return interpolate(text, vars);
}

let currentLocale: Locale = detectLocale(typeof navigator !== 'undefined' ? navigator.language : null);

export function getLocale(): Locale {
  return currentLocale;
}

export function setLocale(locale: Locale): void {
  currentLocale = locale;
}

/** App-wide helper bound to the current locale; components use the `useI18n` hook. */
export function t(key: string, vars?: Vars, locale: Locale = currentLocale): string {
  return translate(locale, key, vars);
}

export const windowsKeys = Object.keys(windowsEn) as Array<keyof typeof windowsEn>;
