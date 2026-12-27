import { execFile } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { runAsOrbi } from './helpers/orbi.js';
import { shot } from './helpers/shots.js';

// The Brain (ADR 28): settings row, memory mode and "no Mac, no fallback". An Orbi's token exists only during a run, so the
// fake `claude` (tests/web/fixtures/bin/claude) runs the script a test leaves in the throwaway HOME and keeps its output.

test.describe.configure({ mode: 'serial' });

const dataDir = () => join(process.env.E2E_DATA, 'data');
let bot;
const originals = new Map(); // file -> its text before this spec, or null when it did not exist

const keep = file => originals.set(file, existsSync(file) ? readFileSync(file, 'utf8') : null);

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, brain: null } });
  const bots = await (await request.get('/api/bots')).json();
  bot = bots[0];
  mkdirSync(join(dataDir(), 'bots', bot.id), { recursive: true });
  keep(join(dataDir(), 'bots', bot.id, 'MEMORY.md'));
  keep(join(dataDir(), 'USER.md'));
  writeFileSync(join(dataDir(), 'bots', bot.id, 'MEMORY.md'), '# Gedächtnis\n\nDer Lieblingsfisch ist der Zander.\n');
  writeFileSync(join(dataDir(), 'USER.md'), '# Nutzer\n\nLieblingsgetränk: Holunderschorle.\n');
});

test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { brain: null } });
  // The shared USER.md and the Orbi's MEMORY.md belong to every spec: put them back.
  for (const [file, text] of originals) {
    if (text === null) rmSync(file, { force: true });
    else writeFileSync(file, text);
  }
});

const call = (route, body) => `/usr/bin/curl -s -w ' HTTP=%{http_code}\\n' -X POST -H "Authorization: Bearer $ORBITBOT_TOKEN" -H 'Content-Type: application/json' -d '${JSON.stringify(body)}' "$ORBITBOT_URL/api/orbi/brain/${route}"`;

test('settings shows that no folder is chosen', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'knowledge', anchor: null }, cancelable: true })));
  const content = page.locator('#settingsContent');
  await expect(content.getByText('Ein Ordner mit deinen Notizen auf dem Mac.')).toBeVisible();
  await expect(content.getByRole('button', { name: 'Ordner wählen' })).toBeVisible();
  await expect(content.getByRole('button', { name: 'Trennen' })).toHaveCount(0);
  await page.waitForTimeout(1200); // the settings window finishes opening
  await page.screenshot({ path: process.env.BRAIN_SHOTS ? `${process.env.BRAIN_SHOTS}/brain-none.png` : test.info().outputPath('brain-none.png') });
});

test('memory mode: search finds MEMORY.md and USER.md, write is refused and changes nothing', async ({ request }) => {
  const memory = join(dataDir(), 'bots', bot.id, 'MEMORY.md');
  const user = join(dataDir(), 'USER.md');
  const before = [readFileSync(memory, 'utf8'), readFileSync(user, 'utf8')];
  const out = await runAsOrbi(request, [
    call('search', { query: 'zander' }), call('search', { query: 'HOLUNDER' }),
    call('write', { path: 'Neu.md', mode: 'create', text: 'x' }), call('write', { path: 'MEMORY.md', mode: 'replace', text: 'x' }),
    'echo END',
  ].join('\n'));
  expect(out).toMatch(/"path":"MEMORY.md".*Zander.*"source":"memory".* HTTP=200/);
  expect(out).toMatch(/"path":"USER.md".*Holunderschorle.*"source":"memory".* HTTP=200/);
  expect(out.match(/brain_memory_mode.* HTTP=409/g)).toHaveLength(2);
  expect([readFileSync(memory, 'utf8'), readFileSync(user, 'utf8')]).toEqual(before);
});

