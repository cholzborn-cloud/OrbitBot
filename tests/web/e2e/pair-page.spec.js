import { expect, test } from '@playwright/test';

// The pair page (pair.js): a click on a handoff line opens every message two Orbis wrote to each other, like a chat. The chat's
// messages and the pair API are mocked, the live stream is replaced by one this test pushes into.
// With SHOTS_DIR set the spec also saves a screenshot of the page.
const SHOTS = process.env.SHOTS_DIR;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

// Never yesterday: the page says "Heute", also when this runs right after midnight.
const ago = min => Math.max(Date.now() - min * 60000, new Date().setHours(0, 0, 0, 0));

const hand = (id, from, to, extra = {}) => ({
  id, rootId: id, fromBot: from.id, toBot: to.id, say: 'kurz fragen', brief: 'Wie viel Geld ist diesen Monat übrig?',
  reply: 'Es sind **412 Euro** übrig.', state: 'replied', reason: null, createdAt: ago(20), finishedAt: ago(19),
  notes: [], files: [], approval: null, ...extra,
});

async function open(page, { handoffs } = {}) {
  const bots = await (await page.request.get('/api/bots')).json();
  const me = bots.find(bot => bot.primary) || bots[0], nova = bots.find(bot => bot.name === 'Nova');
  const list = handoffs?.({ me, nova }) ?? [
    hand(1, me, nova),
    hand(2, nova, me, { brief: 'Kannst du mir den Bericht schicken?', reply: 'Ja, ist unterwegs.', createdAt: ago(10), finishedAt: ago(9) }),
  ];
  const state = { list };
  const sent = { id: 2, botId: me.id, role: 'sent', fromBot: nova.id, text: 'geheimer Rohtext', at: ago(20), status: 'done', delegationId: 1, handoff: list[0] };
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: [sent] }) : route.continue());
  await page.route(url => url.pathname.startsWith('/api/pairs/'), route => route.fulfill({ json: { a: me.id, b: nova.id, handoffs: state.list } }));
  await page.goto('/');
  await expect(page.locator('.hl-line')).toBeVisible();
  return { me, nova, state };
}

for (const theme of ['light', 'dark']) {
  test(`a click on the line opens the pair page, Chat schließen goes back to the chat (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme } });
    try {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.emulateMedia({ colorScheme: theme });
      const { me, nova } = await open(page);
      await page.locator('.hl-line .hl-button').click();
      const view = page.locator('#pairView');
      await expect(view).toBeVisible();
      expect(page.url()).toContain(`#pair=${encodeURIComponent(me.id)},${encodeURIComponent(nova.id)}`);
      // The sidebar and the details stay; the chat itself is out of the way.
      await expect(page.locator('#sidebar')).toBeVisible();
      await expect(page.locator('#chatView')).toBeHidden();
      await expect(view.locator('.pair-pill')).toContainText(me.name);
      await expect(view.locator('.pair-pill')).toContainText(nova.name);
      await expect(view.locator('.pair-pill .pair-swap')).toBeVisible();
      await expect(view.locator('.pair-time')).toHaveCount(1);
      await expect(view.locator('.pair-time')).toContainText('Heute');
      await expect(view.locator('.chat-bubble')).toHaveCount(4); // two briefs, two answers
      await expect(view.locator('.pair-run')).toHaveCount(3); // Nova's answer and Nova's own question follow each other: one run, one name
      await expect(view.locator('.chat-bubble').nth(0)).toContainText('Wie viel Geld ist diesen Monat übrig?');
      await expect(view.locator('.chat-bubble').nth(1).locator('strong')).toHaveText('412 Euro'); // Markdown
      await expect(view.locator('.pair-name').nth(0)).toHaveText(me.name);
      await expect(view.locator('.pair-name').nth(1)).toHaveText(nova.name);
      await expect(view).not.toContainText('geheimer Rohtext');
      await expect(view).not.toContainText('Schließ deine Antwort');
      if (SHOTS) { await page.waitForTimeout(600); await page.screenshot({ path: `${SHOTS}/pair-page-${theme}.png` }); }
      await view.getByRole('button', { name: 'Chat schließen' }).click();
      await expect(view).toBeHidden();
      await expect(page.locator('#chatView')).toBeVisible();
      expect(page.url()).toContain(`#bot=${encodeURIComponent(me.id)}`);
      expect(errors).toEqual([]);
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });
}

