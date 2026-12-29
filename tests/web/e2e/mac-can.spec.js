import { expect, test } from '@playwright/test';
import { MAC_CAN, onMac, openSettings, PAY_CARD, PAY_HANDOFF, showCards } from './helpers/on-mac.js';

// A server straight on the user's Mac says in `can` what it cannot do: those things are gone from the screens or one short
// sentence takes their place. Every other server, and one that says nothing, keeps all of them.
test.beforeAll(async ({ request }) => { await request.put('/api/settings', { data: { setupDone: true, language: 'de' } }); });

const chat = async page => { await page.goto('/'); await expect(page.locator('#connection')).toHaveText(/Live/); };

test('on the Mac: no work computer, no microphone, no dictation page', async ({ page }) => {
  await onMac(page);
  await chat(page);
  await expect(page.locator('#chatMic')).toBeHidden();
  await expect(page.locator('#orbisComputerCard')).toBeHidden();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'workspace' }, cancelable: true })));
  const settings = page.locator('#settingsContent');
  await expect(settings.locator('h1')).toHaveText('Mac');
  await expect(page.locator('.st-nav-group [data-page="workspace"]')).toHaveText('Mac');
  await expect(settings.locator('[data-anchor="speech"]')).toHaveCount(0);
  await expect(settings.locator('[data-anchor="this-mac"]')).toContainText('Zusehen und Vormachen, Diktieren, 1Password, Plugins mit eigenem Programm.');
  await expect(settings.locator('[data-anchor="this-mac"]')).toContainText('Installiere Google Chrome, damit Orbis Websites bedienen können.');
});

for (const [name, state, inSettings, inPanel] of [
  ['Chrome is missing', { browserMissing: 'chrome' }, 'Installiere Google Chrome, damit', 'Installiere Google Chrome'],
  ['the rest is being loaded', { browserMissing: 'loading' }, 'Wird gerade eingerichtet.', 'Wird eingerichtet …'],
  ['it is ready', { browserMissing: null }, 'Orbis bedienen Websites mit Google Chrome', 'Bereit, läuft unsichtbar'],
]) {
  test(`on the Mac: the browser line when ${name}`, async ({ page }) => {
    await onMac(page, { can: { ...MAC_CAN, browser: state.browserMissing === null }, state });
    await chat(page);
    await page.evaluate(async () => { (await import('/assets/core/app.js')).nav.setPanel('activity'); });
    await expect(page.locator('#orbisBrowserRow')).toBeVisible();
    await expect(page.locator('#orbisBrowserText')).toHaveText(inPanel);
    // One sign at a time: the ring while it loads, else the dot.
    await expect(page.locator('#orbisBrowserDot')).toBeVisible({ visible: state.browserMissing !== 'loading' });
    await expect(page.locator('#orbisThisMac')).toContainText('Dieser Mac, ohne Live-Bildschirm');
    // Both lines lead to what is different here.
    for (const line of ['#orbisThisMac', '#orbisBrowserRow']) {
      await page.locator(line).click();
      await expect(page.locator('#settingsContent [data-anchor="this-mac"]')).toBeVisible();
      await page.getByRole('button', { name: 'Zurück zum Chat' }).click();
      await expect(page.locator(line)).toBeVisible();
    }
    await openSettings(page, 'workspace');
    const box = page.locator('#settingsContent [data-anchor="this-mac"]');
    await expect(box).toContainText(inSettings);
    await expect(box.getByRole('link', { name: 'Google Chrome laden' })).toHaveCount(state.browserMissing === 'chrome' ? 1 : 0);
  });
}

test('on the Mac: search offers neither the work computer nor dictation', async ({ page }) => {
  await onMac(page);
  await chat(page);
  await page.locator('#openSearch').click();
  const field = page.locator('#globalSearchInput'), hits = page.locator('.search-hit');
  await field.fill('Arbeitsrechner');
  await expect(hits.filter({ hasText: /^Arbeitsrechner/ })).toHaveCount(0);
  await expect(hits.filter({ hasText: 'Was auf diesem Mac anders ist' })).toBeVisible();
  await field.fill('Kauflimits'); // the user pays every purchase himself
  await expect(hits.filter({ hasText: 'Kauflimits für Routinen' })).toHaveCount(0);
  await field.fill('Diktieren');
  await expect(hits.filter({ hasText: 'Was auf diesem Mac anders ist' })).toBeVisible();
  await expect(hits.filter({ hasText: /^\s*Diktieren/ })).toHaveCount(0);
});

test('on the Mac: the Orbi menu deletes the Orbi and resets no computer', async ({ page }) => {
  await onMac(page);
  await chat(page);
  const name = (await (await page.request.get('/api/bots')).json())[0].name;
  await page.locator(`#sidebar [aria-label^="${name}"]`).first().click({ button: 'right' });
  const menu = page.getByRole('menu').first();
  await expect(menu.getByText(`${name} löschen`)).toBeVisible();
  await expect(menu.getByText('Löschen oder zurücksetzen')).toHaveCount(0);
});

