import type { CSSProperties } from 'react';

export type IconName =
  | 'overview'
  | 'browse'
  | 'projects'
  | 'worktrees'
  | 'downloads'
  | 'elsewhere'
  | 'backups'
  | 'history'
  | 'settings'
  | 'scan'
  | 'search'
  | 'chevron'
  | 'check'
  | 'warning'
  | 'close'
  | 'external'
  | 'lock'
  | 'bolt';

const PATHS: Record<IconName, string[]> = {
  overview: ['M12 3a9 9 0 1 0 9 9', 'M12 12l4-5', 'M12 12h.01'],
  browse: ['M4 6h16', 'M4 12h16', 'M4 18h10'],
  projects: ['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'],
  worktrees: ['M6 4v10', 'M6 20a2 2 0 1 0 0-4 2 2 0 0 0 0 4z', 'M18 6a2 2 0 1 0 0-4 2 2 0 0 0 0 4z', 'M6 8a4 4 0 0 0 4-4h4', 'M18 6v4a4 4 0 0 1-4 4H6'],
  downloads: ['M12 4v11', 'm7 10 5 5 5-5', 'M5 20h14'],
  elsewhere: ['M12 3a9 9 0 1 0 9 9', 'M3 12h18', 'M12 3c2.5 2.5 3.5 5.5 3.5 9s-1 6.5-3.5 9c-2.5-2.5-3.5-5.5-3.5-9s1-6.5 3.5-9z'],
  backups: ['M4 8h16v11a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1z', 'M3 4h18v4H3z', 'M10 12h4'],
  history: ['M3 12a9 9 0 1 0 3-6.7', 'M3 4v5h5', 'M12 8v5l3 2'],
  settings: ['M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z', 'M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z'],
  scan: ['M20 11a8 8 0 1 0-2.3 5.7', 'M20 4v7h-7'],
  search: ['M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14z', 'm20 20-4-4'],
  chevron: ['m9 6 6 6-6 6'],
  check: ['m5 12 5 5 9-10'],
  warning: ['M12 4 3 20h18z', 'M12 10v4', 'M12 17h.01'],
  close: ['M6 6l12 12', 'M18 6 6 18'],
  external: ['M14 4h6v6', 'M20 4l-9 9', 'M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5'],
  lock: ['M7 11V8a5 5 0 0 1 10 0v3', 'M6 11h12v9H6z'],
  bolt: ['M13 3 5 14h6l-1 7 8-11h-6z'],
};

export function Icon({ name, size = 16, style, className }: { name: IconName; size?: number; style?: CSSProperties; className?: string }) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      style={style}
    >
      {PATHS[name].map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}
