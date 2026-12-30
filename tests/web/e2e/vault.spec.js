import { expect, test } from '@playwright/test';
import { chooseOption, motionDone } from './helpers.js';

// The Tresor page (Einstellungen → Tresor) against the real orbitbotd: every kind is created through the form, the rows
// say what an entry is (an address in full, a card as scheme and last four digits, never a secret), an entry keeps its
// kind, an address is filled in when edited, errors sit at their field, and no button sends twice.

test.describe.configure({ mode: 'serial' });

const PREFIX = 'E2E Tresor';
const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function clean(request) {
  for (const entry of await (await request.get('/api/secrets')).json()) if (entry.name.startsWith(PREFIX)) await request.delete(`/api/secrets/${entry.id}`);
}

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await clean(request);
});
test.afterAll(async ({ request }) => clean(request));

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'vault' }, cancelable: true })));
  await expect(page.locator('#settingsContent [data-anchor="vault"]')).toBeVisible();
  return errors;
}
const entryOf = async (request, name) => (await (await request.get('/api/secrets')).json()).find(entry => entry.name === name);
const row = (page, id) => page.locator(`[data-vault-row="${id}"]`);

test('Tresor: the empty page offers each kind, and a kind opens its own form', async ({ page }) => {
  await page.route('**/api/secrets', route => route.request().method() === 'GET' ? route.fulfill(json([])) : route.continue());
  const errors = await start(page);
  const kinds = page.locator('#settingsContent [data-vault-new]');
  await expect(kinds).toHaveCount(5);
  await expect(page.locator('#settingsContent')).toContainText('Noch nichts im Tresor. Was möchtest du speichern?');
  // Each row fits its card: the arrow at its end is inside, not clipped.
  await expect.poll(async () => { // null while the page draws itself again
    const box = await page.locator('#settingsContent .vt-kind').first().locator('..').boundingBox();
    const arrow = await page.locator('#settingsContent .vt-kind .st-end svg').first().boundingBox();
    return box && arrow ? arrow.x + arrow.width - box.x - box.width : Infinity;
  }).toBeLessThanOrEqual(0);
  await page.locator('[data-vault-new="payment_card"]').click();
  await expect(page.locator('#vault')).toBeVisible();
  expect(await page.locator('#vaultKind').evaluate(element => element.value)).toBe('payment_card');
  await expect(page.locator('#vaultFields [data-vf]')).toHaveCount(4);
  await expect(page.locator('#vaultFields')).toContainText('Prüfnummer, wird gespeichert (optional)');
  await expect(page.locator('#vaultName')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('#vault')).toHaveCount(0);
  await expect(page.locator('[data-vault-new="payment_card"]')).toBeFocused(); // back where it came from
  expect(errors).toEqual([]);
});

test('Tresor: without its key the page says what to do, and a lost entry can only be deleted', async ({ page }) => {
  const lost = { id: 'verloren', name: 'Erfunden', kind: 'login', updatedAt: 1, unreadable: true };
  let list = [lost];
  await page.route('**/api/secrets', route => route.request().method() === 'GET' ? route.fulfill(json(list)) : route.continue());
  const errors = await start(page);
  const settings = page.locator('#settingsContent');
  await expect(settings).toContainText('vault.key aus deiner Sicherung');
  await expect(row(page, 'verloren')).toContainText('Nicht lesbar');
  await expect(row(page, 'verloren').locator('[data-vault-edit]')).toHaveCount(0);
  await expect(row(page, 'verloren').locator('[data-vault-delete]')).toBeVisible();
  list = [lost, { id: 'gut', name: 'Erfunden 2', kind: 'login', updatedAt: 1 }];
  await start(page);
  await expect(settings).toContainText('Manche Einträge sind beschädigt');
  await expect(row(page, 'gut').locator('[data-vault-edit]')).toBeVisible();
  expect(errors).toEqual([]);
});