test('on the Mac: no purchase limits, the user pays every time', async ({ page }) => {
  await onMac(page);
  await chat(page);
  await openSettings(page, 'security');
  const settings = page.locator('#settingsContent');
  await settings.locator('#sec-rules').click();
  await expect(settings.getByText('Du bezahlst jeden Kauf selbst in deinem Browser.')).toBeVisible();
  await expect(settings.locator('[data-anchor="limits"]')).toHaveCount(0);
});

test('on the Mac: an own plugin only takes a web address', async ({ page }) => {
  await onMac(page);
  await chat(page);
  await page.evaluate(async () => { (await import('/assets/providers.js')).openServerForm(); });
  const dialog = page.locator('.modal.open').last();
  await expect(dialog.locator('#pvServerUrl')).toBeVisible();
  await expect(dialog.locator('.pv-kind')).toHaveCount(0);
  await expect(dialog).toContainText('keine Befehle');
});

test('the pay card opens the shop, asks for no card and says the cart does not come along', async ({ page, context }) => {
  await onMac(page);
  const cards = [{ ...PAY_CARD }], sent = [];
  await showCards(page, cards);
  await page.route('**/api/orders/o1/pay', route => { sent.push(route.request().postDataJSON()); return route.fulfill({ json: { status: 'paying' } }); });
  await context.route('https://shop.example/**', route => route.fulfill({ contentType: 'text/html', body: '<title>shop</title>' }));
  await chat(page);
  const card = page.locator('.chat-pay');
  await expect(card).toContainText('12,90 €');
  await expect(card).toContainText('Kaffeeshop');
  await expect(card).toContainText('Der Warenkorb deines Orbis kommt nicht mit.');
  await expect(card.locator('input')).toHaveCount(0);
  await expect(card.getByRole('button', { name: 'Gerade nicht' })).toBeVisible();
  const [shop] = await Promise.all([context.waitForEvent('page'), card.getByRole('link', { name: 'Im Browser bezahlen' }).click()]);
  expect(shop.url()).toBe('https://shop.example/');
  await shop.close();
  await expect.poll(() => sent).toEqual([{ totalCents: 1290, self: true }]);

  // The server's answer: the card waits, "Du bist dran" asks. There is no screen to open.
  cards[0].status = 'paying';
  cards.push({ ...PAY_HANDOFF });
  await page.reload();
  await expect(card.getByRole('link', { name: 'Erneut öffnen' })).toHaveAttribute('href', 'https://shop.example/');
  await expect(card.locator('.chat-result')).toHaveCount(0);
  const turn = page.locator('.chat-handoff');
  await expect(turn.getByRole('button')).toHaveText(['Gerade nicht', 'Erledigt']);
  await page.locator('.chat-pay a').click().catch(() => {});
  expect(sent).toHaveLength(1); // opening it again pays nothing again
});

test('a double click on the way to the shop opens it once', async ({ page, context }) => {
  await onMac(page);
  await showCards(page, [{ ...PAY_CARD }]);
  await page.route('**/api/orders/o1/pay', route => route.fulfill({ json: { status: 'paying' } }));
  await context.route('https://shop.example/**', route => route.fulfill({ contentType: 'text/html', body: '<title>shop</title>' }));
  await chat(page);
  await page.getByRole('link', { name: 'Im Browser bezahlen' }).dblclick();
  await page.waitForTimeout(800);
  expect(context.pages().filter(one => one.url().startsWith('https://shop.example'))).toHaveLength(1);
});

test('a checkout address wins over the shop, and only https is a link', async ({ page }) => {
  await onMac(page);
  await showCards(page, [{ ...PAY_CARD, url: 'https://shop.example/cart?x=1&y=2' }, { ...PAY_CARD, orderId: 'o2', url: 'javascript:alert(1)' }]);
  await chat(page);
  const links = page.locator('.chat-pay [data-pay-self]');
  await expect(links.nth(0)).toHaveAttribute('href', 'https://shop.example/cart?x=1&y=2');
  await expect(links.nth(1)).toHaveAttribute('href', 'https://shop.example/');
});

test('a failed start and "Gerade nicht" say so on the card', async ({ page, context }) => {
  await onMac(page);
  await showCards(page, [{ ...PAY_CARD }]);
  await context.route('https://shop.example/**', route => route.fulfill({ contentType: 'text/html', body: '' }));
  await page.route('**/api/orders/o1/*', route => route.fulfill({ status: 409, json: { error: 'x', code: 'order_state' } }));
  await chat(page);
  await page.locator('[data-pay-self]').click();
  await expect(page.locator('.chat-pay .error')).toContainText('anderen Stand');
  await page.bringToFront();
  await page.getByRole('button', { name: 'Gerade nicht' }).click();
  await expect(page.locator('.chat-pay .error')).toContainText('anderen Stand');
});

