import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { writeFileSync } from '../e2e/helpers/remote.js';

// A script that polls for the file (`[ -s file ]`) must never see it before its content is complete,
// so writeFileSync goes through a temp name and a rename and leaves no temp file behind.
test('writeFileSync writes the file in one step and leaves no temp file', () => {
  const dir = mkdtempSync(join(tmpdir(), 'remote-write-'));
  const target = join(dir, 'mail-event-id');
  writeFileSync(target, 'evt-123');
  assert.equal(readFileSync(target, 'utf8'), 'evt-123');
  assert.deepEqual(readdirSync(dir), ['mail-event-id']);
});
