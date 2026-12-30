import { expect, test } from '@playwright/test';

// Messages that change while the chat is open: no marks under a bubble, a replaced answer that does not reveal again,
// and the handoff card with a correction. Messages are mocked, the live stream is pushed into.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Bea']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

let shown = []; // the rows the chat was opened with: a pushed update keeps the rest of its row (its `at`)

async function open(page, build) {
  const bots = await (await page.request.get('/api/bots')).json();
  const me = bots.find(bot => bot.name === 'Orbi'), bea = bots.find(bot => bot.name === 'Bea');
  const now = Date.now(), at = n => now - n * 60000;
  const messages = build({ me, bea, at });
  shown = messages;
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('#chatColumn .chat-entry, #chatColumn .hl-line').first()).toBeVisible();
  return { me, bea, at };
}

const push = (page, me, patch) => {
  // An update of a row keeps what the row had ({ ...base[i], ...patch }); a new row gets now.
  const message = { botId: me.id, status: 'done', at: Date.now(), ...shown.find(row => row.id === patch.id), ...patch };
  return page.evaluate(({ me, message }) => {
    window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message, bot: { id: me.id, working: false } }), lastEventId: String(message.id) });
  }, { me, message });
};

const base = ({ me, at }) => [
  { id: 1, botId: me.id, role: 'user', text: 'Räum den Ordner auf.', at: at(6), status: 'done' },
  { id: 2, botId: me.id, role: 'user', text: 'Und nimm nur die PDFs.', at: at(5), status: 'done' },
  { id: 3, botId: me.id, role: 'user', text: 'Danach melde dich.', at: at(4), status: 'done' },
  { id: 4, botId: me.id, role: 'bot', text: 'Der Ordner ist aufgeräumt.', at: at(3), status: 'done', msgKind: 'final', requestId: 1 },
];
const entry = (page, id) => page.locator(`.chat-entry[data-message-id="${id}"]`);

test('a user message carries no mark under its bubble (heard, waiting)', async ({ page }) => {
  const { me } = await open(page, base);
  await push(page, me, { id: 2, role: 'user', text: 'Und nimm nur die PDFs.', heardAt: Date.now() });
  await push(page, me, { id: 3, role: 'user', text: 'Danach melde dich jetzt.', waitReason: 'agent' });
  await expect(entry(page, 3)).toContainText('Danach melde dich jetzt.');
  await expect(page.locator('#chatColumn')).not.toContainText(/gehört|wartet/);
});

test('a replaced final updates in place: no second entry, the new text wins', async ({ page }) => {
  const { me } = await open(page, base);
  const bubble = entry(page, 4).locator('.chat-bubble.bot');
  await push(page, me, { id: 4, role: 'bot', text: 'Der Ordner ist aufgeräumt, alles Neue steht jetzt drin.\n\nKorrigiert: nur PDFs.', msgKind: 'final', correctedAt: Date.now() });
  await expect(bubble).toContainText('Korrigiert: nur PDFs.');
  await expect(page.locator('.chat-entry[data-message-id="4"]')).toHaveCount(1);
  expect(await entry(page, 4).evaluate(el => el.classList.contains('chat-entry-in'))).toBe(false);
  // A new live final is there as a whole; its replacement (same id) shows the new text at once.
  const long = 'Ich habe alle Dateien durchgesehen und sortiert, dazu gehören die Rechnungen, die Verträge und die Fotos vom Sommer, und es sind noch ein paar Worte dazu.';
  await push(page, me, { id: 30, role: 'bot', text: long, msgKind: 'final' });
  await expect(entry(page, 30).locator('.chat-bubble.bot')).toHaveText(long);
  await push(page, me, { id: 30, role: 'bot', text: 'Neuer Text.\n\nZurückgenommen: die Fotos.', msgKind: 'final', correctedAt: Date.now() });
  const replaced = entry(page, 30).locator('.chat-bubble.bot');
  await expect(replaced).toContainText('Zurückgenommen: die Fotos.');
  await expect(replaced).not.toContainText('Rechnungen');
});

