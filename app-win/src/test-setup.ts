import { afterEach } from 'vitest';
import { cleanup } from '@testing-library/react';

afterEach(() => {
  cleanup();
  try {
    localStorage.clear();
  } catch {
    // Storage is not needed by all tests.
  }
  delete document.documentElement.dataset.theme;
  delete document.documentElement.dataset.themePref;
  document.documentElement.lang = '';
});
