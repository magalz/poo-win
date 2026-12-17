import { useCallback, useEffect, useState } from 'react';

export type TextSize = 'default' | 'large' | 'larger' | 'largest';

export const TEXT_SIZES: TextSize[] = ['default', 'large', 'larger', 'largest'];

const STORAGE_KEY = 'poo.textSize';
const SCALES: Record<TextSize, number> = {
  default: 1,
  large: 1.15,
  larger: 1.3,
  largest: 1.5,
};

function readTextSize(): TextSize {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved && (TEXT_SIZES as string[]).includes(saved)) return saved as TextSize;
  } catch {
    // Storage can be unavailable; use the default size.
  }
  return 'default';
}

export function applyTextSize(size: TextSize): void {
  document.documentElement.dataset.textScale = size;
  const scale = SCALES[size];
  const root = document.getElementById('root');
  if (!root) return;
  root.style.zoom = String(scale);
  root.style.width = scale === 1 ? '' : `${100 / scale}%`;
  root.style.height = scale === 1 ? '' : `${100 / scale}%`;
}

export function useTextScale(): [TextSize, (size: TextSize) => void] {
  const [size, setSize] = useState<TextSize>(() => readTextSize());

  useEffect(() => {
    applyTextSize(size);
  }, [size]);

  const change = useCallback((next: TextSize) => {
    setSize(next);
    try {
      localStorage.setItem(STORAGE_KEY, next);
    } catch {
      // The choice still applies for this session.
    }
  }, []);

  return [size, change];
}
