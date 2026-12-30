import { expect, test } from '@playwright/test';
import { chooseOption, motionDone, openPanel, openRoutines } from './helpers.js';

// Clicks and jumps that came to nothing: while the list is replaced after a lost connection, behind the open settings,
// or while a working Orbi draws the routines anew.

const NAME = 'E2E Klickweg';
let bot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'light', language: 'de' } });
  for (const old of await (await request.get('/api/bots')).json()) if (old.name === NAME) await request.delete(`/api/bots/${old.id}`);
  bot = await (await request.post('/api/bots', { data: { name: NAME } })).json();
});
test.afterAll(async ({ request }) => { if (bot) await request.delete(`/api/bots/${bot.id}`); });

const resync = page => page.evaluate(() => { window.dispatchEvent(new CustomEvent('orbit:resync')); });
const settings = (page, name) => page.evaluate(target => { window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })); }, name);
const live = page => expect(page.locator('#connection')).toHaveText(/Live/);
const rowsOf = count => Array.from({ length: count }, (_, i) => ({ id: i + 1, botId: bot.id, role: i % 2 ? 'bot' : 'user', text: `Zeile ${i + 1}`, at: Date.now() - (count - i) * 1000, status: 'done' }));
/** Serves `rows` as the chat; `hold(url)` may return a promise to wait for, or 'fail'. */
async function history(page, rows, hold = () => null) {
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, async route => {
    if (route.request().method() !== 'GET') return route.fallback();
    const url = new URL(route.request().url());
    if (await hold(url) === 'fail') return route.fulfill({ status: 500, json: { error: 'kaputt' } });
    const before = Number(url.searchParams.get('before') || Infinity), limit = Number(url.searchParams.get('limit') || 200);
    return route.fulfill({ json: rows.filter(row => row.id < before).slice(-limit) }).catch(() => {});
  });
}
async function openHit(page, message) {
  await page.route(/\/api\/search\?/, route => route.fulfill({ json: { hits: [{ kind: 'message', chatType: 'bot', chatId: bot.id, message }] } }));
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('nadel');
  await page.locator('.search-hit', { hasText: 'Nadel' }).click();
}
/** A read that waits until the test lets it go. */
function gate() { let open; const wait = new Promise(resolve => { open = resolve; }); return { wait, open }; }

/** Reloads the open chat as after a lost connection and waits until its new list is in place. */
async function replaceList(page) {
  const fresh = page.waitForResponse(response => new URL(response.url()).pathname === `/api/bots/${bot.id}/messages` && !new URL(response.url()).search);
  await resync(page);
  await fresh;
  await page.waitForTimeout(100);
}

test('a hit is reached although a reload replaces the list while older messages load', async ({ page }) => {
  const rows = rowsOf(450); rows[9].text = 'Die Nadel';
  const held = gate(); let holding = false, asked = 0;
  await history(page, rows, url => { if (holding && url.searchParams.has('before') && asked++ === 0) return held.wait; });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn [data-message-id="450"]')).toBeVisible();
  holding = true;
  await openHit(page, rows[9]);
  await expect.poll(() => asked).toBe(1);
  await replaceList(page);
  held.open();
  await expect(page.locator('#chatColumn [data-message-id="10"]')).toBeInViewport();
  await expect(page.getByText('Die Nachricht ist nicht mehr da.')).toHaveCount(0);
});

test('"load older" still loads when a reload replaces the list meanwhile', async ({ page }) => {
  const held = gate(); let asked = 0;
  await history(page, rowsOf(450), url => { if (url.searchParams.has('before') && asked++ === 0) return held.wait; });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn [data-message-id="450"]')).toBeVisible();
  const count = () => page.locator('#chatColumn [data-message-id]').count(), before = await count();
  await page.locator('#chatColumn [data-load-more]').evaluate(button => { button.click(); });
  await expect.poll(() => asked).toBe(1);
  await replaceList(page);
  held.open();
  await expect.poll(count).toBeGreaterThan(before);
});

for (const fails of [false, true]) test(`a hit in a chat whose first page takes three seconds ${fails ? 'and fails says only that' : 'is reached'}`, async ({ page, request }) => {
  const other = (await (await request.get('/api/bots')).json()).find(item => item.id !== bot.id) || await (await request.post('/api/bots', { data: { name: 'Orbi' } })).json();
  const rows = rowsOf(20); rows[2].text = 'Die Nadel';
  await history(page, rows, () => new Promise(resolve => setTimeout(resolve, 3000, fails ? 'fail' : null)));
  await page.goto(`/#bot=${other.id}`);
  await live(page);
  const said = [];
  await page.exposeFunction('said', text => { said.push(text); });
  await page.evaluate(() => { new MutationObserver(() => { if (document.body.textContent.includes('nicht mehr da')) window.said('gone'); }).observe(document.body, { childList: true, subtree: true }); });
  await openHit(page, rows[2]);
  if (fails) await expect(page.locator('.main').getByRole('button', { name: 'Erneut versuchen' }).first()).toBeVisible({ timeout: 10000 });
  else await expect(page.locator('[data-message-id="3"].flash, [data-message-id="3"] .flash')).toHaveCount(1, { timeout: 10000 });
  await page.waitForTimeout(200);
  expect(said).toEqual([]);
});

