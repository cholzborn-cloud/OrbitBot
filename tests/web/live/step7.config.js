import { defineConfig, devices } from '@playwright/test';
import { outputDir } from '../output-dir.js';
import { assertTestUrl } from './test-url.js';

// Playwright config for the step 7 TEST instance on the VPS (port 7421), reached through an SSH tunnel.
// It starts no server. See share/dev/step7-test-instance.sh.
//
//   ORBITBOT_TEST_URL=http://127.0.0.1:7421 npx playwright test -c tests/web/live/step7.config.js
const url = process.env.ORBITBOT_TEST_URL;
if (!url) throw new Error('Set ORBITBOT_TEST_URL to the test instance, e.g. http://127.0.0.1:7421 (through an SSH tunnel).');
const { port } = assertTestUrl(url);

// The specs read and write files of the machine that runs the instance (helpers/remote.js, over ssh):
// STEP7_HOME is its HOME, STEP7_VAR its data root. The fakes are reached through the same tunnel (see the night plan):
//   (the fake ports are set below; SHOP_FAST_TICKS=1 is still yours)
// Instance B (a second test instance) uses other ports: STEP7_VAR, STEP7_COMPOSIO_PORT, STEP7_SHOP_PORT and
// STEP7_TRAVEL_PORT, through a tunnel that maps them to the same local ports. Defaults are instance A.
const env = process.env;
const varRoot = env.STEP7_VAR || '/var/lib/orbitbot-step7';
if (env.STEP7_SSH) {
  env.E2E_HOME = env.E2E_HOME || env.STEP7_HOME || `${varRoot}/home`;
  env.E2E_DATA = env.E2E_DATA || varRoot;
}
env.COMPOSIO_FAKE_URL = env.COMPOSIO_FAKE_URL || `http://127.0.0.1:${env.STEP7_COMPOSIO_PORT || 7422}`;
env.SHOP_ORIGIN = env.SHOP_ORIGIN || `http://127.0.0.1:${env.STEP7_SHOP_PORT || 4243}`;
env.E2E_TRAVEL_PORT = env.E2E_TRAVEL_PORT || env.STEP7_TRAVEL_PORT || '7531';

const viewport = { width: 1440, height: 900 };
// The two themes of the proof screenshots. A spec also sets settings.theme with applyTheme (helpers/shots.js).
const themed = (colorScheme, device = 'Desktop Chrome') => ({ ...devices[device], viewport, colorScheme });

export default defineConfig({
  testDir: '../e2e',
  // Absolute (from the working folder): a separate folder per run keeps parallel runs from deleting each other's artifacts.
  outputDir: outputDir('live', port),
  grep: /@step7/,
  fullyParallel: false,
  workers: 1,
  reporter: 'list',
  timeout: 120_000,
  // User routes need HTTP Basic auth (any user name): the instance's AUTH_PASSWORD or its login key (DATA_DIR/login.key).
  use: {
    baseURL: url,
    trace: 'retain-on-failure',
    ...(process.env.ORBITBOT_TEST_PASSWORD ? { httpCredentials: { username: 'orbi', password: process.env.ORBITBOT_TEST_PASSWORD } } : {}),
  },
  projects: [
    { name: 'light', use: themed('light') },
    { name: 'dark', use: themed('dark') },
    // WebKit is the engine of the Mac app.
    { name: 'webkit-light', use: themed('light', 'Desktop Safari') },
    { name: 'webkit-dark', use: themed('dark', 'Desktop Safari') },
  ],
});
