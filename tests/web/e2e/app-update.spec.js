import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// The Mac app found a newer version (ADR 42): the button at the foot of the sidebar, the question, the menu and the settings.
// The app itself is played by the page. With SHOTS_DIR set the spec also saves screenshots.

const NOTES = [['Neue Karten', 'Sie sind breiter und besser zu lesen.'], ['Schneller', 'Lange Chats öffnen sich sofort.']];
const shot = async (page, name) => { if (process.env.SHOTS_DIR) await page.screenshot({ path: join(process.env.SHOTS_DIR, `${name}.png`) }); };

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'light', sidebar: { width: 335, collapsed: false } } }); });

/** `update` is what the app knows; `null` is an app from before 0.5.13. */
async function start(page, update, { theme = 'light', mini = false, install = '' } = {}) {
  await page.request.put('/api/settings', { data: { theme, sidebar: { width: 335, collapsed: mini } } });
  await page.addInitScript(([status, error]) => {
    window.calls = []; window.update = status; window.auto = true;
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      window.calls.push([command, args]);
      if (command === 'app_status') return { openAtLogin: false, backgroundWork: true, server: 'root@example', ...(window.update && { updates: { version: '0.5.13', auto: window.auto } }) };
      if (command.startsWith('app_update') && !window.update) throw new Error(`Command ${command} not found`);
      if (command === 'app_update_status') return window.update;
      // Like the app, a check stays open while it downloads (`window.hold`, ended with `window.finish()`).
      if (command === 'app_update_check') { await new Promise(done => { if (window.hold) window.finish = done; else setTimeout(done, 300); }); if (window.found) window.update = window.found; return window.update; }
      if (command === 'app_update_auto') { window.auto = args.enabled; return { enabled: args.enabled }; }
      if (command === 'app_update_install' && error) throw error;
      return null;
    } } };
  }, [update, install]);
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await motionDone(page);
}
const ready = { state: 'ready', version: '0.5.99', date: '2027-01-02', notes: NOTES };
const calls = page => page.evaluate(() => window.calls.map(([command]) => command));

for (const theme of ['light', 'dark']) for (const mini of [false, true]) {
  test(`${theme}, ${mini ? 'narrow' : 'full'}: a blue button stands in the foot when a version is ready`, async ({ page }) => {
    await start(page, ready, { theme, mini });
    const button = page.locator('#sbUpdate');
    await expect(button).toBeVisible();
    await expect(button).toHaveAccessibleName('Update: Eine neue Version ist verfügbar');
    await expect(button).toHaveAttribute('title', 'Zum Aktualisieren neu starten');
    const place = await page.evaluate(() => {
      const box = selector => document.querySelector(selector).getBoundingClientRect(), a = box('#sbUpdate'), b = box('#sbPlugins'), side = box('.side');
      return { size: [a.width, a.height], beside: b.left - a.right, above: b.top - a.bottom, level: a.top - b.top, middle: a.left + a.width / 2 - b.left - b.width / 2, inside: a.left > side.left && a.right < side.right,
        colour: getComputedStyle(document.querySelector('#sbUpdate')).backgroundColor, app: getComputedStyle(document.querySelector('.sb-dot, #sbUpdate')).getPropertyValue('--accent-app') };
    });
    expect(place.size[1]).toBe(36);
    if (mini) expect(place.size[0]).toBe(36); // the sign alone
    else await expect(button).toHaveText('Update');
    expect(place.inside).toBe(true);
    if (mini) expect(Math.abs(place.middle)).toBeLessThan(.6);
    else { expect(Math.abs(Math.abs(place.level))).toBeLessThan(.6); expect(place.beside > 0 ? place.beside : -place.beside - 36 - place.size[0]).toBeCloseTo(8, 0); }
    await shot(page, `update-knopf-${mini ? 'mini' : 'voll'}-${theme}`);
  });
}