test('Tresor: a delivery address is saved through the form, shown in full, filled in when edited, and an emptied field is removed', async ({ page, request }) => {
  const errors = await start(page);
  const name = `${PREFIX} Zuhause`;
  await page.locator('[data-action="open-vault"]').click();
  await chooseOption(page, '#vaultKind', 'address');
  // Labelled fields in the order of a letter; nothing but shapes as placeholders.
  expect(await page.locator('#vault .fld[data-fld] > span').allTextContents()).toEqual(['Bezeichnung', 'Vor- und Nachname', 'Straße und Hausnummer', 'Postleitzahl', 'Ort', 'Land', 'Telefon (optional)', 'E-Mail (optional)']);
  expect(await page.locator('#vaultFields [data-vf="street"]').getAttribute('placeholder')).toBe('');
  await page.locator('#vaultName').fill(name);
  await page.locator('#vaultFields [data-vf="name"]').fill('Berta Beispiel');
  await page.locator('#vaultFields [data-vf="street"]').fill('Hauptstraße 5');
  await page.locator('#vaultFields [data-vf="zip"]').fill('10115');
  await page.locator('#vaultFields [data-vf="city"]').fill('Berlin');
  await page.locator('#vaultFields [data-vf="phone"]').fill('+49 30 123');
  await page.locator('#vaultFields [data-vf="city"]').press('Enter'); // Enter saves
  await expect(page.locator('#vault')).toHaveCount(0);
  const entry = await entryOf(request, name);
  expect(entry.kind).toBe('address');
  await expect(row(page, entry.id)).toContainText('Berta Beispiel');
  await expect(row(page, entry.id)).toContainText('Hauptstraße 5, 10115 Berlin, Deutschland');
  await expect(page.locator(`[data-vault-edit="${entry.id}"]`)).toBeFocused(); // the saved row is where the focus goes
  expect((await (await request.get(`/api/secrets/${entry.id}/form-values`)).json()).values.country).toBe('DE'); // a code, like the chat's form

  // Edit: the address is filled in, the kind is fixed.
  await page.locator(`[data-vault-edit="${entry.id}"]`).click();
  await expect(page.locator('#vault')).toBeVisible();
  await expect(page.locator('#vault #vaultKind')).toHaveCount(0);
  await expect(page.locator('#vault .dialog-header h2')).toHaveText(`„${name}“ bearbeiten`);
  await expect(page.locator('#vaultFields [data-vf="street"]')).toHaveValue('Hauptstraße 5');
  await expect(page.locator('#vaultFields [data-vf="phone"]')).toHaveValue('+49 30 123');
  await expect(page.locator('#vaultCountry')).toHaveJSProperty('value', 'DE');
  await page.locator('#vaultFields [data-vf="phone"]').fill('');
  await page.locator('#vaultFields [data-vf="city"]').fill('Potsdam');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault')).toHaveCount(0);
  await expect(row(page, entry.id)).toContainText('Hauptstraße 5, 10115 Potsdam, Deutschland');
  const values = (await (await request.get(`/api/secrets/${entry.id}/form-values`)).json()).values;
  expect(values).toMatchObject({ city: 'Potsdam', phone: '', street: 'Hauptstraße 5' });

  // An emptied required field is refused at the field, nothing is sent.
  await page.locator(`[data-vault-edit="${entry.id}"]`).click();
  await page.locator('#vaultFields [data-vf="zip"]').fill('');
  let sent = 0;
  page.on('request', req => { if (req.method() === 'PATCH') sent++; });
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault [data-fld="zip"]')).toHaveClass(/\berror\b/);
  await expect(page.locator('#vault [data-fld="zip"] small')).toHaveText('Fülle „Postleitzahl“ aus.');
  await expect(page.locator('#vaultFields [data-vf="zip"]')).toBeFocused();
  await expect(page.locator('#vaultFields [data-vf="zip"]')).toHaveAttribute('aria-invalid', 'true');
  expect(sent).toBe(0);
  await page.keyboard.press('Escape');
  expect(errors).toEqual([]);
});

