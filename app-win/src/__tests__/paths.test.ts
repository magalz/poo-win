import { describe, expect, it } from 'vitest';
import { cleanPath } from '../paths';

describe('cleanPath', () => {
  it('removes the verbatim prefix from local drive paths', () => {
    expect(cleanPath('\\\\?\\C:\\Users\\me\\Projects')).toBe('C:\\Users\\me\\Projects');
  });

  it('turns verbatim UNC paths back into normal UNC paths', () => {
    expect(cleanPath('\\\\?\\UNC\\server\\share\\dev')).toBe('\\\\server\\share\\dev');
  });

  it('leaves ordinary paths and relative paths alone', () => {
    expect(cleanPath('C:\\Users\\me\\Projects')).toBe('C:\\Users\\me\\Projects');
    expect(cleanPath('~/Projects')).toBe('~/Projects');
  });
});