test('the click asks first, "not now" keeps the button, "update" hands over to the app', async ({ page }) => {
  await start(page, ready);
  await page.locator('#sbUpdate').click();
  const dialog = page.getByRole('alertdialog', { name: 'Update bereit' });
  await expect(dialog).toContainText('0.5.99 ist da');
  // What is new stands in the card, and the card inside the edges of the sidebar.
  await expect(dialog.getByRole('listitem')).toHaveText(['Neue Karten', 'Schneller']);
  await motionDone(page);
  const edges = await dialog.evaluate(card => { const a = card.getBoundingClientRect(), b = document.querySelector('.side').getBoundingClientRect(); return [a.left - b.left, b.right - a.right, b.bottom - a.bottom]; });
  for (const edge of edges) expect(edge).toBeGreaterThan(4);
  await shot(page, 'update-frage');
  await dialog.locator('.up-news').click();
  const news = page.getByRole('dialog', { name: 'Neu in OrbitBot 0.5.99' });
  await expect(news.locator('.wn-words .wn-pane')).toHaveCount(2);
  await page.keyboard.press('ArrowRight');
  await expect(news.getByRole('button', { name: 'Seite 2 von 2' })).toHaveAttribute('aria-current', 'step');
  await page.keyboard.press('Escape');
  await expect(news).toBeHidden();
  await dialog.getByRole('button', { name: 'Schließen' }).click();
  await expect(dialog).toBeHidden();
  expect(await calls(page)).not.toContain('app_update_install');
  await page.locator('#sbUpdate').click();
  await dialog.getByRole('button', { name: 'Aktualisieren' }).click();
  await expect.poll(() => calls(page)).toContain('app_update_install');
});

test('when the app refuses, the page says why and the button stays', async ({ page }) => {
  await start(page, ready, { install: 'Es wurde nichts installiert, weil sich dein Server von hier nicht aktualisieren lässt.' });
  await page.locator('#sbUpdate').click();
  await page.getByRole('alertdialog', { name: 'Update bereit' }).getByRole('button', { name: 'Aktualisieren' }).click();
  const failed = page.getByRole('alertdialog', { name: 'Das Update hat nicht geklappt' });
  await expect(failed).toContainText('weil sich dein Server von hier nicht aktualisieren lässt');
  await expect(failed.getByRole('button', { name: 'Erneut versuchen' })).toBeVisible();
  await failed.getByRole('button', { name: 'Schließen' }).click();
  await expect(failed).toBeHidden();
  await expect(page.locator('#sbUpdate')).toBeVisible();
});

test('a ring shows how far the download is, and pressing it opens the card with the progress', async ({ page }) => {
  await start(page, { state: 'downloading', version: '0.5.99', percent: 45 });
  const ring = page.locator('#sbUpdate');
  await expect(ring).toHaveAttribute('title', 'Update wird heruntergeladen … 45 %');
  await shot(page, 'update-laedt');
  await ring.click();
  const card = page.getByRole('alertdialog', { name: 'Neue Version wird geladen' });
  await expect(card).toContainText('45 %');
  await motionDone(page);
  await shot(page, 'update-karte-laedt');
  await page.evaluate(status => { window.update = status; }, ready);
  // The same card turns into the question once the version is there.
  await expect(page.getByRole('alertdialog', { name: 'Update bereit' })).toBeVisible();
  await expect(page.locator('.update-card')).toHaveCount(1);
});

test('the profile menu names the new version and opens the question', async ({ page }) => {
  await start(page, ready);
  await page.locator('#sbProfile').click();
  await motionDone(page);
  await shot(page, 'update-menue');
  await page.getByRole('menuitem', { name: 'Neues Update verfügbar' }).click();
  await expect(page.getByRole('alertdialog', { name: 'Update bereit' })).toBeVisible();
});