test('Tresor: a card is checked like the pay card, shows scheme, last four digits and expiry, and keeps its number when edited', async ({ page, request }) => {
  const errors = await start(page);
  const name = `${PREFIX} Visa`;
  await page.locator('[data-action="open-vault"]').click();
  await chooseOption(page, '#vaultKind', 'payment_card');
  await page.locator('#vaultName').fill(name);
  await page.locator('#vaultFields [data-vf="number"]').fill('4242 4242 4242 4241');
  await page.locator('#vaultFields [data-vf="expiry"]').fill('13/29');
  await expect(page.locator('#vaultFields [data-vf="cvc"]')).toHaveCount(1); // optional (0.5.15)
  let posts = 0;
  page.on('request', req => { if (req.method() === 'POST' && req.url().endsWith('/api/secrets')) posts++; });
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault .fld.error')).toHaveCount(3); // number, holder, expiry
  await expect(page.locator('#vault [data-fld="number"] small')).toHaveText('Die Kartennummer stimmt nicht. Prüf die Ziffern.');
  await expect(page.locator('#vaultFields [data-vf="number"]')).toBeFocused(); // the first wrong field
  expect(posts).toBe(0);
  await page.locator('#vaultFields [data-vf="number"]').fill('4242 4242 4242 4242');
  await expect(page.locator('#vault [data-fld="number"]')).not.toHaveClass(/\berror\b/);
  await page.locator('#vaultFields [data-vf="holder"]').fill('Berta Beispiel');
  await page.locator('#vaultFields [data-vf="expiry"]').fill('08/29');
  await page.locator('#vaultFields [data-vf="cvc"]').fill('987');
  // A slow server: the button waits, a double click sends once. The answer comes when the test has looked.
  let answer;
  const looked = new Promise(done => { answer = done; });
  await page.route('**/api/secrets', async route => { if (route.request().method() === 'POST') await looked; await route.continue(); });
  await page.locator('#vaultSave').dblclick();
  await expect(page.locator('#vaultSave')).toBeDisabled();
  await expect(page.locator('#vaultSave')).toHaveAttribute('aria-busy', 'true');
  answer();
  await expect(page.locator('#vault')).toHaveCount(0);
  expect(posts).toBe(1);
  const entry = await entryOf(request, name);
  expect((await (await request.get(`/api/secrets/${entry.id}/form-values`)).json()).values).toMatchObject({ brand: 'visa', last4: '4242', expiry: '08/29' });
  await expect(row(page, entry.id)).toContainText('Visa •••• 4242 · gültig bis 08/29');
  await expect(row(page, entry.id)).toContainText('Berta Beispiel');
  await expect(row(page, entry.id).locator('.vt-brand')).toHaveAttribute('aria-label', 'Visa');
  await expect(page.locator('#settingsContent')).not.toContainText('4242 4242');
  // The saved code is never given back.
  expect(await (await request.get(`/api/secrets/${entry.id}/form-values`)).text()).not.toContain('987');

  // Edit: holder and expiry filled in, number and security code empty and kept.
  await page.locator(`[data-vault-edit="${entry.id}"]`).click();
  await expect(page.locator('#vaultFields [data-vf="holder"]')).toHaveValue('Berta Beispiel');
  await expect(page.locator('#vaultFields [data-vf="number"]')).toHaveValue('');
  await expect(page.locator('#vaultFields [data-vf="number"]')).toHaveAttribute('placeholder', '•••• 4242 · unverändert');
  await page.locator('#vaultFields [data-vf="expiry"]').fill('09/30');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault')).toHaveCount(0);
  await expect(row(page, entry.id)).toContainText('Visa •••• 4242 · gültig bis 09/30');

  // An expired card says so.
  const old = await (await request.post('/api/secrets', { data: { name: `${PREFIX} Alt`, kind: 'payment_card', values: { number: '5555555555554444', holder: 'B', expiry: '01/24', cvc: '123' } } })).json();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'vault' }, cancelable: true })));
  await expect(row(page, old.id).locator('.vt-expired')).toContainText('abgelaufen seit 01/24');
  expect(errors).toEqual([]);
});

