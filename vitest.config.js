import { playwright } from '@vitest/browser-playwright';
import { defineConfig } from 'vitest/config';

// Unit tests for the browser modules in crates/server/assets, run in real headless Chromium.
export default defineConfig({
  test: {
    include: ['tests/web/unit/**/*.test.js'],
    browser: {
      enabled: true,
      headless: true,
      // German like the end-to-end checks (playwright.config.js): the UI follows the browser's language, and most tests read German texts.
      provider: playwright({ contextOptions: { locale: 'de-DE' } }),
      instances: [{ browser: 'chromium' }],
    },
  },
});
