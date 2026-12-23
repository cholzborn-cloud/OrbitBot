// The shot helper, the live Playwright URL guard and the guards of share/dev/step7-test-instance.sh.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, it } from 'node:test';
import { assertTestUrl } from '../live/test-url.js';
import { outputDir } from '../output-dir.js';
import { root } from './helpers.mjs';

describe('shots.js', () => {
  it('writes into the main checkout, not the worktree, and checks names and themes', async () => {
    process.env.STEP7_SHOTS = '/abs/shots';
    const { shotPath } = await import('../e2e/helpers/shots.js');
    assert.equal(shotPath('light', 'cart-1'), '/abs/shots/light/cart-1.png');
    assert.equal(shotPath('dark', 'cart-1'), '/abs/shots/dark/cart-1.png');
    assert.equal(shotPath('light', 'cart-1', 'webkit'), '/abs/shots/webkit/light/cart-1.png');
    assert.throws(() => shotPath('light', '../escape'), /lower case/);
    assert.throws(() => shotPath('light', 'Big'), /lower case/);
    assert.throws(() => shotPath('sepia', 'a'), /light or dark/);
  });
});

describe('step7.config.js URL guard', () => {
  it('accepts only the tunnel to the test instance', () => {
    assert.equal(assertTestUrl('http://127.0.0.1:7421').port, '7421');
    assert.equal(assertTestUrl('http://localhost:7421/').hostname, 'localhost');
  });
  it('refuses production in every shape', () => {
    for (const url of ['http://127.0.0.1:7420', 'http://localhost:7420/', 'https://orbit.example.com', 'https://orbit.example.com:7421', 'http://127.0.0.1', 'http://203.0.113.5:7421', 'nonsense']) {
      assert.throws(() => assertTestUrl(url), undefined, url);
    }
  });
  it('is the guard the config uses and the webkit projects keep their own shot folder', () => {
    const config = readFileSync(join(root, 'tests/web/live/step7.config.js'), 'utf8');
    assert.match(config, /assertTestUrl\(url\)/);
    assert.match(config, /webkit-light/);
    const shots = readFileSync(join(root, 'tests/web/e2e/helpers/shots.js'), 'utf8');
    assert.match(shots, /engine === 'webkit'/); // otherwise a webkit run would overwrite the proof shots of the Chromium run
  });
});

describe('step7-test-instance.sh', () => {
  const script = join(root, 'share/dev/step7-test-instance.sh');
  const fakeRoot = mkdtempSync(join(tmpdir(), 'orbitbot-step7-root-'));
  const run = env => spawnSync('bash', [script, 'status'], { env: { PATH: process.env.PATH, STEP7_ROOT: fakeRoot, ...env }, encoding: 'utf8' });

  it('refuses production port, image, data folder and checkout', () => {
    assert.match(run({ PORT: '7420' }).stderr, /Refusing PORT 7420/);
    assert.match(run({ SANDBOX_IMAGE: 'orbitbot-sandbox:latest' }).stderr, /never :latest/);
    assert.match(run({ DATA_DIR: '/var/lib/orbitbot/data' }).stderr, /Refusing DATA_DIR/);
    assert.match(run({ STEP7_ROOT: '/opt/orbitbot' }).stderr, /Refusing STEP7_ROOT/);
    assert.match(run({ STEP7_ROOT: tmpdir() }).stderr, /Refusing STEP7_ROOT/);
  });

  it('refuses a checkout with a .env file', () => {
    const withEnv = join(mkdtempSync(join(tmpdir(), 'orbitbot-step7-env-')));
    writeFileSync(join(withEnv, '.env'), 'AUTH_PASSWORD=x\n');
    mkdirSync(join(withEnv, 'share'), { recursive: true });
    assert.match(run({ STEP7_ROOT: withEnv }).stderr, /\.env/);
  });

  it('keeps the fixes of the review in the text', () => {
    const text = readFileSync(script, 'utf8');
    assert.match(text, /--network host/, 'the docker fakes bind the host loopback');
    assert.ok(!/ -p "127\.0\.0\.1/.test(text), 'published ports would break the loopback check of the fakes');
    assert.ok(!/docker cp/.test(text.replace(/#.*$/gm, '')), 'docker cp cannot write into a read-only Orbi');
    assert.match(text, /docker exec -i "\$name" sh -c 'cat > \/tmp\/fake-shop\.mjs'/);
    assert.ok(!/curl[^\n]*-u "orbi/.test(text), 'the password must not be in argv');
    assert.match(text, /UMask=0077/);
    assert.match(text, /PROMPTS_DIR=\$root\/share\/prompts/);
    assert.match(text, /WorkingDirectory=\$var/);
  });
});

describe('Playwright outputDir', () => {
  it('is separate per port so parallel runs never empty each other', () => {
    assert.notEqual(outputDir('e2e', '7521', {}), outputDir('e2e', '7431', {}));
    assert.ok(outputDir('e2e', '7521', {}).startsWith(join(process.cwd(), 'test-results')));
    assert.notEqual(outputDir('e2e', '7421', {}), outputDir('live', '7421', {}));
    assert.equal(outputDir('e2e', '7521', { PLAYWRIGHT_OUTPUT_DIR: '/x/out' }), '/x/out');
  });
  it('is set in both configs', () => {
    for (const file of ['playwright.config.js', 'tests/web/live/step7.config.js']) {
      assert.match(readFileSync(join(root, file), 'utf8'), /outputDir: outputDir\(/);
    }
  });
});
