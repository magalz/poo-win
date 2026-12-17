import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { detectLocale, LOCALES, setLocale, translate, type Locale, type Vars } from './index';

const STORAGE_KEY = 'poo.locale';

export interface I18nValue {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: (key: string, vars?: Vars) => string;
}

const I18nContext = createContext<I18nValue | null>(null);

function initialLocale(override?: Locale): Locale {
  if (override) return override;
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved && (LOCALES as readonly string[]).includes(saved)) return saved as Locale;
  } catch {
    // Storage can be unavailable; fall back to the browser language.
  }
  return detectLocale(typeof navigator !== 'undefined' ? navigator.language : null);
}

export function I18nProvider({ children, initialLocale: override }: { children: ReactNode; initialLocale?: Locale }) {
  const [locale, setLocaleState] = useState<Locale>(() => initialLocale(override));

  useEffect(() => {
    setLocale(locale);
    document.documentElement.lang = locale;
  }, [locale]);

  const change = useCallback((next: Locale) => {
    setLocaleState(next);
    setLocale(next);
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // The choice still applies for this session.
    }
  }, []);

  const value = useMemo<I18nValue>(
    () => ({ locale, setLocale: change, t: (key, vars) => translate(locale, key, vars) }),
    [locale, change],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nValue {
  const value = useContext(I18nContext);
  if (!value) throw new Error('useI18n must be used inside I18nProvider');
  return value;
}
