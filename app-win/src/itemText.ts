// Derived item text, mirroring the Swift model's `comesBack` and `why` helpers.

import { isReportOnly, isWorktree, type Item } from './model';

export type Translate = (key: string, vars?: Record<string, string | number>) => string;

/** English catalog key for how a cleaned item comes back. */
export function comesBackKey(item: Item): string {
  if (isReportOnly(item)) return 'Managed by its app';
  if (isWorktree(item)) return 'Branch and commits stay';
  if (item.group.toLowerCase().includes('device support')) return 'Until you reconnect a device';
  switch (item.cost) {
    case 'none':
      return 'Nothing to rebuild';
    case 'data':
      return "Holds data, can't come back";
    case 'redownload':
      if (item.bucket === 'deps') return 'Until the next install';
      return item.tier === 'warm' || item.tier === 'hot' || item.tier === 'idle'
        ? 'Regrows within days'
        : 'Until you need it again';
    default:
      return item.tier === 'junk' ? 'Nothing to rebuild' : 'Until you rebuild';
  }
}

export function comesBackLabel(item: Item, t: Translate): string {
  return t(comesBackKey(item));
}

/** The most useful one-liner for a row: the first reason that is not just an age, else what cleaning costs. */
export function whyLabel(item: Item, t: Translate): string {
  const reason = item.reasons.find((r) => !r.startsWith('last used') && !r.startsWith('used in the last'));
  if (reason) return reason;
  const back = comesBackLabel(item, t);
  return item.rebuild ? `${back} · ${item.rebuild}` : back;
}
