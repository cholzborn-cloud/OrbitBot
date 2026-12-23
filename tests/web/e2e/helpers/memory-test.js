import { join } from 'node:path';
import { test } from '@playwright/test';
import { existsSync, readFileSync, rmSync, writeFileSync } from './remote.js';

// Start with an empty shared memory. Restore any existing fixture even on failure.
export const memoryTest = test.extend({
  sharedMemory: [async ({ request: _request }, use) => {
    const file = join(process.env.E2E_DATA, 'data', 'USER.md');
    const before = existsSync(file) ? readFileSync(file) : null;
    try {
      if (before !== null) writeFileSync(file, '');
      await use();
    } finally {
      if (before === null) rmSync(file, { force: true });
      else writeFileSync(file, before);
    }
  }, { auto: true }],
});