test('the memory window of the search shows what every Orbi knows about the user (USER.md), marked "Über dich"', async ({ request, page }) => {
  const memory = await (await request.get(`/api/bots/${bot.id}/memory`)).json();
  expect(memory.text).toContain('Zander');
  expect(memory.user).toContain('Holunderschorle');
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.keyboard.press('ControlOrMeta+k');
  await page.keyboard.type(`${bot.name} Gedächtnis`);
  await page.locator('.search-hit', { hasText: `${bot.name} · Gedächtnis` }).click();
  const box = page.getByRole('dialog', { name: `Gedächtnis von ${bot.name}` }), entries = box.locator('.oo-entry');
  await box.locator('.st-details > summary').click(); // the single memories wait folded
  await expect(entries.filter({ hasText: 'Der Lieblingsfisch ist der Zander.' })).toHaveCount(1);
  await expect(entries.filter({ hasText: 'Lieblingsgetränk: Holunderschorle.' })).toHaveCount(1);
  await expect(box.getByText('Über dich (wissen alle Orbis)')).toBeVisible();
  await page.waitForTimeout(600); // the window has faded in
  await page.screenshot({ path: process.env.BRAIN_SHOTS ? `${process.env.BRAIN_SHOTS}/memory-about-you.png` : test.info().outputPath('memory-about-you.png') });
});

test('folder set, no Mac connected: search answers 503 brain_offline, never memory', async ({ request, page }) => {
  const saved = await request.put('/api/settings', { data: { brain: '~/Brain' } });
  expect(saved.ok()).toBeTruthy();
  const out = await runAsOrbi(request, [call('search', { query: 'Zander' }), 'echo END'].join('\n'));
  expect(out).toMatch(/brain_offline.* HTTP=503/);
  expect(out).not.toContain('Zander');
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'knowledge', anchor: null }, cancelable: true })));
  const content = page.locator('#settingsContent');
  await expect(content.getByText('~/Brain')).toBeVisible();
  await expect(content.getByRole('button', { name: 'Trennen' })).toBeVisible();
  await page.waitForTimeout(1200); // the settings window finishes opening
  await page.screenshot({ path: process.env.BRAIN_SHOTS ? `${process.env.BRAIN_SHOTS}/brain-set.png` : test.info().outputPath('brain-set.png') });
  // The notes view says plainly that the Mac is missing, and offers to try again.
  await content.getByRole('button', { name: /Notizen ansehen/ }).click();
  const offline = page.locator('.dialog.st-brain');
  await expect(offline.getByRole('alert')).toHaveText(/Mac ist gerade nicht verbunden/);
  await expect(offline.getByRole('button', { name: 'Erneut versuchen' })).toBeVisible();
  await offline.getByRole('button', { name: 'Fertig' }).click();
  await expect(offline).toHaveCount(0);
  await content.getByRole('button', { name: 'Ordner wählen' }).click();
  await expect(page.getByText(/Mac ist gerade nicht verbunden/)).toBeVisible();
  await content.getByRole('button', { name: 'Trennen' }).click();
  await expect(content.getByText('Ein Ordner mit deinen Notizen auf dem Mac.')).toBeVisible();
});

/**
 * A stand-in for the Mac app's bridge (HTTP on a Unix socket in MAC_SOCKET_DIR): `/mac/run` runs the command with `sh` in
 * its `cwd`, like the app runs it with `zsh -lc`. So the settings view runs the real Brain scripts on a real folder.
 */
function fakeMac(socket) {
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', chunk => { body += chunk; });
    request.on('end', () => {
      const answer = value => { const text = JSON.stringify(value); response.writeHead(200, { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(text), Connection: 'close' }); response.end(text); };
      if (request.url === '/mac/info') return answer({ name: 'Test-Mac', version: '0.0.0' });
      if (request.url !== '/mac/run') { response.writeHead(404, { 'Content-Length': 2 }); return response.end('{}'); }
      const { command, cwd } = JSON.parse(body);
      execFile('/bin/sh', ['-c', command], { cwd, maxBuffer: 1 << 20 }, (error, stdout, stderr) => answer({
        exitCode: error ? (typeof error.code === 'number' ? error.code : 1) : 0, stdout, stderr, stdoutTruncated: false, stderrTruncated: false, timedOut: false,
      }));
    });
  });
  return new Promise(done => server.listen(socket, () => done(server)));
}