test('the handoff line stays quiet and does not list the correction (it is a bubble on the pair page)', async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme: 'light' } });
  try {
    await open(page, ({ me, bea, at }) => [
      { id: 1, botId: me.id, role: 'user', text: 'Lass Bea die Zahlen prüfen.', at: at(5), status: 'done' },
      { id: 2, botId: me.id, role: 'sent', fromBot: bea.id, text: 'roh', at: at(4), status: 'done', delegationId: 7, handoff: {
        id: 7, rootId: 'r1', fromBot: me.id, toBot: bea.id, say: 'die Zahlen prüfen', brief: 'Bitte prüfe die Zahlen.', reply: null, state: 'working', reason: null,
        createdAt: Date.now() - 3 * 60000, finishedAt: null, notes: [{ text: 'Nimm nur das dritte Quartal.', at: Date.now() - 60000, delivered: true }], noteLabel: 'Korrektur an Bea weitergegeben' } },
    ]);
    const line = page.locator('.hl-line');
    await expect(line.locator('.hl-button')).toHaveText(/^\s*Nachricht gesendet\s+Bea\s*$/);
    await expect(page.locator('#chatColumn')).not.toContainText('Nimm nur das dritte Quartal.');
    await line.locator('.hl-button').click();
    expect(page.url()).toContain('#pair=');
  } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
});

test('the input bar grows upwards: files and the reply stand inside it, long text stands above the model picker', async ({ page }) => {
  await open(page, base);
  const bar = page.locator('#chatForm'), input = page.locator('#chatInput'), row = page.locator('#chatRow');
  const box = locator => locator.boundingBox();
  const bottom = async () => { const b = await box(bar); return Math.round(b.y + b.height); };
  const start = await bottom(), low = (await box(bar)).height;

  await input.fill('Kurz');
  await expect(row).not.toHaveClass(/stacked/);
  // Typed on until it reaches the buttons: the text moves above them and takes the whole width.
  await input.fill('Das ist ein langer Satz, der nicht mehr neben die Knöpfe passt. '.repeat(2).trim());
  await expect(row).toHaveClass(/stacked/);
  const field = await box(input), plus = await box(page.locator('#chatAttach'));
  expect(field.y + field.height).toBeLessThanOrEqual(plus.y);
  expect(field.width).toBeGreaterThan((await box(row)).width - 20);
  expect(await bottom()).toBe(start);
  await input.fill('Kurz');
  await expect(row).not.toHaveClass(/stacked/);
  expect((await box(bar)).height).toBe(low);

  await page.locator('#chatFile').setInputFiles([{ name: 'Notiz.txt', mimeType: 'text/plain', buffer: Buffer.from('x') }]);
  const chip = bar.locator('.chat-attachment');
  await expect(chip).toHaveCount(1);
  // The chip is drawn again when its upload ends, so one measurement may find nothing.
  await expect.poll(async () => (await box(chip))?.y ?? 0).toBeGreaterThan((await box(bar)).y);
  expect(await bottom()).toBe(start);
  await page.locator('#chatAttachments [data-remove-file]').click();
  await expect(chip).toHaveCount(0);
});

