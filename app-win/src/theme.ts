import { useCallback, useEffect, useState } from 'react';

export type ThemePref = 'system' | 'light' | 'dark';

const STORAGE_KEY = 'poo.theme';
const DARK_QUERY = '(prefers-color-scheme: dark)';

export function readThemePref(): ThemePref {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === 'light' || saved === 'dark' || saved === 'system') return saved;
  } catch {
    // Storage can be unavailable; use the system preference.
  }
  return 'system';
}

export function resolveTheme(pref: ThemePref, prefersDark: boolean): 'light' | 'dark' {
  return pref === 'system' ? (prefersDark ? 'dark' : 'light') : pref;
}

export function applyTheme(pref: ThemePref, prefersDark: boolean): 'light' | 'dark' {
  const resolved = resolveTheme(pref, prefersDark);
  document.documentElement.dataset.theme = resolved;
  document.documentElement.dataset.themePref = pref;
  return resolved;
}

export function useThemePreference(): [ThemePref, (pref: ThemePref) => void, 'light' | 'dark'] {
  const [pref, setPref] = useState<ThemePref>(() => readThemePref());
  const [resolved, setResolved] = useState<'light' | 'dark'>(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return 'light';
    return resolveTheme(readThemePref(), window.matchMedia(DARK_QUERY).matches);
  });

  useEffect(() => {
    const media = typeof window !== 'undefined' && window.matchMedia ? window.matchMedia(DARK_QUERY) : null;
    const update = () => {
      const prefersDark = media ? media.matches : false;
      setResolved(applyTheme(pref, prefersDark));
    };
    update();
    if (!media) return;
    media.addEventListener('change', update);
    return () => media.removeEventListener('change', update);
  }, [pref]);

  const setPrefAndStore = useCallback((next: ThemePref) => {
    setPref(next);
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // The choice still applies for this session.
    }
  }, []);

  return [pref, setPrefAndStore, resolved];
}