test('with a folder on the Mac, the settings list, search and read the notes, read only', async ({ request, page }) => {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), 'orbitbot-brain-view-')));
  mkdirSync(join(folder, 'Projekte'), { recursive: true });
  mkdirSync(join(folder, '.obsidian'), { recursive: true });
  writeFileSync(join(folder, 'Projekte', 'Orbit Plan.md'), '---\ntags: [orbit]\nstatus: aktiv\n---\n# Orbit Plan\n\nDer **Zander** kommt am Freitag.\n\n- Schritt eins\n- Schritt zwei\n');
  writeFileSync(join(folder, 'Ärger.md'), '# Ärger\n\nNichts Besonderes.\n');
  writeFileSync(join(folder, 'Einkauf.md'), '# Einkauf\n\nMilch, Brot\n');
  writeFileSync(join(folder, 'notiz.txt'), 'Zander\n');
  writeFileSync(join(folder, '.obsidian', 'app.md'), 'Zander\n');
  const before = readFileSync(join(folder, 'Projekte', 'Orbit Plan.md'), 'utf8');
  const sockets = join(process.env.E2E_DATA, 'mac');
  mkdirSync(sockets, { recursive: true });
  const socket = join(sockets, 'brain-view.sock');
  rmSync(socket, { force: true });
  const mac = await fakeMac(socket);
  const themeBefore = (await (await request.get('/api/settings')).json()).theme;
  try {
    expect((await request.put('/api/settings', { data: { brain: folder } })).ok()).toBeTruthy();
    // The routes themselves: the list skips other files and hidden folders, a search finds the line.
    const list = await (await request.get('/api/brain/notes')).json();
    expect(list).toEqual({ folder, notes: ['Einkauf.md', 'Projekte/Orbit Plan.md', 'Ärger.md'], more: false });
    const found = await (await request.get(`/api/brain/notes?q=${encodeURIComponent('zander')}`)).json();
    expect(found.hits).toEqual([{ path: 'Projekte/Orbit Plan.md', line: 7, text: 'Der **Zander** kommt am Freitag.' }]);
    const bad = await request.get(`/api/brain/note?path=${encodeURIComponent('../geheim.md')}`);
    expect([bad.status(), (await bad.json()).code]).toEqual([400, 'brain_bad_path']);

    for (const theme of ['light', 'dark']) {
      await request.put('/api/settings', { data: { theme } });
      await page.emulateMedia({ colorScheme: theme });
      await page.goto('/');
      await expect(page.locator('#connection')).toHaveText(/Live/);
      await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'knowledge', anchor: null }, cancelable: true })));
      await page.locator('#settingsContent').getByRole('button', { name: /Notizen ansehen/ }).click();
      const view = page.locator('.dialog.st-brain');
      await expect(view.getByText(`${folder} · nur lesen`)).toBeVisible();
      await expect(view.getByText('3 Notizen')).toBeVisible();
      const rows = view.locator('[data-brain-note]');
      await expect(rows).toHaveText([/^Ärger/, /^Einkauf/, /^Orbit Plan\s*Projekte/]); // sorted like a person reads, the folder under the name
      await page.waitForTimeout(600); // the window finishes opening
      await shot(page, 'brain-view-list', { theme });

      // A search goes through the notes' text, not only their names.
      await view.getByRole('searchbox').fill('zander');
      await expect(view.getByText('1 Notiz mit „zander“')).toBeVisible();
      await expect(rows).toHaveCount(1);
      await expect(rows.first()).toContainText('Der **Zander** kommt am Freitag.');
      await view.getByRole('searchbox').fill('gibtesnicht');
      await expect(view.getByText('Keine Notiz mit „gibtesnicht“.')).toBeVisible();
      await view.getByRole('searchbox').fill('');
      await expect(rows).toHaveCount(3);

      // One note as Markdown: the front matter as a YAML block, the text formatted, nothing to edit.
      await rows.filter({ hasText: 'Orbit Plan' }).click();
      await expect(view.getByRole('heading', { name: 'Orbit Plan', level: 1 })).toBeVisible();
      await expect(view.locator('.markdown strong')).toHaveText('Zander');
      await expect(view.locator('.markdown li')).toHaveCount(2);
      await expect(view.locator('.code-block[data-language="yaml"]')).toContainText('status: aktiv');
      await expect(view.locator('textarea, [contenteditable="true"], input:not([type="search"])')).toHaveCount(0);
      await expect(view.getByRole('searchbox')).toBeHidden();
      await shot(page, 'brain-view-note', { theme });
      await view.getByRole('button', { name: 'Alle Notizen' }).click();
      await expect(rows).toHaveCount(3);
      await view.getByRole('button', { name: 'Fertig' }).click();
    }
    expect(readFileSync(join(folder, 'Projekte', 'Orbit Plan.md'), 'utf8')).toBe(before);

    // 2026-12-17: a note over 60 KB shows its start (it asked for a heading the view cannot take), more hits than fit say
    // so, a search word is text, and a note opened right after typing stays open.
    writeFileSync(join(folder, 'Lang.md'), `# Lang\n\n${'Eine lange Zeile mit Text.\n'.repeat(3000)}`);
    for (let index = 0; index < 12; index++) writeFileSync(join(folder, `Fisch ${index}.md`), 'nichts\n');
    const long = await (await request.get(`/api/brain/note?path=${encodeURIComponent('Lang.md')}`)).json();
    expect(long.cut).toBe(true);
    expect(long.text.length).toBeLessThanOrEqual(60 * 1024);
    expect(long.text.endsWith('Eine lange Zeile mit Text.\n')).toBe(true);
    expect((await (await request.get(`/api/brain/note?path=${encodeURIComponent('Einkauf.md')}`)).json()).cut).toBe(false);
    expect((await (await request.get(`/api/brain/notes?q=${encodeURIComponent('fisch')}`)).json()).more).toBe(true);
    expect((await (await request.get(`/api/brain/notes?q=${encodeURIComponent('zander')}`)).json()).more).toBe(false);
    await page.goto('/');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'knowledge', anchor: null }, cancelable: true })));
    await page.locator('#settingsContent').getByRole('button', { name: /Notizen ansehen/ }).click();
    const view = page.locator('.dialog.st-brain');
    const rows = view.locator('[data-brain-note]');
    await expect(rows.filter({ hasText: 'Lang' })).toHaveCount(1);
    await view.getByRole('searchbox').fill('<b>x</b> & y');
    await expect(view.getByText('Keine Notiz mit „<b>x</b> & y“.')).toBeVisible();
    await expect(view.locator('[data-brain-body] b')).toHaveCount(0);
    await view.getByRole('searchbox').fill('fisch');
    await expect(view.getByText('Die ersten Treffer mit „fisch“. Such genauer, um alle zu sehen.')).toBeVisible();
    await view.getByRole('searchbox').fill('');
    await expect(rows.filter({ hasText: 'Lang' })).toHaveCount(1);
    // Typing and a click in the same moment: the note stays, the search counts on the way back.
    await view.evaluate(dialog => {
      const input = dialog.querySelector('input[type="search"]');
      input.value = 'Einkauf';
      input.dispatchEvent(new Event('input', { bubbles: true }));
      [...dialog.querySelectorAll('[data-brain-note]')].find(row => row.dataset.brainNote === 'Lang.md').click();
    });
    await expect(view.getByText('Die Notiz ist sehr lang. Hier steht ihr Anfang, ganz liest du sie auf dem Mac.')).toBeVisible();
    await expect(view.getByRole('heading', { name: 'Lang', level: 1 })).toBeVisible();
    await page.waitForTimeout(500); // past the search's wait
    await expect(view.getByRole('heading', { name: 'Lang', level: 1 })).toBeVisible();
    await expect(view.getByRole('searchbox')).toBeHidden();
    await view.getByRole('button', { name: 'Alle Notizen' }).click();
    await expect(view.getByText('1 Notiz mit „Einkauf“')).toBeVisible();
    await view.getByRole('button', { name: 'Fertig' }).click();
  } finally {
    await request.put('/api/settings', { data: { brain: null, theme: themeBefore } });
    await new Promise(done => mac.close(done));
    rmSync(socket, { force: true });
    rmSync(folder, { recursive: true, force: true });
  }
});