const emit = (page, value) => page.evaluate(value => window.__stream.onmessage({ data: JSON.stringify(value), lastEventId: '' }), value);
const questionCard = { kind: 'question', question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee'] };

test('an answer the server refuses leaves the Orbi at work: "Anhalten" stays', async ({ page }) => {
  const { me } = await open(page, args => [...base(args), { id: 5, botId: args.me.id, role: 'bot', text: '', at: args.at(1), status: 'done', card: questionCard }]);
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages`, route => (route.request().method() === 'POST' ? route.fulfill({ status: 503, json: { error: 'unavailable' } }) : route.fallback()));
  const stop = page.locator('#chatForm button[title="Anhalten"]');
  await emit(page, { type: 'status', botId: me.id, working: true, status: 'Liest' });
  await expect(stop).toBeVisible();
  const refused = page.waitForResponse(response => response.status() === 503);
  await page.locator('[data-question-group]').getByText('Kaffee', { exact: true }).click();
  await page.locator('[data-question-group] .approval-card__continue').click();
  await refused;
  await page.waitForTimeout(300);
  await expect(stop).toBeVisible();
  await emit(page, { type: 'status', botId: me.id, working: false, status: '' });
  await expect(stop).toHaveCount(0);
});

test('after "Anhalten" the app asks how things stand, also when no event arrives', async ({ page }) => {
  const { me } = await open(page, base);
  const stop = page.locator('#chatForm button[title="Anhalten"]');
  await emit(page, { type: 'status', botId: me.id, working: true, status: 'Liest' });
  await expect(stop).toBeVisible();
  // The stream brings nothing more: the server, asked again, says that the Orbi does nothing.
  await stop.click();
  await expect(stop).toHaveCount(0);
  await expect(page.locator('#chatColumn .chat-live')).toHaveCount(0);
});

test('a deletion at a web service says why without a click: "nachrichten/100" says too little', async ({ page }) => {
  const address = 'http://127.0.0.1:18620/nachrichten/100';
  const card = { kind: 'approval', approvalId: 901, status: 'pending', reason: 'loeschen', label: 'Endgültig löschen', text: `Löscht endgültig: ${address}`, detail: `curl -X DELETE ${address}\n\nTeilaktionen:\nEndgültig löschen: [["${address}"]]`, why: 'Die Notiz zu den Trikots ist veraltet.' };
  await open(page, args => [...base(args), { id: 5, botId: args.me.id, role: 'bot', text: '', at: args.at(1), status: 'done', card }]);
  const shown = page.locator('.chat-approval[data-message-id="5"]');
  await expect(shown.locator('.fg-what')).toHaveText('Löscht „nachrichten/100“ endgültig');
  await expect(shown.locator('.fg-why')).toBeVisible();
  await expect(shown.locator('.fg-why')).toContainText('Trikots');
});

test('marked text and a table scrolled sideways stay while other Orbis work', async ({ page }) => {
  const wide = 'Donaudampfschifffahrtsgesellschaft-Kapitänsmütze';
  const { me, bea } = await open(page, args => [...base(args), { id: 5, botId: args.me.id, role: 'bot', text: 'Tabelle', at: args.at(1), status: 'done', card: { kind: 'block', v: 1, rev: 1, type: 'grid', columns: [...'ABCDEFGHIJKLMNOP'], rows: [Array(16).fill(wide)] } }]);
  const table = page.locator('#chatColumn .blk-table');
  await table.evaluate(el => { el.scrollLeft = 200; });
  expect(await table.evaluate(el => el.scrollLeft)).toBe(200);
  const bubble = entry(page, 4).locator('.chat-bubble.bot');
  await bubble.evaluate(el => { window.kept = el; getSelection().selectAllChildren(el); });
  const marked = () => page.evaluate(() => getSelection().toString().trim());
  for (const status of ['Liest', 'Schreibt']) await emit(page, { type: 'status', botId: bea.id, working: true, status });
  await emit(page, { type: 'bot', bot: { ...bea, unread: 1, working: false } });
  await page.waitForTimeout(300);
  expect(await marked()).toBe('Der Ordner ist aufgeräumt.');
  expect(await page.evaluate(() => window.kept.isConnected)).toBe(true);
  // A new name that stands in none of the messages changes none of them.
  await emit(page, { type: 'bot', bot: { ...bea, name: 'Beate' } });
  await page.waitForTimeout(300);
  expect(await marked()).toBe('Der Ordner ist aufgeräumt.');
  expect(await page.evaluate(() => window.kept.isConnected)).toBe(true);
  // The table itself changes and is drawn anew: it stays where it was all the same.
  await table.evaluate(el => { window.table = el; });
  await push(page, me, { id: 5, card: { ...shown.at(-1).card, rev: 2, rows: [Array(16).fill(wide), Array(16).fill('Neu')] } });
  await expect.poll(() => page.evaluate(() => window.table.isConnected)).toBe(false);
  await expect.poll(() => table.evaluate(el => el.scrollLeft)).toBe(200);
  await push(page, me, { id: 31, role: 'bot', text: 'Noch eine Nachricht.', msgKind: 'final' });
  await expect(entry(page, 31)).toBeVisible();
  expect(await table.evaluate(el => el.scrollLeft)).toBe(200);
});

test('the next step of a working Orbi changes only its own line, the messages are not drawn anew', async ({ page }) => {
  const { me } = await open(page, base);
  const live = page.locator('#chatColumn .chat-live');
  await emit(page, { type: 'status', botId: me.id, working: true, status: 'Liest eine Anleitung' });
  await expect(live).toContainText('Liest eine Anleitung');
  await page.waitForTimeout(300);
  await entry(page, 4).evaluate(el => { window.kept = el; });
  await emit(page, { type: 'status', botId: me.id, working: true, status: 'Durchsucht Dateien' });
  await expect(live).toContainText('Durchsucht Dateien');
  await page.waitForTimeout(300);
  expect(await page.evaluate(() => window.kept.isConnected)).toBe(true);
  await emit(page, { type: 'status', botId: me.id, working: false, status: '' });
  await expect(live).toHaveCount(0);
});

test('the Enter that ends an input method sends nothing', async ({ page }) => {
  const { me } = await open(page, base);
  let sent = 0;
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages`, route => { if (route.request().method() !== 'POST') return route.fallback(); sent++; return route.fulfill({ status: 503, json: { error: 'unavailable' } }); });
  const input = page.locator('#chatInput');
  await input.fill('にほん');
  const enter = keyCode => input.evaluate((el, keyCode) => el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', keyCode, bubbles: true, cancelable: true })), keyCode);
  await enter(229);
  await page.waitForTimeout(200);
  expect(sent).toBe(0);
  await enter(13);
  await expect.poll(() => sent).toBe(1);
});

test('cells of a spreadsheet are pasted as text, a screenshot is attached', async ({ page }) => {
  await open(page, base);
  let uploads = 0;
  await page.route(url => /\/attachments$/.test(url.pathname), route => { uploads++; return route.fulfill({ status: 201, json: { id: `f${uploads}`, name: 'image.png', size: 1, mediaType: 'image/png' } }); });
  const paste = text => page.locator('#chatInput').evaluate((el, text) => {
    const data = new DataTransfer();
    if (text) data.setData('text/plain', text);
    data.items.add(new File(['x'], 'image.png', { type: 'image/png' }));
    const event = new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true });
    el.dispatchEvent(event);
    return event.defaultPrevented;
  }, text);
  expect(await paste('Miete\t900')).toBe(false); // the field takes the text itself
  await page.waitForTimeout(200);
  expect(uploads).toBe(0);
  expect(await paste('')).toBe(true);
  await expect.poll(() => uploads).toBe(1);
});