test('Escape closes the search over the settings first, then the settings', async ({ page }) => {
  await page.goto('/'); await live(page);
  await settings(page, 'general');
  await expect(page.locator('.st-window.open')).toBeVisible();
  await page.keyboard.press('ControlOrMeta+k');
  await expect(page.locator('#globalSearchInput')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('.command__backdrop:not([data-exiting])')).toHaveCount(0);
  await expect(page.locator('.st-window.open')).toBeVisible();
  await motionDone(page);
  await page.keyboard.press('Escape');
  await expect(page.locator('.st-window.open')).toHaveCount(0);
});

test('a chat chosen in the search or by its number comes to the front of the settings', async ({ page }) => {
  await page.goto('/'); await live(page);
  await settings(page, 'general');
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill(NAME);
  await page.locator('.search-hit', { hasText: NAME }).first().click();
  await expect(page.locator('.st-window.open')).toHaveCount(0);
  await expect(page.locator('#chatName')).toHaveText(NAME);
  await settings(page, 'general');
  await expect(page.locator('.st-window.open')).toBeVisible();
  await page.keyboard.press('ControlOrMeta+1');
  await expect(page.locator('.st-window.open')).toHaveCount(0);
});

test('a new Orbi and a text for the message field are not hidden behind the settings', async ({ page }) => {
  await page.goto(`/#bot=${bot.id}`); await live(page);
  await settings(page, 'general');
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Neuer Orbi');
  await page.locator('.search-hit', { hasText: 'Neuer Orbi' }).first().click();
  await expect(page.locator('.modal.open')).toBeVisible();
  await expect(page.locator('.st-window.open')).toHaveCount(0); // its chat opens after saving
  await page.keyboard.press('Escape');
  await expect(page.locator('.modal.open')).toHaveCount(0);
  await settings(page, 'general');
  await expect(page.locator('.st-window.open')).toBeVisible();
  // "Neue Routine" ends with a text in the message field.
  await page.evaluate(botId => window.dispatchEvent(new CustomEvent('orbit:compose', { detail: { botId, prefix: 'Neue Routine: ' } })), bot.id);
  await expect(page.locator('#chatInput')).toHaveValue('Neue Routine: ');
  await expect(page.locator('.st-window.open')).toHaveCount(0);
  await expect(page.locator('#chatInput')).toBeFocused();
  await page.locator('#chatInput').fill('');
});

test('the settings show what the reload after a lost connection brings, and the old value can be chosen again', async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme: 'dark' } });
  await page.goto('/'); await live(page);
  await settings(page, 'general');
  const theme = () => page.locator('#setting-theme').evaluate(element => element.value);
  await expect.poll(theme).toBe('dark');
  await page.locator('#setting-theme .select__trigger').focus();
  // Another window chose "light" while this one heard nothing: only the reload after the reconnect brings it.
  await page.evaluate(async () => {
    const { applyAppSettings, store } = await import('/assets/core/app.js');
    applyAppSettings({ ...store.get().appSettings, theme: 'light' });
  });
  await expect.poll(theme).toBe('light');
  await expect(page.locator('#setting-theme .select__trigger')).toBeFocused();
  const saved = page.waitForRequest(sent => sent.method() === 'PUT' && sent.url().endsWith('/api/settings') && sent.postData().includes('"dark"'));
  await chooseOption(page, '#setting-theme', 'dark');
  await saved;
  await expect.poll(theme).toBe('dark');
  await request.put('/api/settings', { data: { theme: 'light' } });
});

test('an open list in the settings survives a change from another window', async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme: 'light' } });
  await page.goto('/'); await live(page);
  await settings(page, 'general');
  const opener = page.locator('#settingsContent .select__trigger').first();
  await opener.click();
  await expect(page.locator('.popover:not([data-exiting])')).toBeVisible();
  const kept = await opener.elementHandle();
  await page.evaluate(async () => {
    const { applyAppSettings, store } = await import('/assets/core/app.js');
    applyAppSettings({ ...store.get().appSettings, sound: !store.get().appSettings.sound });
  });
  expect(await kept.evaluate(el => el.isConnected)).toBe(true);
  await expect(page.locator('.popover:not([data-exiting])')).toBeVisible();
  await page.keyboard.press('Escape');
});

