export function cleanPath(value: string): string {
  if (value.startsWith('\\\\?\\UNC\\')) return `\\\\${value.slice(8)}`;
  if (/^\\\\\?\\[A-Za-z]:[\\/]/.test(value)) return value.slice(4);
  return value;
}

export function cleanPathOpt(value: string | null | undefined): string | null {
  return typeof value === 'string' ? cleanPath(value) : null;
}