test('a mail draft goes out to the person it was written to, also with a comma in the name', async ({ page }) => {
  const recipients = ['"Müller, Hans" <hans@example.com>'], patches = [];
  const { me } = await open(page, args => [...base(args), { id: 5, botId: args.me.id, role: 'bot', text: '', at: args.at(1), status: 'done', card: { kind: 'draft', status: 'draft', channel: 'email', recipients, subject: 'Hallo', body: 'Hallo Hans', options: ['Senden', 'Bearbeiten', 'Verwerfen'] } }]);
  await page.route(url => url.pathname.startsWith('/api/drafts/5'), route => {
    if (route.request().method() === 'PATCH') patches.push(route.request().postDataJSON());
    return route.fulfill({ json: { ...shown.at(-1), botId: me.id, card: { ...shown.at(-1).card, status: patches.length ? 'sent' : 'draft' } } });
  });
  await page.locator('.chat-card.draft [data-draft="send"]').click();
  await expect.poll(() => patches.length).toBe(1);
  expect(patches[0].recipients).toEqual(recipients);
});

test('a table wider than the bubble fades out on the side where columns are hidden', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  const card = (columns, rows) => ({ kind: 'block', v: 1, rev: 1, type: 'grid', columns, rows });
  await open(page, args => [...base(args),
    { id: 5, botId: args.me.id, role: 'bot', text: 'Aufräumen', at: args.at(1), status: 'done', card: card(['Datei', 'Größe', 'Alter', 'Ordner', 'Zuletzt', 'Von'], [['video_export_final_FINAL_neu2_kopie_kopie.mov', '860 MB', '3 Monate', 'Schreibtisch', 'Dienstag', 'Kamera']]) },
    { id: 7, botId: args.me.id, role: 'bot', text: 'Passt', at: args.at(0), status: 'done', card: card(['Datei', 'Größe', 'Alter'], [['video_export_final_FINAL_neu2_kopie_kopie.mov', '860 MB', '3 Monate']]) },
    { id: 6, botId: args.me.id, role: 'bot', text: 'Klein', at: args.at(0), status: 'done', card: card(['Was', 'Preis'], [['Zelt', '59,99 €']]) }]);
  const wide = page.locator('[data-message-id="5"] .blk-table'), small = page.locator('[data-message-id="6"] .blk-table');
  const mask = el => getComputedStyle(el).maskImage;
  await expect.poll(() => wide.evaluate(mask)).toContain('linear-gradient');
  expect(await small.evaluate(mask)).toBe('none');
  // A long file name wraps first: three columns fit, so nothing has to be scrolled.
  const wrapped = page.locator('[data-message-id="7"] .blk-table');
  expect(await wrapped.evaluate(mask)).toBe('none');
  expect(await wrapped.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
  // The card around it keeps its edge, and at the end the last column stands clear.
  expect(await wide.evaluate(el => getComputedStyle(el.closest('.blk-card')).maskImage)).toBe('none');
  // The fade must not eat the focus ring: a masked box clips its own outline, so the card carries it.
  await page.keyboard.press('Tab');
  await wide.focus();
  expect(await wide.evaluate(el => { const card = getComputedStyle(el.closest('.blk-card')); return [card.outlineStyle, getComputedStyle(el).outlineStyle]; })).toEqual(['solid', 'none']);
  if (process.env.FOKUSBILD) await page.screenshot({ path: process.env.FOKUSBILD });
  await wide.evaluate(el => { el.scrollLeft = el.scrollWidth; });
  await expect(wide).toHaveClass(/has-before/);
  await expect(wide).not.toHaveClass(/has-after/);
});