// The token of a Claude sign-in on the Mac: no account name, an end date, and a link to end it at Claude after signing out.
test('on the Mac: signing out of Claude links to where the access ends', async ({ page }) => {
  let state = { state: 'ok', via: 'token', account: { method: 'token' }, expiresAt: Date.UTC(2027, 11, 21, 12) };
  await onMac(page, { state: { harnesses: ['claude', 'codex'] } });
  await page.route(url => url.pathname === '/api/harnesses/auth', route => route.fulfill({ json: { cached: true, harnesses: [{ id: 'claude', canLogin: true, keySet: false, ...state }, { id: 'codex', state: 'login', canLogin: true, keySet: false }] } }));
  await page.route('**/api/harnesses/claude/login', route => {
    state = { state: 'login' };
    return route.fulfill({ json: { ok: true, revokeUrl: 'https://claude.ai/settings/claude-code' } });
  });
  await chat(page);
  await openSettings(page, 'programs');
  const row = page.locator('#settingsContent [data-program-row="claude"]');
  await row.locator('.pv-toggle').click();
  await expect(row.locator('.pv-facts')).toContainText('21.12.2027');
  await expect(row.locator('.pv-facts')).not.toContainText('Abo');
  await row.getByRole('button', { name: 'Abmelden' }).click();
  await page.locator('.modal.open').last().getByRole('button', { name: 'Abmelden' }).click();
  await expect(row.locator('.pv-note')).toContainText('gilt bei Claude aber noch bis zu ein Jahr');
  await expect(row.getByRole('link', { name: 'Bei Claude widerrufen' })).toHaveAttribute('href', 'https://claude.ai/settings/claude-code');
});

// The server's sentence is finished: a rule for raw errors ("offline", "network") must not replace it.
test('on the Mac: the installation shows the two programs and the server’s own sentence', async ({ page }) => {
  const error = 'Codex: Der Mac ist offline. Prüfe https://example.com und versuch es noch einmal.';
  await onMac(page);
  await page.route('**/api/harnesses/install', route => route.fulfill({ json: { id: 'install' } }));
  let status = 'running';
  await page.route('**/api/logins/install', route => route.fulfill({ json: { id: 'install', status, progress: 0.4, error: status === 'failed' ? error : null } }));
  await chat(page);
  await page.evaluate(() => { import('/assets/login.js').then(login => login.openInstall()); });
  const dialog = page.locator('.modal.open').last();
  await expect(dialog.locator('.lg-logo')).toHaveCount(2);
  await expect(dialog).toContainText('solange OrbitBot offen ist');
  await expect(dialog).not.toContainText('Server');
  status = 'failed';
  await expect(dialog.locator('.dialog-error')).toHaveText(error);
});

test('on the Mac: a download the server started shows in the list and leads to the sign-in by itself', async ({ page }) => {
  await onMac(page);
  let claude = { id: 'claude', state: 'missing', canLogin: false };
  const answer = cached => ({ cached, checkedAt: 1, harnesses: [claude, { id: 'codex', state: 'ok', canLogin: true }] });
  await page.route(url => url.pathname === '/api/harnesses/auth', route => route.fulfill({ json: answer(route.request().url().includes('known=1')) }));
  await chat(page);
  await openSettings(page, 'programs');
  const row = page.locator('[data-program-row="claude"]');
  await expect(row).toContainText('Nicht installiert');
  // The page is open when the server starts to load.
  claude = { ...claude, installing: true, progress: 0.4 };
  await expect(row).toContainText('Wird geladen … 40 %');
  await expect(row.getByRole('progressbar', { name: 'Claude Code' })).toHaveAttribute('aria-valuenow', '40');
  await expect(row.getByRole('button')).toHaveCount(0);
  claude = { ...claude, progress: 0.8 };
  await expect(row).toContainText('80 %');
  claude = { id: 'claude', state: 'login', canLogin: true };
  await expect(row.getByRole('button', { name: /^Anmelden/ })).toBeVisible();
  await expect(row).toContainText('Nicht angemeldet');
});

for (const [name, options] of [['a Mac server that says nothing', { can: null }], ['a local server', { can: { ...MAC_CAN }, computer: 'local' }], ['a server in a container', { can: null, computer: 'docker' }]]) {
  test(`${name} keeps everything`, async ({ page }) => {
    await onMac(page, options);
    await showCards(page, [{ ...PAY_CARD }, { ...PAY_HANDOFF }]);
    await chat(page);
    await expect(page.locator('#chatMic')).toBeVisible();
    await expect(page.locator('form.chat-pay [data-pay="number"]')).toBeVisible();
    await expect(page.locator('.chat-handoff [data-screen]')).toBeVisible();
    await expect(page.locator('#orbisComputerCard')).not.toHaveAttribute('hidden');
    await expect(page.locator('#orbisBrowserRow')).toHaveAttribute('hidden');
    await expect(page.locator('#orbisThisMac')).toHaveAttribute('hidden');
    await openSettings(page, 'workspace');
    await expect(page.locator('#settingsContent h1')).toHaveText('Diktieren');
    await expect(page.locator('#settingsContent [data-anchor="speech"]')).toBeVisible();
    await openSettings(page, 'security');
    await expect(page.locator('#settingsContent [data-anchor="limits"]')).toBeVisible();
  });
}