test('routines: a click counts although a working Orbi redraws in between; a reload keeps the list and the focus', async ({ page, request }) => {
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Morgenblick', instruction: 'Fasse den Tag zusammen', cron: '0 8 1 1 *' } })).json();
  try {
    await page.goto(`/#bot=${bot.id}`); await live(page);
    await openRoutines(page);
    const row = page.locator(`#rtAll [data-routine="${made.id}"]`), opener = row.locator('.rt-row-text');
    await expect(opener).toBeVisible();
    await motionDone(page);
    // Asking again reads the list and draws it anew; it is over once the answer is here and painted.
    const step = async () => {
      const answer = page.waitForResponse(response => response.url().endsWith(`/api/bots/${bot.id}/routines`));
      await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines')));
      await (await answer).finished();
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    };
    await opener.hover();
    await page.mouse.down();
    await step();
    await page.mouse.up();
    await expect(opener).toHaveAttribute('aria-expanded', 'true');

    const toggle = row.locator('[data-toggle]');
    await page.route(`**/api/routines/${made.id}`, route => route.request().method() === 'PATCH' ? route.fulfill({ status: 500, json: { error: 'kaputt' } }) : route.fallback());
    await toggle.evaluate(input => { input.click(); });
    await expect(toggle).toBeChecked(); // moved back
    await step();
    await expect(toggle).toBeChecked();

    await opener.focus();
    const held = gate();
    await page.route(url => url.pathname === `/api/bots/${bot.id}/routines`, async route => { await held.wait; return route.fallback(); });
    await resync(page);
    await page.waitForTimeout(200);
    await expect(opener).toBeFocused();
    held.open();
    await page.waitForTimeout(300);
    await expect(opener).toBeFocused();
  } finally { await request.delete(`/api/routines/${made.id}`); }
});

test('a folder with one file says "1 Datei"', async ({ page }) => {
  await page.route(url => url.pathname === `/api/bots/${bot.id}/attachments`, route => route.fulfill({ json: [{ id: 'f1', name: 'Belege', mediaType: 'inode/directory', size: 1200, files: 1, createdAt: Date.now() }] }));
  await page.goto(`/#bot=${bot.id}`); await live(page);
  await openPanel(page);
  await page.locator('#tabs [data-t="bibliothek"]').click();
  await expect(page.locator('.oo-file', { hasText: 'Belege' })).toHaveAttribute('title', /1 Datei(?!en)/);
});

test('the installation of dictation outlives a short break of the connection', async ({ page }) => {
  await page.route('**/api/speech/install', route => route.fulfill({ json: { id: 'job1' } }));
  let asked = 0;
  await page.route('**/api/logins/job1', route => ++asked === 1 ? route.abort() : route.fulfill({ json: { id: 'job1', status: 'failed', error: 'Ende der Probe' } }));
  await page.goto('/'); await live(page);
  await settings(page, 'workspace');
  await page.locator('[data-action="install-speech"]').click();
  await expect.poll(() => asked, { timeout: 20000 }).toBeGreaterThan(1);
});

test.describe('in Berlin after the change to summer time', () => {
  test.use({ timezoneId: 'Europe/Berlin' });
  test('the cost chart has every day once, each from midnight', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2027-03-31T12:00:00+02:00'));
    let from = 0;
    const run = at => ({ id: at, botId: bot.id, harness: 'claude', model: 'x', startedAt: at, endedAt: at + 1000, costUsd: 1, status: 'done' });
    const runs = ['2027-03-25T09:00:00+01:00', '2027-03-28T00:30:00+01:00', '2027-03-28T23:30:00+02:00'].map(at => run(+new Date(at)));
    await page.route('**/api/usage?*', route => { from = Number(new URL(route.request().url()).searchParams.get('from')); return route.fulfill({ json: { runs, providers: [] } }); });
    await page.goto('/'); await live(page);
    await settings(page, 'usage');
    const content = page.locator('#settingsContent');
    await expect(content).toContainText('25.');
    expect(from).toBe(+new Date('2027-03-25T00:00:00+01:00'));
    const html = await content.innerHTML();
    expect([...new Set([...html.matchAll(/(\d+)\. März: /g)].map(match => Number(match[1])))]).toEqual([25, 26, 27, 28, 29, 30, 31]);
    expect(html).toMatch(/28\. März: [^"<]*2,00/);
  });
});

test('a press on an approval tile counts although the rules arrive and redraw the page under it', async ({ page, request }) => {
  await request.put('/api/settings', { data: { approvalMode: 'auto' } });
  try {
    const held = gate(), saved = [];
    await page.route(url => url.pathname === '/api/approval-rules', async route => {
      if (route.request().method() === 'GET') await held.wait;
      return route.fallback();
    });
    page.on('request', sent => { if (sent.method() === 'PUT' && new URL(sent.url()).pathname === '/api/settings') saved.push(sent.postDataJSON()); });
    await page.goto('/');
    await live(page);
    await settings(page, 'security');
    const tile = page.locator('.st-mode[data-mode="ask"]');
    await expect(tile).toBeVisible();
    await motionDone(page);
    await tile.hover();
    await page.mouse.down();
    held.open();
    await expect(page.locator('.st-grid')).toBeVisible();
    await page.mouse.up();
    await expect(tile).toHaveAttribute('aria-checked', 'true');
    await expect.poll(() => saved).toEqual([{ approvalMode: 'ask' }]);
  } finally { await request.put('/api/settings', { data: { approvalMode: 'auto' } }); }
});
