// Helpers for the Node tests of the step 7 test bed (fakes, script, shot helper). Run with `npm run test:fixtures`.
import { spawn } from 'node:child_process';
import { createServer } from 'node:net';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const root = join(dirname(fileURLToPath(import.meta.url)), '../../..');
export const KEY = 'ak_valid_test_key_123';

const freePort = () => new Promise((resolve, reject) => {
  const probe = createServer();
  probe.once('error', reject);
  probe.listen(0, '127.0.0.1', () => {
    const { port } = probe.address();
    probe.close(() => resolve(port));
  });
});

/** Starts a fixture script on a free port. Returns {base, output(), stop(), alive()}. */
export async function startFake(file) {
  const port = await freePort();
  const child = spawn(process.execPath, [join(root, 'tests/web/fixtures', file), String(port)], { stdio: ['ignore', 'pipe', 'pipe'] });
  let text = '';
  let exited = false;
  child.stdout.on('data', chunk => { text += chunk; });
  child.stderr.on('data', chunk => { text += chunk; });
  child.on('exit', () => { exited = true; });
  const base = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 100 && !text.includes('on http'); i++) await new Promise(resolve => setTimeout(resolve, 50));
  if (!text.includes('on http')) throw new Error(`${file} did not start: ${text}`);
  return { base, output: () => text, alive: () => !exited, stop: () => child.kill() };
}

/** fetch with JSON helpers. */
export async function call(base, path, { method = 'GET', body, headers = {} } = {}) {
  const response = await fetch(base + path, {
    method, redirect: 'manual',
    headers: { ...(body === undefined ? {} : { 'content-type': 'application/json' }), ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let json;
  try { json = JSON.parse(text); } catch { json = null; }
  return { status: response.status, json, text, location: response.headers.get('location') };
}