test('narrow window: the pill sits right of the floating window bar, both names in sight', async ({ page }) => {
  for (const width of [390, 500]) {
    await page.setViewportSize({ width, height: 800 });
    const { me, nova } = await open(page);
    await page.locator('.hl-line .hl-button').click();
    const pill = page.locator('#pairView .pair-pill');
    await expect(pill).toBeVisible();
    await page.waitForTimeout(500); // the pill and the bar fade in
    for (const name of [me.name, nova.name]) {
      // What lies on top in the middle of the name is the name itself, and it is not cut off.
      expect(await pill.locator('b', { hasText: name }).evaluate(b => {
        const box = b.getBoundingClientRect(), y = box.top + box.height / 2;
        return [box.left + 2, box.right - 2].every(x => b.contains(document.elementFromPoint(x, y))) && b.scrollWidth <= b.clientWidth;
      }), `${name} at ${width}`).toBe(true);
    }
    await page.goto('about:blank');
  }
});

test('Escape and the browser back button close the page', async ({ page }) => {
  await open(page);
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#pairView')).toBeHidden();
  await expect(page.locator('#chatView')).toBeVisible();
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView')).toBeVisible();
  await page.goBack();
  await expect(page.locator('#pairView')).toBeHidden();
  await expect(page.locator('#chatView')).toBeVisible();
  await page.goForward();
  await expect(page.locator('#pairView')).toBeVisible();
  // The settings window stays in the page once opened: Escape closes it first, the next one the page.
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' }, cancelable: true })));
  await expect(page.locator('#settingsWindow')).toHaveClass(/\bopen\b/);
  await page.keyboard.press('Escape');
  await expect(page.locator('#settingsWindow')).not.toHaveClass(/\bopen\b/);
  await expect(page.locator('#pairView')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#pairView')).toBeHidden();
  await expect(page.locator('#chatView')).toBeVisible();
});

test('a page opened by its link (reload) stays, and picking another chat closes it', async ({ page }) => {
  const { nova } = await open(page);
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView')).toBeVisible();
  await page.reload();
  await expect(page.locator('#pairView')).toBeVisible();
  await expect(page.locator('#pairView .chat-bubble')).toHaveCount(4);
  await page.locator(`#sidebar [data-chat="${nova.id}"]`).first().click();
  await expect(page.locator('#pairView')).toBeHidden();
  await expect(page.locator('#chatView')).toBeVisible();
});

test('a new handoff between the two updates the open page, and a waiting job keeps the approval link under its files', async ({ page }) => {
  await page.route('**/api/attachments/f-draft', route => route.fulfill({ body: 'Monat;Betrag\nNovember;380', contentType: 'text/csv' }));
  const { me, nova, state } = await open(page);
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView .chat-bubble')).toHaveCount(4);
  const draft = { id: 'f-draft', name: 'vormonat.csv', mediaType: 'text/csv', size: 30 };
  state.list = [...state.list, hand(3, me, nova, { brief: 'Und der Monat davor?', reply: null, state: 'working', finishedAt: null, approval: 9, createdAt: Date.now() - 60000, files: [draft] })];
  await page.evaluate(({ me, nova, hand }) => window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message: { id: 9, botId: me.id, role: 'sent', fromBot: nova.id, text: 'x', at: Date.now(), status: 'done', handoff: hand }, bot: { id: me.id, working: false } }), lastEventId: '9' }), { me, nova, hand: state.list[2] });
  await expect(page.locator('#pairView .chat-bubble')).toHaveCount(5);
  // The file Nova showed so far is a card; the line that it waits for the approval stays under it.
  await expect(page.locator('#pairView [data-pair-row="r3"] .chat-doc')).toContainText('vormonat.csv');
  await expect(page.locator('#pairView .pair-status')).toContainText('wartet auf deine Freigabe');
  await expect(page.locator('#pairView a.pair-approval')).toHaveAttribute('href', `#bot=${nova.id}`);
  if (SHOTS) { await page.waitForTimeout(600); await page.screenshot({ path: `${SHOTS}/pair-page-waiting-files.png` }); }
});

test('an empty pair says so', async ({ page }) => {
  await open(page, { handoffs: () => [hand(1, { id: 'x' }, { id: 'y' })].slice(0, 0) });
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView .pair-empty')).toBeVisible();
});

test('the files the asked Orbi showed are file cards under its answer; a correction on its way says so', async ({ page }) => {
  await page.route('**/api/attachments/f-csv', route => route.fulfill({ body: 'Monat;Betrag\nDezember;412', contentType: 'text/csv' }));
  await open(page, { handoffs: ({ me, nova }) => [
    hand(1, me, nova, { reply: 'Hier ist die Tabelle.', files: [{ id: 'f-csv', name: 'monat.csv', mediaType: 'text/csv', size: 120 }] }),
    hand(2, me, nova, { brief: 'Und der Vormonat?', reply: null, state: 'working', finishedAt: null, createdAt: Date.now() - 60000, notes: [{ text: 'Bitte in Euro.', at: Date.now() - 30000, delivered: false }] }),
  ] });
  await page.locator('.hl-line .hl-button').click();
  const files = page.locator('#pairView .pair-files');
  await expect(files).toHaveCount(1);
  await expect(files.locator('.chat-doc')).toContainText('monat.csv');
  await expect(files.locator('pre[data-snippet]')).toContainText('Dezember;412');
  await expect(page.locator('#pairView .pair-pending')).toHaveText('Kommt beim nächsten Schritt an');
});