test('Tresor: logins, keys and notes never show a value; a note keeps its lines; the kind choice keeps what was typed', async ({ page, request }) => {
  const errors = await start(page);
  await page.locator('[data-action="open-vault"]').click();
  // The kind choice keeps typed values when switching away and back.
  await page.locator('#vaultFields [data-vf="password"]').fill('geheim-login');
  await chooseOption(page, '#vaultKind', 'note');
  await expect(page.locator('#vaultFields textarea[data-vf="value"]')).toBeVisible();
  await chooseOption(page, '#vaultKind', 'login');
  await expect(page.locator('#vaultFields [data-vf="password"]')).toHaveValue('geheim-login');
  await page.locator('#vaultName').fill(`${PREFIX} Portal`);
  await page.locator('#vaultFields [data-vf="username"]').fill('berta');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault')).toHaveCount(0);

  await page.locator('[data-action="open-vault"]').click();
  await chooseOption(page, '#vaultKind', 'api_key');
  await expect(page.locator('#vault [data-fld="value"] > span')).toHaveText('Schlüssel');
  await page.locator('#vaultName').fill(`${PREFIX} Wetter`);
  await page.locator('#vaultFields [data-vf="value"]').fill('sk-geheim-123');
  // A key never moves into the plain text field of a note, but comes back with its own kind.
  await chooseOption(page, '#vaultKind', 'note');
  await expect(page.locator('#vaultFields textarea[data-vf="value"]')).toHaveValue('');
  await chooseOption(page, '#vaultKind', 'api_key');
  await expect(page.locator('#vaultFields [data-vf="value"]')).toHaveValue('sk-geheim-123');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault')).toHaveCount(0);

  await page.locator('[data-action="open-vault"]').click();
  await chooseOption(page, '#vaultKind', 'note');
  await page.locator('#vaultName').fill(`${PREFIX} WLAN`);
  await page.locator('#vaultFields [data-vf="value"]').fill('Zeile eins\nZeile zwei');
  const sent = page.waitForRequest(req => req.method() === 'POST' && req.url().endsWith('/api/secrets'));
  await page.locator('#vaultSave').click();
  expect((await sent).postDataJSON().values.value).toBe('Zeile eins\nZeile zwei');
  await expect(page.locator('#vault')).toHaveCount(0);

  const content = page.locator('#settingsContent');
  for (const secret of ['geheim-login', 'sk-geheim-123', 'Zeile eins']) await expect(content).not.toContainText(secret);
  const portal = await entryOf(request, `${PREFIX} Portal`);
  await expect(row(page, portal.id)).toContainText('Passwort ••••••••');
  // Editing a login: values stay empty, an empty field keeps the saved one.
  await page.locator(`[data-vault-edit="${portal.id}"]`).click();
  await expect(page.locator('#vaultFields [data-vf="password"]')).toHaveValue('');
  await expect(page.locator('#vaultHint')).toContainText('Ein leeres Feld lässt den Wert, wie er ist.');
  const patch = page.waitForRequest(req => req.method() === 'PATCH');
  await page.locator('#vaultSave').click();
  expect((await patch).postDataJSON()).toEqual({ name: `${PREFIX} Portal`, kind: 'login', values: {} });
  await expect(page.locator('#vault')).toHaveCount(0);
  expect((await entryOf(request, `${PREFIX} Portal`)).kind).toBe('login');
  expect(errors).toEqual([]);
});

