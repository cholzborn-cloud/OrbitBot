import { expect, test } from '@playwright/test';

// Handoff lines and new answers in the feed (chat plan D3/D4/D14). The chat's messages are mocked and the live
// stream is replaced by one this test pushes into. With SHOTS_DIR set the specs also save screenshots (light and dark).
const SHOTS = process.env.SHOTS_DIR;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova', 'Bea']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

const handoff = (id, rootId, from, to, extra = {}) => ({
  id, rootId, fromBot: from.id, toBot: to.id, say: 'die Zahlen prüfen', brief: 'Bitte prüfe die Zahlen aus dem dritten Quartal und sag mir, was nicht stimmt.',
  reply: null, state: 'working', reason: null, createdAt: Date.now() - 3 * 60000, finishedAt: null, ...extra,
});

async function open(page, build) {
  const bots = await (await page.request.get('/api/bots')).json();
  const me = bots.find(bot => bot.name === 'Orbi'), nova = bots.find(bot => bot.name === 'Nova'), bea = bots.find(bot => bot.name === 'Bea');
  const now = Date.now(), at = n => now - n * 60000;
  const messages = build({ me, nova, bea, at });
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('#chatColumn .chat-entry, #chatColumn .hl-line').first()).toBeVisible();
  return { me, nova, bea, at };
}

const push = (page, me, message) => page.evaluate(({ me, message }) => {
  window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message: { botId: me.id, status: 'done', at: Date.now(), ...message }, bot: { id: me.id, working: false } }), lastEventId: String(message.id) });
}, { me, message });

const single = ({ me, nova, at }) => [
  { id: 1, botId: me.id, role: 'user', text: 'Kannst du Nova die Zahlen prüfen lassen?', at: at(5), status: 'done' },
  { id: 2, botId: me.id, role: 'sent', fromBot: nova.id, text: 'geheimer Rohtext', at: at(4), status: 'done', delegationId: 7, handoff: handoff(7, 'r1', me, nova) },
  { id: 3, botId: me.id, role: 'bot', text: 'Ich habe Nova gefragt.', at: at(3), status: 'done' },
];

for (const theme of ['light', 'dark']) {
  test(`a single line is quiet, a plain button to the pair page, never shows raw text (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme } });
    try {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.emulateMedia({ colorScheme: theme });
      await open(page, single);
      const line = page.locator('.hl-line'), button = line.locator('.hl-button');
      await expect(line).toHaveCount(1);
      await expect(button).toContainText('Nachricht gesendet');
      await expect(button).toContainText('Nova');
      await expect(button).not.toContainText('wartet'); // no state words in the quiet line
      await expect(page.locator('.hl-chev')).toHaveCount(0);
      await expect(button).not.toHaveAttribute('aria-expanded', /.*/); // nothing unfolds in the chat any more
      await expect(page.locator('.hl-panel')).toHaveCount(0);
      await expect(page.locator('#chatColumn')).not.toContainText('geheimer Rohtext');
      await expect(page.locator('#chatColumn')).not.toContainText('Bitte prüfe die Zahlen'); // the brief lives on the pair page
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/handoff-closed-${theme}.png` });
      expect(errors).toEqual([]);
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });

  test(`a fan-out is one line, merges while answers come in (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme } });
    try {
      await page.emulateMedia({ colorScheme: theme });
      const { me, nova, bea, at } = await open(page, ({ me, nova, bea, at }) => [
        { id: 1, botId: me.id, role: 'user', text: 'Frag Nova und Bea.', at: at(5), status: 'done' },
        { id: 2, botId: me.id, role: 'sent', fromBot: nova.id, text: 'x', at: at(4), status: 'done', handoff: handoff(7, 'r2', me, nova, { say: 'Zahlen prüfen' }) },
        { id: 3, botId: me.id, role: 'sent', fromBot: bea.id, text: 'y', at: at(4), status: 'done', handoff: handoff(8, 'r2', me, bea, { say: 'Text lesen' }) },
      ]);
      const line = page.locator('.hl-line');
      await expect(line).toHaveCount(1);
      await expect(line.locator('.hl-button')).toContainText('Nachricht gesendet');
      await expect(line.locator('.hl-button .hl-who')).toHaveText(['Nova', 'Bea']); // two names, no stack; three or more would be "N Orbis"
      await expect(line.locator('.hl-button')).not.toContainText('fertig');
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/handoff-fanout-${theme}.png` });
      await push(page, me, { id: 2, role: 'sent', fromBot: nova.id, text: 'x', at: at(4), handoff: handoff(7, 'r2', me, nova, { say: 'Zahlen prüfen', state: 'replied', reply: 'Alles stimmt.', finishedAt: Date.now() }) });
      await push(page, me, { id: 3, role: 'sent', fromBot: bea.id, text: 'y', at: at(4), handoff: handoff(8, 'r2', me, bea, { say: 'Text lesen', state: 'failed', reason: 'Bea war nicht erreichbar.' }) });
      await expect(line).toHaveCount(1); // still one line after both state changes
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });
}

test('a state change over the live stream updates the same line and a reply row is its own line', async ({ page }) => {
  const { me, nova, at } = await open(page, single);
  const line = page.locator('.hl-line');
  await push(page, me, { id: 2, role: 'sent', fromBot: nova.id, text: 'geheimer Rohtext', at: at(4), handoff: handoff(7, 'r1', me, nova, { state: 'replied', reply: 'Die Zahlen **stimmen**.', finishedAt: Date.now() }) });
  await push(page, me, { id: 4, role: 'reply', fromBot: nova.id, text: 'geheime Antwort', at: Date.now(), handoff: handoff(7, 'r1', me, nova, { state: 'replied', reply: 'Die Zahlen **stimmen**.' }) });
  await expect(line).toHaveCount(2);
  await expect(line.nth(1).locator('.hl-button')).toContainText('Nachricht von');
  await expect(line.nth(1).locator('.hl-button')).toContainText('Nova');
  await expect(page.locator('#chatColumn')).not.toContainText('geheime Antwort');
});

// ---- A new answer ----
const ANSWER = 'Ich habe die Datei `crates/server/src/main.rs` angepasst, die Änderung ist klein. Hier ist der Unterschied und danach noch ein paar Worte:\n\n```diff\n- let a = 1;\n+ let a = 2;\n```\n\nFertig.';

test('a new live Orbi answer is there as a whole, not written out word by word', async ({ page }) => {
  const { me } = await open(page, single);
  // Read in the same tick as the message arrives and in the next frames: every word is shown, nothing is hidden or wrapped.
  const seen = await page.evaluate(async ({ me, text }) => {
    window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message: { id: 20, botId: me.id, role: 'bot', status: 'done', at: Date.now(), text }, bot: { id: me.id, working: false } }), lastEventId: '20' });
    const states = [];
    for (let i = 0; i < 5; i++) {
      const bubble = document.querySelector('.chat-entry[data-message-id="20"] .chat-bubble.bot');
      if (bubble) states.push({ whole: bubble.textContent.includes('Fertig.'), hidden: [...bubble.querySelectorAll('*')].filter(el => getComputedStyle(el).opacity === '0' && !el.closest('button, .code-block__header')).length, words: bubble.querySelectorAll('[class*="reveal"]').length });
      await new Promise(requestAnimationFrame);
    }
    return states;
  }, { me, text: ANSWER });
  expect(seen.length).toBeGreaterThan(0);
  for (const state of seen) expect(state).toEqual({ whole: true, hidden: 0, words: 0 });
});