test('a line to several Orbis opens a menu with one conversation per Orbi', async ({ page, request }) => {
  if (!(await (await request.get('/api/bots')).json()).some(bot => bot.name === 'Lio')) await request.post('/api/bots', { data: { name: 'Lio' } });
  const bots = await (await request.get('/api/bots')).json();
  const me = bots.find(bot => bot.primary) || bots[0], nova = bots.find(bot => bot.name === 'Nova'), lio = bots.find(bot => bot.name === 'Lio');
  const toNova = hand(1, me, nova, { rootId: 'r' }), toLio = hand(2, me, lio, { rootId: 'r', brief: 'Und du, Lio?', reply: 'Alles gut.' });
  const rows = [toNova, toLio].map((h, i) => ({ id: 20 + i, botId: me.id, role: 'sent', fromBot: h.toBot, text: 'roh', at: Date.now() - 20 * 60000, status: 'done', delegationId: h.id, handoff: h }));
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: rows }) : route.continue());
  await page.route(url => url.pathname.startsWith('/api/pairs/'), route => route.fulfill({ json: { a: me.id, b: lio.id, handoffs: route.request().url().includes(encodeURIComponent(lio.id)) ? [toLio] : [toNova] } }));
  await page.goto('/');
  await expect(page.locator('.hl-line')).toHaveCount(1);
  await page.locator('.hl-line .hl-button').click();
  const menu = page.getByRole('menu');
  await expect(menu.getByRole('menuitem')).toHaveText(['Mit Nova', 'Mit Lio']);
  await menu.getByRole('menuitem', { name: 'Mit Lio' }).click();
  await expect(page.locator('#pairView')).toBeVisible();
  expect(page.url()).toContain(`#pair=${encodeURIComponent(me.id)},${encodeURIComponent(lio.id)}`);
  await expect(page.locator('#pairView .pair-pill')).toContainText('Lio');
  await expect(page.locator('#pairView .chat-bubble').first()).toContainText('Und du, Lio?');
});

test('an answer that arrives behind the pair page stays unread until the chat is back', async ({ page }) => {
  const { me } = await open(page);
  const reads = [];
  page.on('request', request => { if (request.method() === 'POST' && request.url().endsWith('/read')) reads.push(request.url()); });
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView')).toBeVisible();
  // Other specs leave unread chats in this server's title: count from what is there.
  const count = async () => Number(/^\((\d+)\)/.exec(await page.title())?.[1] || 0), before = await count();
  const bots = await (await page.request.get('/api/bots')).json();
  const bot = { ...bots.find(item => item.id === me.id), unread: 1 };
  await page.evaluate(value => window.__stream.onmessage({ data: JSON.stringify(value) }), { type: 'message', bot, message: { id: 50, botId: me.id, role: 'bot', text: 'Die Antwort.', at: Date.now(), status: 'done' } });
  await expect.poll(count).toBe(before + 1);
  expect(reads).toEqual([]);
  await page.locator('#pairClose').click();
  await expect.poll(count).toBe(before);
  expect(reads).toHaveLength(1);
});

test('on a narrow window two short names stand in the head in full', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  await page.locator('.hl-line .hl-button').click();
  const pill = page.locator('#pairView .pair-pill');
  await expect(pill).toBeVisible();
  await pill.evaluate(node => { const [a, b] = node.querySelectorAll('.pair-who > :last-child'); a.textContent = 'Romy'; b.textContent = 'Research'; });
  expect(await pill.locator('.pair-who > :last-child').evaluateAll(all => all.map(node => node.scrollWidth <= node.clientWidth + 1))).toEqual([true, true]);
});

test('what scrolls up fades out under the head, like in a chat', async ({ page }) => {
  await open(page);
  await page.locator('.hl-line .hl-button').click();
  await expect(page.locator('#pairView')).toBeVisible();
  const layers = await page.evaluate(() => [getComputedStyle(document.querySelector('.main'), '::before').zIndex, getComputedStyle(document.querySelector('#pairView')).zIndex, getComputedStyle(document.querySelector('.pair-top')).zIndex]);
  expect(layers[1]).toBe('auto'); // a layer of its own would cover the fade of the window
  expect(Number(layers[2])).toBeGreaterThan(Number(layers[0]));
});
