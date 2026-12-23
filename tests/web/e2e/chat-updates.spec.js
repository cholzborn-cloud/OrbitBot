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
