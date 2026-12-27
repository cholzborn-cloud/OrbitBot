import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { homedir, tmpdir } from 'node:os';
import { delimiter, join, resolve } from 'node:path';
import { defineConfig, devices } from '@playwright/test';
import { outputDir } from './tests/web/output-dir.js';

// End-to-end checks against the real orbitbotd with throwaway data and fake harnesses.
// Workers inherit the runner's ports. Never attach a test to an existing server or a remote fixture.
if (process.env.ORBITBOT_TEST_URL) throw new Error('Use the separate live config for ORBITBOT_TEST_URL');
async function localPort(key) {
  if (!process.env[key]) {
    const socket = createServer();
    await new Promise((ready, reject) => socket.once('error', reject).listen(0, '127.0.0.1', ready));
    process.env[key] = String(socket.address().port);
    await new Promise(resolve => socket.close(resolve));
  }
  const port = process.env[key];
  if (!/^[1-9]\d{0,4}$/.test(port) || Number(port) > 65535) throw new Error(`Invalid ${key}`);
  return port;
}
const origin = port => `http://127.0.0.1:${port}`;
const fixture = (name, port, probe) => ({
  command: `node tests/web/fixtures/fake-${name}.mjs ${port}`,
  url: `${origin(port)}/${probe}`,
  reuseExistingServer: false,
});
// The same test as tests/web/e2e/helpers/shots.js: is this checkout a git worktree of the main one?
const WORKTREE = resolve('.').includes('/.claude/worktrees/');
// Workers load this file again: they reuse the runner's folder instead of making a new one.
const runner = process.env.TEST_WORKER_INDEX === undefined;
if (runner) {
  const parent = resolve(process.env.E2E_DATA || tmpdir());
  mkdirSync(parent, { recursive: true });
  process.env.E2E_RUN_ROOT = mkdtempSync(join(parent, 'orbitbot-e2e-'));
}
const root = process.env.E2E_RUN_ROOT;
const fakeBin = resolve('tests/web/fixtures/bin');
// Every server wants its login key (ADR 35). The specs find it in the throwaway data and start signed in, like the Mac app's window.
const loginKey = '0123456789abcdef'.repeat(4);
const signedIn = { origins: [], cookies: [{ name: 'orbitbot_login', value: loginKey, domain: '127.0.0.1', path: '/', expires: -1, httpOnly: true, secure: false, sameSite: 'Lax' }] };

async function instance(name, device, prefix) {
  const [PORT, travel, shop, mail] = await Promise.all(
    ['PORT', 'TRAVEL_PORT', 'SHOP_PORT', 'MAIL_PORT'].map(key => localPort(prefix + key)),
  );
  const data = join(root, name), home = join(data, 'home');
  // The fake programs see only the throwaway HOME. Initially only Codex is signed in.
  if (runner) {
    mkdirSync(join(home, '.codex'), { recursive: true });
    writeFileSync(join(home, '.codex', 'auth.json'), '{}');
    mkdirSync(join(data, 'data'), { recursive: true });
    writeFileSync(join(data, 'data', 'login.key'), loginKey);
  }
  const env = {
    E2E_DATA: data, E2E_HOME: home, E2E_LOGIN_KEY: loginKey, E2E_TRAVEL_PORT: travel,
    SHOP_ORIGIN: origin(shop), COMPOSIO_FAKE_URL: origin(mail), SHOP_FAST_TICKS: '1',
  };
  const baseURL = origin(PORT);
  const server = {
    // A git worktree (.claude/worktrees/<name>/) builds a debug server: a release build there would add a second large target folder.
    // E2E_SERVER_COMMAND overrides both defaults.
    command: process.env.E2E_SERVER_COMMAND || (WORKTREE ? 'cargo run --locked --bin orbitbotd' : 'cargo run --release --locked --bin orbitbotd'),
    url: baseURL,
    timeout: 600_000,
    reuseExistingServer: false,
    env: {
      TRAVEL_UPSTREAM: origin(travel),
      SHOP_TEST_ORIGIN: env.SHOP_ORIGIN,
      SHOP_ORDER_EXPIRES_SECONDS: '20',
      SHOP_TICK_SECONDS: '1',
      SHOP_WATCH_INTERVAL_SECONDS: '1',
      COMPOSIO_API_URL: env.COMPOSIO_FAKE_URL,
      MAIL_POLL_SECONDS: '3600', // mail tests poll explicitly
      HOME: home,
      PATH: `${fakeBin}${delimiter}${process.env.PATH}`,
      CARGO_HOME: process.env.CARGO_HOME || join(homedir(), '.cargo'),
      RUSTUP_HOME: process.env.RUSTUP_HOME || join(homedir(), '.rustup'),
      HOST: '127.0.0.1',
      PORT,
      AUTH_PASSWORD: '',
      DATA_DIR: join(data, 'data'),
      MAC_SOCKET_DIR: join(data, 'mac'),
      ORBITBOT_MAC_LOOK: '0', // a made-up Mac runs commands on the real one
      WORKSPACE_DIR: join(data, 'workspace'),
      DEFAULT_HARNESS: 'claude',
      COMPUTER: 'local',
      BROWSER: 'on', // the 1Password login asks only when the browser could fill it (step 7 learn spec)
      TRANSCRIBE_COMMAND: '',
      // Step 7 stand-ins: teaching without a container and 1Password without `op`. Each is on only while its file exists
      // (the learn spec creates and removes them).
      ORBITBOT_TEST_MODE: '1',
      ORBITBOT_TEACH_FIXTURE: join(data, 'teach-fixture'),
      ORBITBOT_ONEPASSWORD_FIXTURE: join(data, 'op-fixture.json'),
    },
  };
  const setup = `${name}-fixtures`;
  return {
    servers: [fixture('travel', travel, '__ping'), fixture('shop', shop, '__orders'), fixture('composio', mail, '__accounts'), server],
    projects: [
      { name: setup, testMatch: '**/local.setup.js', use: { baseURL }, metadata: { env } },
      // A browser shares one database and one fake harness script slot, even with --workers on the CLI.
      { name, workers: 1, dependencies: [setup], use: { ...devices[device], baseURL, viewport: { width: 1440, height: 900 } } },
    ],
  };
}

const browsers = await Promise.all([instance('chromium', 'Desktop Chrome', 'E2E_'), instance('webkit', 'Desktop Safari', 'E2E_WEBKIT_')]);
const servers = browsers.flatMap(browser => browser.servers);
if (runner) {
  const origins = servers.map(server => new URL(server.url).origin);
  if (new Set(origins).size !== origins.length) throw new Error('Each E2E server and fixture needs its own port');
  // File-level skips run during collection, before setup supplies the browser-specific values.
  process.env.SHOP_ORIGIN = origin(process.env.E2E_SHOP_PORT);
  process.env.COMPOSIO_FAKE_URL = origin(process.env.E2E_MAIL_PORT);
}
export default defineConfig({
  testDir: 'tests/web/e2e',
  outputDir: outputDir('e2e', process.env.E2E_PORT),
  fullyParallel: false,
  workers: 1,
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? 'github' : 'list',
  use: { trace: 'retain-on-failure', locale: 'de-DE', storageState: signedIn },
  projects: browsers.flatMap(browser => browser.projects),
  webServer: servers,
});
