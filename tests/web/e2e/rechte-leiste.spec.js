import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { shot } from './helpers/shots.js';

const picture = readFileSync(new URL('../fixtures/media/bild.png', import.meta.url));
// Berlin, shortly after midnight: "today" must follow the zone of the device, not UTC.
test.use({ timezoneId: 'Europe/Berlin' });
const now = new Date('2026-12-27T00:30:00+01:00');
const at = iso => new Date(iso).getTime();
const file = (id, name, createdAt) => ({ id, name, mediaType: 'image/png', size: 4000, createdAt });
const older = Array.from({ length: 24 }, (_, i) => file(`old${i}`, `Alt ${String(i).padStart(2, '0')}.png`, at('2026-12-01T12:00:00Z') - i * 3600_000));

test.afterEach(async ({ request }) => {
  await request.put('/api/settings', { data: { language: 'de', theme: 'dark', sidebar: { panelWidth: 300 } } }); // the database is shared
});

test.beforeEach(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de', theme: 'dark', sidebar: { panelWidth: 300 } } });
});

async function open(page, list, { time = now, lang = 'de' } = {}) {
  await page.clock.install({ time });
  const [bot] = await (await page.request.get('/api/bots')).json();
  await page.route(`**/api/bots/${bot.id}/attachments`, route => route.fulfill({ json: list }));
  await page.route('**/api/attachments/*', route => route.fulfill({ contentType: 'image/png', body: picture }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#pill').click();
  await page.getByRole('tab', { name: lang === 'en' ? 'Library' : 'Bibliothek' }).click();
  return page.locator('#orbFiles');
}
const headings = root => root.locator('h4').allTextContents();
const names = group => group.locator('.oo-file-name').allTextContents();

test('days follow the calendar of the device and move at midnight', async ({ page }) => {
  const root = await open(page, [
    file('t', 'heute.png', at('2026-12-27T00:10:00+01:00')), // 26.12. 23:10 UTC
    file('y', 'gestern.png', at('2026-12-26T23:50:00+01:00')),
    file('six', 'sechs-tage.png', at('2026-12-21T00:00:00+01:00')),
    file('seven', 'sieben-tage.png', at('2026-12-20T23:59:00+01:00')),
  ]);
  await expect.poll(() => headings(root)).toEqual(['Heute', 'Letzte 7 Tage', 'Älter']);
  expect(await names(root.locator('[data-group="week"]'))).toEqual(['gestern.png', 'sechs-tage.png']);
  await page.clock.fastForward('23:31:00'); // past the next midnight
  await expect.poll(() => headings(root)).toEqual(['Letzte 7 Tage', 'Älter']);
  expect(await names(root.locator('[data-group="week"]'))).toEqual(['heute.png', 'gestern.png']);
});

test('the change of the clocks does not move a day', async ({ page }) => {
  const root = await open(page, [
    file('a', 'vor-der-umstellung.png', at('2026-10-24T23:30:00+02:00')),
    file('b', 'sechs-tage.png', at('2026-10-20T00:00:00+02:00')),
    file('c', 'sieben-tage.png', at('2026-10-19T23:59:00+02:00')),
  ], { time: new Date('2026-10-26T00:05:00+01:00') });
  await expect.poll(() => headings(root)).toEqual(['Letzte 7 Tage', 'Älter']);
  expect(await names(root.locator('[data-group="week"]'))).toEqual(['vor-der-umstellung.png', 'sechs-tage.png']);
});

test('search, sorting and filters see the whole stock, not only the shown rows', async ({ page }) => {
  const many = Array.from({ length: 500 }, (_, i) => file(`m${i}`, `Bild ${String(i).padStart(3, '0')}.png`, at('2026-12-01T12:00:00Z') - i * 60_000));
  many.push(file('nfd', 'Zeitplan Ü.png'.normalize('NFD'), at('2025-01-01T12:00:00Z')));
  const root = await open(page, many);
  await expect(root.locator('.oo-file')).toHaveCount(10);
  const search = page.getByRole('searchbox', { name: 'Dateien suchen' });
  await search.fill('zeitplan ü');
  await expect(root.locator('.oo-file')).toHaveCount(1);
  await expect(page.locator('#orbFileCount')).toHaveText('1 Datei');
  await search.fill('gibt es nicht');
  await expect(root.locator('.oo-empty')).toContainText('Keine Datei passt zu „gibt es nicht“.');
  await root.getByRole('button', { name: 'Suche und Filter zurücksetzen' }).click();
  await expect(search).toHaveValue('');
  await root.getByRole('button', { name: 'Mehr anzeigen' }).click();
  await expect(root.locator('.oo-file')).toHaveCount(60);
  await expect(root.locator('.oo-file').nth(10)).toBeFocused(); // the first new row
  // A resync redraws the list: what was typed, unfolded and focused stays.
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:resync')));
  await expect(root).not.toHaveAttribute('aria-busy', 'true');
  await expect(root.locator('.oo-file')).toHaveCount(60);
  await expect(root.locator('.oo-file').nth(10)).toBeFocused();
  const started = await page.evaluate(() => performance.now());
  await search.fill('bild 4');
  await expect(root.locator('.oo-file')).toHaveCount(10);
  await expect(page.locator('#orbFileCount')).toHaveText('100 Dateien');
  console.log(`500 files: a search took ${Math.round(await page.evaluate(() => performance.now()) - started)} ms including the check`);
});

test('a row opens its menu by keyboard, deleting moves on to the next file', async ({ page }) => {
  const list = [file('a', 'a.png', at('2026-12-27T00:05:00+01:00')), file('b', 'b.png', at('2026-12-26T12:00:00Z'))];
  const root = await open(page, list);
  await page.route('**/api/attachments/a', route => {
    if (route.request().method() !== 'DELETE') return route.fulfill({ contentType: 'image/png', body: picture });
    list.splice(0, 1);
    return route.fulfill({ json: { ok: true } });
  });
  await root.locator('[data-file-id="a"]').focus();
  await page.keyboard.press('Shift+F10');
  await expect(page.getByRole('menu')).toContainText('27. Dez. 2026');
  await page.getByRole('menuitem', { name: 'Löschen' }).click();
  await page.getByRole('button', { name: 'Löschen', exact: true }).click();
  await expect(root.locator('[data-file-id="a"]')).toHaveCount(0);
  await expect(root.locator('[data-file-id="b"]')).toBeFocused();
});

test('head: settings opens the editor, the filter keeps its place, a group shows its members first', async ({ page, request }) => {
  await open(page, older);
  const place = () => page.locator('#tabs').evaluate(element => element.getBoundingClientRect().left);
  await page.evaluate(() => Promise.all(document.querySelector('.right').getAnimations().map(animation => animation.finished))); // the panel has slid in
  const before = await place();
  await page.getByRole('tab', { name: 'Aktivität' }).click();
  await expect(page.locator('#orbFileFilter')).toBeHidden();
  expect(Math.abs(await place() - before)).toBeLessThan(1);
  await page.locator('#orbisPanelSettings').click();
  await expect(page.locator('#orbiEditor')).toBeVisible();
  await page.keyboard.press('Escape');
  const bots = await (await request.get('/api/bots')).json();
  const second = await (await request.post('/api/bots', { data: { name: `Leiste ${Date.now() % 1e6}`, harness: 'codex' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Leistengruppe', members: [bots[0].id, second.id] } })).json();
  try {
    await page.goto(`/#group=${group.id}`);
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    if (!await page.locator('body.panel').count()) await page.locator('#pill').click();
    await expect(page.locator('#orbisGroupList')).toContainText(second.name);
    await expect(page.locator('#tabs [role="tab"]')).toHaveText(['Mitglieder', 'Bibliothek']);
    await expect(page.locator('#orbFileFilter')).toBeHidden();
    await shot(page, 'leiste-gruppe', { locator: page.locator('.right') });
    await page.locator('#orbisPanelSettings').click();
    await expect(page.locator('#orbisGroupInstruction')).toBeVisible();
  } finally { await request.delete(`/api/groups/${group.id}`); await request.delete(`/api/bots/${second.id}`); }
});

// Consti, 2026-12-28: the files of a chat are always to be found under the files, in a group as with an Orbi.
test('a group has a library with the files of its chat', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const second = await (await request.post('/api/bots', { data: { name: `Ablage ${Date.now() % 1e6}`, harness: 'codex' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Ablagegruppe', members: [bot.id, second.id] } })).json();
  const upload = async name => (await request.post(`/api/bots/${bot.id}/attachments?name=${name}`, { headers: { 'Content-Type': 'image/png' }, data: picture })).json();
  const send = file => request.post(`/api/groups/${group.id}/messages`, { data: { text: `@${second.name} schau mal`, attachments: [file.id] } });
  const files = page.locator('#orbFiles .oo-file-name');
  try {
    await request.post(`/api/bots/${second.id}/pause`, { data: { paused: true } });
    const only = await upload('nur-orbi.png'), first = await upload('erste.png');
    expect((await send(first)).status()).toBe(202);
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.locator('#pill').click();
    await page.getByRole('tab', { name: 'Bibliothek' }).click();
    await expect(files).toHaveText(['erste.png']);
    await shot(page, 'leiste-gruppe-bibliothek', { locator: page.locator('.right') });
    // A new message brings its file in at once, and a change of the group leaves the library alone.
    await page.locator('#orbFileSearch').fill('zwei');
    expect((await send(await upload('zweite.png'))).status()).toBe(202);
    await expect(files).toHaveText(['zweite.png']);
    await request.patch(`/api/groups/${group.id}`, { data: { name: 'Umbenannt' } });
    await expect(page.locator('.right [data-curname]')).toHaveText('Umbenannt');
    await expect(page.locator('#orbFileSearch')).toHaveValue('zwei');
    await page.locator('#orbFileSearch').fill('');
    await expect(files).toHaveCount(2);
    // Deleting works as with an Orbi.
    await page.locator('.oo-file', { hasText: 'erste.png' }).focus();
    await page.keyboard.press('Shift+F10');
    await page.getByRole('menuitem', { name: 'Löschen' }).click();
    await page.getByRole('button', { name: 'Löschen', exact: true }).click();
    await expect(files).toHaveText(['zweite.png']);
    // The panel stays open from chat to chat, each with its own files.
    await page.evaluate(id => { location.hash = `#bot=${id}`; }, bot.id);
    await expect(page.locator('#tabs [role="tab"]')).toHaveText(['Aktivität', 'Bibliothek']);
    await expect(files.filter({ hasText: 'nur-orbi.png' })).toHaveCount(1);
    await page.evaluate(id => { location.hash = `#group=${id}`; }, group.id);
    await expect(files).toHaveText(['zweite.png']);
    await request.delete(`/api/attachments/${only.id}`);
  } finally { await request.delete(`/api/groups/${group.id}`); await request.delete(`/api/bots/${second.id}`); }
});

// The pictures for the report: the data of the reference, both themes, both languages, narrow and phone.
test('pictures', async ({ page, request }) => {
  test.slow();
  const titles = ['Neue Übersicht dunkel mit Routinen', 'Live: neues Auto-Icon im Picker', 'Neue Übersicht hell', 'Vorschau hell: Anbieter-Trennung', 'Live: Modellwahl mit Anbieter-Trennung', 'Computer-Bildschirm in der Vorschau', 'Modellwahl hell mit Cursor-Auskunft', 'Neue Modellwahl live: GPT-6.2 Sol', 'Vorschau hell, Leiste offen', 'Installierte App, dunkel', 'Noch ein älteres Bild'];
  const list = [file('h', 'OrbitBot-Testbild: Übergabe von Ergebnissen', at('2026-12-27T00:10:00+01:00')),
    ...titles.map((name, i) => file(`g${i}`, name, at('2026-12-01T12:00:00Z') - i * 3600_000))];
  const root = await open(page, list);
  await page.setViewportSize({ width: 1440, height: 1405 });
  await expect(root.locator('[data-thumbnail="g9"] img')).toBeVisible();
  // The reference panel is 298 px wide; the app allows 300 at least, so only this picture narrows it.
  await page.evaluate(() => document.documentElement.style.setProperty('--rw', '298px'));
  await page.mouse.move(0, 0);
  await shot(page, 'leiste-bibliothek', { locator: page.locator('.right') });
  await page.locator('#orbFileFilter').click();
  await page.getByRole('menuitem', { name: 'Filter hinzufügen' }).click();
  await page.waitForTimeout(400);
  await shot(page, 'leiste-menue');
  await page.getByRole('menuitemradio', { name: 'Älter' }).click();
  await shot(page, 'leiste-filter', { locator: page.locator('.right') });
  await page.getByRole('button', { name: 'Filter „Älter“ entfernen' }).click();
  await page.getByRole('tab', { name: 'Aktivität' }).click();
  await page.waitForTimeout(500);
  await shot(page, 'leiste-aktivitaet', { locator: page.locator('.right') });
  await request.put('/api/settings', { data: { theme: 'light' } });
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  if (!await page.locator('body.panel').count()) await page.locator('#pill').click();
  await shot(page, 'leiste-aktivitaet', { locator: page.locator('.right') });
  await page.getByRole('tab', { name: 'Bibliothek' }).click();
  await expect(root.locator('[data-thumbnail="g9"] img')).toBeVisible();
  await shot(page, 'leiste-bibliothek', { locator: page.locator('.right') });
  await page.setViewportSize({ width: 375, height: 812 });
  await page.waitForTimeout(600);
  await expect(page.locator('#orbisPanelSettings')).toBeInViewport();
  await expect(page.locator('#closeRight')).toBeInViewport();
  expect(await page.locator('.right').evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await shot(page, 'leiste-handy');
  await page.locator('#orbisPanelSettings').click(); // nothing floats over it
  await expect(page.locator('#orbiEditor')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#orbiEditor')).toHaveCount(0);
  await page.locator('#orbFileFilter').click(); // beside a menu there is hardly room on a phone
  await page.getByRole('menuitem', { name: 'Filter hinzufügen' }).click();
  const older = page.getByRole('menuitemradio', { name: 'Älter' });
  await expect(older).toBeInViewport({ ratio: 1 });
  await expect(page.locator('.context-menu__popover--sub')).toBeInViewport({ ratio: 1 });
  await shot(page, 'leiste-handy-menue');
  await older.click();
  await expect(page.getByRole('button', { name: 'Filter „Älter“ entfernen' })).toBeVisible();
  await page.getByRole('button', { name: 'Filter „Älter“ entfernen' }).click();
  // A panel dragged wide in a narrow window reaches under the window pill as well.
  await page.setViewportSize({ width: 1440, height: 800 });
  await page.evaluate(() => document.documentElement.style.setProperty('--rw', '520px'));
  await page.setViewportSize({ width: 600, height: 800 });
  await page.evaluate(() => document.documentElement.style.setProperty('--rw', '520px'));
  await page.locator('#orbisPanelSettings').click({ timeout: 5000 });
  await expect(page.locator('#orbiEditor')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#orbiEditor')).toHaveCount(0);
  await page.setViewportSize({ width: 900, height: 800 });
  await page.goto('about:blank'); // a change of language reloads an open page by itself
  await request.put('/api/settings', { data: { theme: 'dark', language: 'en' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  if (!await page.locator('body.panel').count()) await page.locator('#pill').click();
  await page.getByRole('tab', { name: 'Library' }).click();
  await expect(page.getByRole('searchbox', { name: 'Search files' })).toBeVisible();
  await expect.poll(() => headings(root)).toEqual(['Today', 'Older']);
  await shot(page, 'leiste-schmal-englisch');
  await request.put('/api/settings', { data: { language: 'de' } });
});

test('the window never slides sideways to the closed panel', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  // What a browser does by itself to bring something into view: the app puts the window back at once.
  await page.evaluate(() => document.querySelector('.right').scrollIntoView());
  await expect.poll(() => page.evaluate(() => document.querySelector('.app').scrollLeft)).toBe(0);
});