test('Tresor: Löschen asks with the name, Abbrechen keeps, a failure names the entry, and the focus moves to the next row', async ({ page, request }) => {
  const errors = await start(page);
  const first = await (await request.post('/api/secrets', { data: { name: `${PREFIX} A`, kind: 'api_key', values: { value: 'a' } } })).json();
  const second = await (await request.post('/api/secrets', { data: { name: `${PREFIX} B`, kind: 'api_key', values: { value: 'b' } } })).json();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'vault' }, cancelable: true })));
  await page.locator(`[data-vault-delete="${first.id}"]`).click();
  const confirm = page.getByRole('alertdialog', { name: `„${PREFIX} A“ löschen?` });
  await expect(confirm.getByRole('button', { name: 'Abbrechen' })).toBeFocused(); // a stray Enter cancels
  await confirm.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(row(page, first.id)).toHaveCount(1);

  await page.route(`**/api/secrets/${first.id}`, route => route.request().method() === 'DELETE' ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await page.locator(`[data-vault-delete="${first.id}"]`).click();
  await confirm.getByRole('button', { name: 'Löschen' }).click();
  await expect(page.locator('#settingsContent .st-error')).toContainText(`„${PREFIX} A“ wurde nicht gelöscht.`);
  await expect(row(page, first.id)).toHaveCount(1);
  await page.unroute(`**/api/secrets/${first.id}`);

  await page.locator(`[data-vault-delete="${first.id}"]`).click();
  await confirm.getByRole('button', { name: 'Löschen' }).click();
  await expect(row(page, first.id)).toHaveCount(0);
  await expect(page.locator('#settingsContent .st-error')).toHaveCount(0);
  await expect(page.locator(`[data-vault-edit="${second.id}"]`)).toBeFocused();
  await motionDone(page);
  expect(errors).toEqual([]);
});

// The row must never show old facts as if they were current: the entry was changed, so the old expiry is wrong.
test('Tresor: after a change the row shows the new facts, or none, never the old ones', async ({ page, request }) => {
  const name = `${PREFIX} Wechsel`;
  const card = await (await request.post('/api/secrets', { data: { name, kind: 'payment_card', values: { number: '4242424242424242', holder: 'Berta', expiry: '08/29', cvc: '123' } } })).json();
  const errors = await start(page);
  const edit = async (expiry, title = name) => {
    await page.locator(`[data-vault-edit="${card.id}"]`).click();
    await expect(page.locator('#vaultFields [data-vf="holder"]')).toHaveValue('Berta');
    await page.locator('#vaultName').fill(title);
    await page.locator('#vaultFields [data-vf="expiry"]').fill(expiry);
    await page.locator('#vaultSave').click();
    await expect(page.locator('#vault')).toHaveCount(0);
  };
  await expect(row(page, card.id)).toContainText('gültig bis 08/29');

  // The list is slow after the first change and fast after the second: the first answer comes last.
  let slow, lists = 0;
  const waited = new Promise(done => { slow = done; });
  await page.route('**/api/secrets', async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const answer = await route.fetch(), first = ++lists === 1;
    if (first) await waited;
    await route.fulfill({ response: answer });
  });
  await edit('09/30', `${name} alt`);
  await expect.poll(() => lists).toBeGreaterThan(0); // the server's event may ask for the list once more
  await edit('10/31', `${name} neu`);
  await expect(row(page, card.id)).toContainText('gültig bis 10/31');
  const late = page.waitForResponse(answer => answer.url().endsWith('/api/secrets'));
  slow();
  await (await late).finished();
  await page.evaluate(() => new Promise(done => setTimeout(done, 500))); // time to paint an old list, were it taken
  await expect(row(page, card.id)).toContainText(`${name} neu`);
  await expect(row(page, card.id)).toContainText('gültig bis 10/31');
  await page.unroute('**/api/secrets');

  // The facts cannot be read after the change.
  let block = false;
  await page.route(`**/api/secrets/${card.id}/form-values`, route => block ? route.fulfill(json({ error: 'busy', code: 'busy' }, 503)) : route.continue());
  page.on('request', req => { if (req.method() === 'PATCH') block = true; });
  await edit('11/32');
  await expect(row(page, card.id)).toBeVisible();
  await expect(row(page, card.id)).not.toContainText('10/31');
  expect(errors).toEqual([]);
});
