import { expect, test } from '@playwright/test';
import { openRoutines } from './helpers.js';

// A switch flips at once and stays usable while its save hangs: the last press counts and is sent after the one on its way.
// A save that fails moves the switch back and says so.

/** Holds every writing request to `match` until the test answers it, one by one. */
async function hold(page, match) {
  const held = [];
  await page.route(match, route => (route.request().method() === 'GET' ? route.fallback() : new Promise(done => held.push({
    body: route.request().postDataJSON(),
    pass: () => route.fallback().then(done),
    fail: () => route.fulfill({ status: 500, json: { error: 'kaputt' } }).then(done),
  }))));
  return held;
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);
async function start(page) {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
}
/** The hidden input is what is read; the thumb that is seen follows data-selected. */
async function shows(page, selector, on) {
  await expect(page.locator(selector)).toBeChecked({ checked: on });
  const seen = page.locator(`.switch:has(${selector})`);
  if (on) await expect(seen).toHaveAttribute('data-selected', /.*/);
  else await expect(seen).not.toHaveAttribute('data-selected');
}
// Found and pressed in one go, like a person: the list may be drawn anew at any moment, and a node replaced in between hears nothing.
const press = (page, selector) => page.evaluate(target => document.querySelector(target).click(), selector);

test.beforeEach(async ({ request, page }) => {
  // As in menu-motion.spec.js: MENU_ASSETS serves the checkout's files over a server built earlier.
  if (process.env.MENU_ASSETS) await page.route(/\/assets\//, route => route.fulfill({ path: `${process.env.MENU_ASSETS}/${new URL(route.request().url()).pathname.replace(/^\/assets\//, '')}` }));
  await request.put('/api/settings', { data: { setupDone: true, reduceMotion: 'system' } });
  await request.put('/api/checkin', { data: { enabled: false } });
});

for (const [name, key, url, field] of [
  ['Proaktiv', 'checkin.enabled', '**/api/checkin', body => body.enabled],
  ['Bewegung reduzieren', 'reduceMotion', '**/api/settings', body => body.reduceMotion === 'on'],
]) {
  test(`${name}: pressed again while the save hangs, the last press is sent`, async ({ page }) => {
    await start(page);
    await settings(page, 'general');
    const selector = `input[data-toggle="${key}"]`;
    await shows(page, selector, false);
    const held = await hold(page, url);
    await press(page, selector);
    await shows(page, selector, true);
    await expect.poll(() => held.length).toBe(1);
    await press(page, selector);
    await shows(page, selector, false);
    await press(page, selector);
    await press(page, selector);
    expect(held.length).toBe(1);
    await held[0].pass();
    await expect.poll(() => held.length).toBe(2);
    expect(field(held[1].body)).toBe(false);
    await shows(page, selector, false); // the first answer does not move it back
    await held[1].pass();
    await page.waitForTimeout(300);
    expect(held.length).toBe(2);
    await shows(page, selector, false);
  });

  test(`${name}: a save that fails moves the switch back and says so`, async ({ page }) => {
    await start(page);
    await settings(page, 'general');
    const selector = `input[data-toggle="${key}"]`;
    const held = await hold(page, url);
    await press(page, selector);
    await shows(page, selector, true);
    await expect.poll(() => held.length).toBe(1);
    await held[0].fail();
    await shows(page, selector, false);
    await expect(page.getByText(/^Nicht gespeichert\./)).toBeVisible();
  });
}

test('an approval exception: the last press counts, a failure moves it back', async ({ page, request }) => {
  for (const rule of await (await request.get('/api/approval-rules')).json()) await request.delete(`/api/approval-rules/${rule.id}`);
  await start(page);
  await settings(page, 'security');
  await page.locator('#sec-rules').click();
  const selector = 'input[data-toggle="except.loeschen"]';
  await shows(page, selector, false);
  const held = await hold(page, '**/api/approval-rules**');
  await press(page, selector);
  await shows(page, selector, true);
  await expect.poll(() => held.length).toBe(1);
  await press(page, selector);
  await shows(page, selector, false);
  await held[0].pass();
  await expect.poll(() => held.length).toBe(2); // the rule is taken away again
  await held[1].pass();
  await expect.poll(async () => (await (await request.get('/api/approval-rules')).json()).length).toBe(0);
  await shows(page, selector, false);
  await press(page, selector);
  await expect.poll(() => held.length).toBe(3);
  await held[2].fail();
  await shows(page, selector, false);
  await expect(page.getByText(/^Nicht gespeichert\./)).toBeVisible();
});

test('a routine switch: the last press counts, a failure moves it back', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json())[0];
  for (const routine of await (await request.get(`/api/bots/${bot.id}/routines`)).json()) await request.delete(`/api/routines/${routine.id}`);
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Blumen', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } })).json();
  await start(page);
  await openRoutines(page);
  const selector = `input[data-toggle="${made.id}"]`;
  const held = await hold(page, `**/api/routines/${made.id}`);
  await press(page, selector);
  await shows(page, selector, false);
  await expect.poll(() => held.length).toBe(1);
  await press(page, selector);
  await shows(page, selector, true);
  await held[0].pass();
  await expect.poll(() => held.length).toBe(2);
  expect(held[1].body).toEqual({ enabled: true });
  await shows(page, selector, true);
  await held[1].pass();
  await press(page, selector);
  await expect.poll(() => held.length).toBe(3);
  await held[2].fail();
  await shows(page, selector, true);
});

test('a finished one-time routine stays off and asks for a new time', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json())[0];
  for (const routine of await (await request.get(`/api/bots/${bot.id}/routines`)).json()) await request.delete(`/api/routines/${routine.id}`);
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Blumen', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } })).json();
  await page.route(/\/api\/(bots\/[^/]+\/)?routines(\?|$)/, async route => {
    const response = await route.fetch();
    await route.fulfill({ response, json: (await response.json()).map(item => (item.id === made.id ? { ...item, enabled: false, onceAt: 1 } : item)) });
  });
  await start(page);
  await openRoutines(page);
  const selector = `input[data-toggle="${made.id}"]`;
  await shows(page, selector, false);
  await press(page, selector);
  await expect(page.getByRole('dialog')).toHaveCount(2);
  await shows(page, selector, false);
});