test('the settings look by hand and switch the look by itself off', async ({ page }) => {
  await start(page, { state: 'none' });
  await expect(page.locator('#sbUpdate')).toBeHidden();
  await page.evaluate(() => dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general', anchor: 'app' } })));
  const row = page.locator('.st-update');
  await page.evaluate(() => { window.hold = true; }); // the look stays open until it was seen
  await row.getByRole('button', { name: 'Nach Updates suchen' }).click();
  await expect(row).toContainText('Suche nach Updates');
  await page.waitForFunction(() => window.finish);
  await page.evaluate(() => { window.hold = false; window.finish(); });
  await expect(row).toContainText('OrbitBot ist auf dem neuesten Stand.');
  await page.getByRole('switch', { name: 'Updates automatisch laden' }).click({ force: true });
  await expect.poll(() => page.evaluate(() => window.auto)).toBe(false);
  await motionDone(page);
  await shot(page, 'update-einstellungen');
  // Only the next look finds it: the page's own status read a second after the first look must not change the button first.
  await page.evaluate(status => { window.found = status; }, ready);
  await row.getByRole('button', { name: 'Nach Updates suchen' }).click();
  await row.getByRole('button', { name: 'Aktualisieren' }).click();
  await expect(page.getByRole('alertdialog', { name: 'Update bereit' })).toBeVisible();
});

test('an app from before 0.5.13 shows nothing of it', async ({ page }) => {
  await start(page, null);
  await expect(page.locator('#sbUpdate')).toBeHidden();
  await page.evaluate(() => dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' } })));
  await expect(page.getByText('Beim Anmelden öffnen')).toBeVisible();
  await expect(page.locator('.st-update')).toHaveCount(0);
});

test('"Nach Updates suchen" in the menu of the app always gets an answer', async ({ page }) => {
  await start(page, { state: 'none' });
  await page.evaluate(() => { dispatchEvent(new CustomEvent('orbit:check-updates')); });
  const answer = page.getByRole('dialog', { name: 'OrbitBot ist auf dem neuesten Stand' });
  await expect(answer).toContainText(/Du nutzt Version \d+\.\d+\.\d+\./);
  await motionDone(page);
  await shot(page, 'update-aktuell');
  await answer.getByRole('button', { name: 'OK' }).click();
  await expect(answer).toBeHidden();
  await page.evaluate(status => { window.update = status; dispatchEvent(new CustomEvent('orbit:check-updates')); }, ready);
  await expect(page.getByRole('alertdialog', { name: 'Update bereit' })).toBeVisible();
});

const broken = { state: 'error', version: '0.5.99', error: 'Das Laden ist abgebrochen.' };

test('a download that fails after the card was closed keeps the button, and "Erneut" shows the new one', async ({ page }) => {
  await start(page, { state: 'downloading', version: '0.5.99', percent: 45 });
  const button = page.locator('#sbUpdate');
  await button.click();
  await page.locator('.update-card .up-x').click();
  await expect(page.locator('.update-card')).toBeHidden();
  await page.evaluate(status => { window.update = status; }, broken);
  await expect(button).toHaveClass(/failed/);
  await expect(button).toHaveAccessibleName('Update gescheitert');
  await button.click();
  const failed = page.getByRole('alertdialog', { name: 'Das Update hat nicht geklappt' });
  await expect(failed).toContainText('Das Laden ist abgebrochen.');
  await page.evaluate(() => { window.hold = true; });
  await failed.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(page.getByRole('alertdialog', { name: 'Suche …' })).toBeVisible();
  await page.evaluate(() => { window.update = { state: 'downloading', version: '0.5.99', percent: 10 }; });
  await expect(page.getByRole('alertdialog', { name: 'Neue Version wird geladen' })).toContainText('10 %');
  await page.evaluate(status => { window.update = status; window.finish(); }, ready);
  await expect(page.getByRole('alertdialog', { name: 'Update bereit' })).toContainText('Startet kurz neu');
  expect(await calls(page)).not.toContain('app_update_install');
});

test('working Orbis are named before the restart, and "Trotzdem" restarts', async ({ page }) => {
  await start(page, ready);
  await page.evaluate(async () => {
    const { store } = await import('/assets/core/app.js');
    store.set({ bots: store.get().bots.map(bot => ({ ...bot, working: true })) });
  });
  await page.locator('#sbUpdate').click();
  const dialog = page.locator('.update-card');
  await dialog.getByRole('button', { name: 'Aktualisieren' }).dblclick();
  await expect(dialog).toContainText(/(arbeitet|arbeiten) noch/);
  // Neither the double click nor what follows it may answer: "Anyway" never has the keyboard.
  await expect(dialog.getByRole('button', { name: 'Trotzdem' })).not.toBeFocused();
  expect(await calls(page)).not.toContain('app_update_install');
  await motionDone(page);
  const height = await dialog.evaluate(card => card.offsetHeight);
  await dialog.getByRole('button', { name: 'Trotzdem' }).click();
  await expect.poll(() => calls(page)).toContain('app_update_install');
  await expect(dialog).toHaveAttribute('data-state', 'install');
  await motionDone(page);
  expect(await dialog.evaluate(card => card.offsetHeight)).toBe(height); // the restart fills the card as it stands
});

test('the news window over the card keeps the keyboard when the last Orbi finishes', async ({ page }) => {
  await start(page, ready);
  const work = working => page.evaluate(async working => {
    const { store } = await import('/assets/core/app.js');
    store.set({ bots: store.get().bots.map(bot => ({ ...bot, working })) });
  }, working);
  await work(true);
  await page.locator('#sbUpdate').click();
  const dialog = page.locator('.update-card');
  await dialog.getByRole('button', { name: 'Aktualisieren' }).click();
  await expect(dialog).toHaveAttribute('data-state', 'working');
  await dialog.getByRole('button', { name: 'Alles Neue ansehen' }).click();
  const above = () => page.evaluate(() => !!document.activeElement.closest('.modal') && !document.activeElement.closest('.update-card'));
  await expect.poll(above).toBe(true);
  await work(false);
  await expect(dialog).toHaveAttribute('data-state', 'ready');
  expect(await above()).toBe(true); // Enter belongs to the news, not to the restart below
  expect(await calls(page)).not.toContain('app_update_install');
});

test('a click into the news window over the card does not hand Enter to the restart when the last Orbi finishes', async ({ page }) => {
  await start(page, ready);
  const work = working => page.evaluate(async working => {
    const { store } = await import('/assets/core/app.js');
    store.set({ bots: store.get().bots.map(bot => ({ ...bot, working })) });
  }, working);
  await work(true);
  await page.locator('#sbUpdate').click();
  const dialog = page.locator('.update-card');
  await dialog.getByRole('button', { name: 'Aktualisieren' }).click();
  await expect(dialog).toHaveAttribute('data-state', 'working');
  await dialog.getByRole('button', { name: 'Alles Neue ansehen' }).click();
  await motionDone(page);
  await page.locator('.wn-words .wn-pane.on h3').click(); // nothing there takes the focus
  expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);
  await work(false);
  await expect(dialog).toHaveAttribute('data-state', 'ready');
  expect(await page.evaluate(() => !!document.activeElement.closest('.update-card'))).toBe(false);
  await page.keyboard.press('Enter');
  expect(await calls(page)).not.toContain('app_update_install');
});

test('the fill only moves forward from loading to restart, and the install does not wait for the motion', async ({ page }) => {
  await start(page, { state: 'downloading', version: '0.5.99', percent: 45 });
  await page.locator('#sbUpdate').click();
  const fill = page.locator('.update-card .up-fill');
  const share = () => fill.evaluate(element => Number(element.style.getPropertyValue('--share')));
  expect(await share()).toBeCloseTo(.45);
  await page.evaluate(() => { window.update = { state: 'preparing', version: '0.5.99' }; });
  await expect(page.locator('.update-card')).toHaveAttribute('data-state', 'preparing', { timeout: 5000 });
  expect(await share()).toBe(1);
  await expect(fill).not.toHaveClass(/indeterminate|gone|jump/);
  await expect(fill).not.toHaveAttribute('aria-valuenow'); // full to the eye only: nothing claims 100 %
  await page.evaluate(status => { window.update = status; }, ready);
  await expect(page.locator('.update-card')).toHaveAttribute('data-state', 'ready', { timeout: 5000 });
  expect(await share()).toBe(1);
  await expect(fill).toHaveClass(/gone/);
  const after = await page.locator('.update-card').getByRole('button', { name: 'Aktualisieren' }).evaluate(button => {
    const before = window.calls.length;
    button.click();
    return window.calls.slice(before).map(([command]) => command);
  });
  expect(after).toContain('app_update_install'); // in the same task as the click
  await expect(page.locator('.update-card .up-blue')).toHaveCSS('opacity', '1');
});

test('“What is new” plays once per page, the arrow keys turn at once, and hurried clicks end on the right page', async ({ page }) => {
  await start(page, null);
  await page.evaluate(async () => { (await import('/assets/core/whats-new.js')).openWhatsNew(); });
  const window_ = page.getByRole('dialog', { name: /^Neu in OrbitBot/ });
  await expect(window_).toBeVisible();
  await motionDone(page);
  const next = window_.locator('.wn-next');
  const dots = window_.locator('.wn-dots button'), last = await dots.count() - 1; // one page per note of the release
  expect(last).toBeGreaterThanOrEqual(2);
  for (let i = 0; i < last - 1; i += 1) await next.click(); // hurried, up to the page before the last
  await expect(dots.nth(last - 1)).toHaveAttribute('aria-current', 'step');
  await expect(next).toBeFocused();
  await expect(window_.locator('.wn-words .wn-pane.past')).toHaveCount(last - 1);
  await motionDone(page);
  await page.keyboard.press('ArrowRight');
  expect(await page.evaluate(() => document.getAnimations().filter(animation => animation.effect.getComputedTiming().duration > 0 && animation.effect.target?.closest('.wn-stage, .wn-words')).length)).toBe(0);
  await expect(dots.nth(last)).toHaveAttribute('aria-current', 'step');
});
