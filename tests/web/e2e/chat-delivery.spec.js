import { expect, test } from '@playwright/test';

const file = name => ({ name, mimeType: 'text/plain', buffer: Buffer.from('private file content') });
const outbox = page => page.evaluate(() => Object.keys(localStorage).filter(key => key.startsWith('chat-outbox:')).map(key => JSON.parse(localStorage.getItem(key))));
const model = { harness: 'codex', model: 'gpt-5', effort: 'medium' };

// Stop the automatic greeting first. The paused test Orbis then queue real messages and attachments.
async function createBot(request, name) {
  const response = await request.post('/api/bots', { data: { name, ...model } });
  expect(response.ok()).toBeTruthy();
  const bot = await response.json();
  await request.post(`/api/bots/${bot.id}/stop`, { data: {} });
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: true } });
  return bot;
}
const chatTest = test.extend({
  bot: async ({ request }, use) => {
    await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
    const bot = await createBot(request, 'Postfach');
    await use(bot);
    await request.post(`/api/bots/${bot.id}/stop`, { data: {} });
    await request.delete(`/api/bots/${bot.id}`);
  },
  group: async ({ request, bot }, use) => {
    const other = await createBot(request, 'Empfang');
    const group = await (await request.post('/api/groups', { data: { name: 'Postrunde', members: [bot.id, other.id] } })).json();
    await request.patch(`/api/groups/${group.id}`, { data: model });
    await use({ ...group, other });
    await request.post(`/api/groups/${group.id}/stop`, { data: {} });
    await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${other.id}`);
  },
});

chatTest.afterEach(async ({ page }) => {
  expect((await page.pageErrors()).map(error => error.message)).toEqual([]);
});

async function open(page, type, chat) {
  await page.goto(`/#${type}=${chat.id}`);
  await expect(page.locator('#chatName')).toHaveText(chat.name);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

async function lostResponse(page, request, type, chat) {
  const path = `/api/${type}s/${chat.id}/messages`, posts = [];
  await page.route(`**${path}`, async route => {
    if (route.request().method() !== 'POST') return route.continue();
    posts.push(route.request().postDataJSON());
    if (posts.length === 1) return route.abort();
    // The first one arrives at the server after all, just before the retry: the page cannot know it yet.
    const response = await request.post(path, { data: posts[0] });
    expect(response.status()).toBe(202);
    await route.continue();
  });
  await open(page, type, chat);
  await page.locator('#chatFile').setInputFiles(file('Anhang.txt'));
  await page.locator('#chatSend').click();
  await expect(page.locator('[data-failed]')).toContainText('Anhang.txt');
  const [saved] = await outbox(page);
  expect(saved.body).toEqual({ text: '', clientId: expect.any(String), attachments: [saved.files[0].id] });
  expect(saved.files).toEqual([{ id: expect.any(String), name: 'Anhang.txt', size: file('a').buffer.length, mediaType: 'text/plain' }]);
  await page.reload();
  await page.locator('[data-retry]').click();
  await expect.poll(() => outbox(page)).toEqual([]);
  expect(posts).toEqual([saved.body, saved.body]);
  const rows = await (await request.get(path)).json();
  expect(rows.filter(row => row.attachments?.[0]?.id === saved.files[0].id)).toHaveLength(1);
  await expect(page.locator('#chatColumn [data-preview]')).toHaveCount(1);
}

chatTest('direct attachment without text survives a lost receipt and reload exactly once', async ({ page, request, bot }) => {
  await lostResponse(page, request, 'bot', bot);
});
chatTest('group attachment without text survives a lost receipt and reload exactly once', async ({ page, request, group }) => {
  await lostResponse(page, request, 'group', group);
});

// The server had the message, its answer was lost with the reload: the chat showed it twice, once as "not confirmed".
chatTest('a send whose answer was lost stands once after a reload', async ({ page, bot }) => {
  let saved = false;
  // Only the list tells the page, not the live stream.
  await page.addInitScript(() => { window.EventSource = class { constructor() { setTimeout(() => this.onopen?.(), 0); } close() {} }; });
  await page.route(`**/api/bots/${bot.id}/messages`, async route => {
    if (route.request().method() !== 'POST') return route.continue();
    await route.fetch();
    saved = true; // and no answer
  });
  await page.goto(`/#bot=${bot.id}`);
  const input = page.locator('#chatInput');
  await input.fill('Einmal reicht'); await input.press('Enter');
  await expect.poll(() => saved).toBe(true);
  expect(await outbox(page)).toHaveLength(1);
  await page.reload();
  await expect(page.locator('#chatColumn .chat-entry', { hasText: 'Einmal reicht' })).toHaveCount(1);
  await expect(page.locator('[data-failed]')).toHaveCount(0);
  await expect.poll(() => outbox(page)).toEqual([]);
});

chatTest('a send whose answer was lost is not called unconfirmed once the live stream brought it', async ({ page, bot }) => {
  await page.route(`**/api/bots/${bot.id}/messages`, async route => {
    if (route.request().method() !== 'POST') return route.continue();
    await route.fetch();
    await page.waitForTimeout(800); // the live stream is faster
    await route.abort();
  });
  await open(page, 'bot', bot);
  const input = page.locator('#chatInput');
  await input.fill('Kommt über den Strom'); await input.press('Enter');
  await expect.poll(() => outbox(page)).toEqual([]);
  await expect(page.locator('#chatColumn .chat-entry', { hasText: 'Kommt über den Strom' })).toHaveCount(1);
  await expect(page.locator('[data-failed]')).toHaveCount(0);
});

chatTest('reloading during a send keeps it for manual retry alongside a newer draft', async ({ page, bot }) => {
  const posts = [];
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route(`**/api/bots/${bot.id}/messages`, async route => {
    if (route.request().method() !== 'POST') return route.continue();
    posts.push(route.request().postDataJSON());
    if (posts.length > 1) return route.continue();
    await gate;
    await route.abort();
  });
  await open(page, 'bot', bot);
  const input = page.locator('#chatInput');
  await input.fill('Unterwegs'); await input.press('Enter');
  await expect.poll(() => posts.length).toBe(1);
  await input.fill('Nächste Nachricht');
  try { await page.reload(); } finally { release(); }
  await expect(page.locator('[data-failed]')).toContainText('Unterwegs');
  expect(posts).toHaveLength(1);
  await page.locator('[data-retry]').click();
  await expect.poll(() => outbox(page)).toEqual([]);
  expect(posts[1]).toEqual(posts[0]);
  await expect(input).toHaveValue('Nächste Nachricht');
});

chatTest('failed reply can be edited with its file, or discarded without losing a newer draft', async ({ page, request, bot }, info) => {
  const path = `/api/bots/${bot.id}/messages`, posts = [];
  const original = await (await request.post(path, { data: { text: 'Bezugsnachricht' } })).json();
  await page.route(`**${path}`, route => {
    if (route.request().method() !== 'POST') return route.continue();
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 503, json: { error: 'offline' } });
  });
  await open(page, 'bot', bot);
  await page.locator(`[data-message-id="${original.id}"] .chat-bubble`).click({ button: 'right' });
  await page.locator('#chatMessageMenu [data-key="reply"]').click();
  await page.locator('#chatFile').setInputFiles(file('Notiz.txt'));
  const input = page.locator('#chatInput');
  await input.fill('Erste Fassung');
  await page.locator('#chatSend').click();
  await expect(page.locator('[data-failed] .chat-quote')).toContainText('Bezugsnachricht');
  await page.screenshot({ path: info.outputPath('failed-reply.png') });
  await page.reload();
  await input.fill('Anderer Entwurf');
  await page.locator('[data-edit-failed]').click();
  await expect(input).toHaveValue('Anderer Entwurf');
  await input.fill('');
  await page.locator('[data-edit-failed]').click();
  await expect(input).toHaveValue('Erste Fassung');
  await input.fill('Neue Fassung');
  await page.reload();
  await expect(input).toHaveValue('Neue Fassung');
  await expect(page.locator('#chatAttachments')).toContainText('Notiz.txt');
  await expect(page.locator('#chatReplyText')).toContainText('Bezugsnachricht');
  await input.press('Enter');
  await expect(page.locator('[data-failed]')).toContainText('Neue Fassung');
  expect(posts[1]).toMatchObject({ text: 'Neue Fassung', attachments: posts[0].attachments, replyTo: original.id });
  expect(posts[1].clientId).not.toBe(posts[0].clientId);
  await input.fill('Behalten');
  await page.locator('[data-discard-failed]').click();
  await page.reload();
  await expect(input).toHaveValue('Behalten');
  expect(await outbox(page)).toEqual([]);
});

chatTest('clearing a chat drops the outbox and ignores delayed history', async ({ page, bot }) => {
  const path = `/api/bots/${bot.id}/messages`;
  let release, pending;
  const gate = new Promise(resolve => { release = resolve; });
  const waiting = new Promise(resolve => { pending = resolve; });
  await page.route(`**${path}`, async route => {
    if (route.request().method() === 'POST') return route.abort();
    if (route.request().method() !== 'GET') return route.continue();
    pending(); await gate;
    await route.fulfill({ json: [{ id: 900, botId: bot.id, role: 'user', text: 'Vor dem Leeren', at: Date.now() }] });
  });
  await page.goto(`/#bot=${bot.id}`, { waitUntil: 'domcontentloaded' });
  await waiting;
  await page.locator('#chatInput').fill('Fehlgeschlagen');
  await page.locator('#chatSend').click();
  await expect(page.locator('[data-failed]')).toBeVisible();
  await page.locator('#chatInput').fill('Entwurf');
  await page.locator('#chatMore').click();
  await page.getByRole('menuitem', { name: /Chat leeren/ }).click();
  await page.getByRole('button', { name: 'Leeren', exact: true }).click();
  await expect(page.locator('#chatColumn .chat-hello')).toBeVisible();
  const finished = page.waitForEvent('requestfinished', req => req.method() === 'GET' && req.url().endsWith(path));
  release(); await finished;
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(page.locator('#chatColumn .chat-hello')).toBeVisible();
  await expect(page.locator('#chatInput')).toHaveValue('');
  expect(await outbox(page)).toEqual([]);
});

chatTest('an empty group offers adding an Orbi and blocks sending', async ({ page, request, group, bot }, info) => {
  for (const member of [group.other, bot]) await request.delete(`/api/bots/${member.id}`);
  await open(page, 'group', group);
  await expect(page.locator('#chatGroupHint')).toContainText('Füge zuerst einen Orbi');
  await expect(page.locator('#chatInput')).toBeDisabled();
  await expect(page.locator('#chatAttach')).toBeDisabled();
  await expect(page.locator('#chatSend')).toBeDisabled();
  await expect(page.locator('#chatModel')).toBeHidden();
  await expect(page.locator('[data-suggestion]')).toHaveCount(0);
  await page.screenshot({ path: info.outputPath('empty-group.png') });
});

chatTest('a mail draft with nine attachments rejects two more before uploading either', async ({ page, bot }) => {
  const attachments = Array.from({ length: 9 }, (_, i) => ({ id: `file${i}`, name: `file${i}.txt`, size: 1, mediaType: 'text/plain' }));
  const card = { kind: 'draft', status: 'draft', channel: 'email', recipients: [], subject: 'Belege', body: 'Hallo', attachments };
  const message = { botId: bot.id, role: 'bot', id: 901, at: Date.now(), text: '', card };
  let uploads = 0;
  await page.route(`**/api/bots/${bot.id}/messages`, route => route.fulfill({ json: [message] }));
  await page.route('**/attachments?*', route => { uploads++; return route.continue(); });
  await open(page, 'bot', bot);
  // "Datei anhängen" sits in the menu of the send button's arrow.
  const attach = async () => {
    await expect(page.getByRole('menu')).toHaveCount(0); // the last menu has faded out
    await page.locator('[data-draft-menu]').click();
    await page.getByRole('menuitem', { name: 'Datei anhängen' }).click();
  };
  const chooser = page.waitForEvent('filechooser');
  await attach();
  await (await chooser).setFiles([file('a.txt'), file('b.txt')]);
  await expect(page.locator('#toast')).toContainText('10 Anhänge');
  expect(uploads).toBe(0);
  await page.route('**/api/drafts/901', route => {
    const ids = route.request().postDataJSON().attachments;
    expect(ids).toHaveLength(10);
    return route.fulfill({ json: { ...message, card: { ...card, attachments: [...attachments, { ...attachments[0], id: ids[9], name: 'a.txt' }] } } });
  });
  const last = page.waitForEvent('filechooser');
  await attach();
  await (await last).setFiles(file('a.txt'));
  await expect(page.locator('[data-draft-file-remove]')).toHaveCount(10);
  await expect(page.getByRole('menu')).toHaveCount(0);
  await page.locator('[data-draft-menu]').click();
  await expect(page.getByRole('menuitem', { name: 'Datei anhängen' })).toHaveAttribute('aria-disabled', 'true');
  expect(uploads).toBe(1);
});

chatTest('sending immediately after changing effort waits for the saved level', async ({ page, bot }) => {
  const order = [];
  await page.route('**/api/harnesses/codex/models*', route => route.fulfill({ json: { models: [{ id: model.model, label: 'GPT-5', efforts: ['low', 'medium', 'high'] }] } }));
  await page.route(`**/api/bots/${bot.id}`, async route => {
    if (route.request().method() !== 'PATCH') return route.continue();
    const response = await route.fetch();
    order.push((await response.json()).effort);
    await route.fulfill({ response });
  });
  await page.route(`**/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() === 'POST') order.push('sent');
    return route.continue();
  });
  await open(page, 'bot', bot);
  await page.locator('#chatInput').fill('Mit hoher Denkstufe');
  await page.locator('#chatModel').click();
  await page.locator('#chatModelMenu [role="slider"]').press('End');
  await page.keyboard.press('Escape');
  await page.locator('#chatInput').press('Enter');
  await expect(page.locator('.chat-bubble.user')).toContainText('Mit hoher Denkstufe');
  expect(order).toEqual(['high', 'sent']);
  await expect(page.locator('#chatModel')).toContainText('Hoch');
});

chatTest('a key the server knows for other content is "not sent"; the retry uses a new key', async ({ page, bot }) => {
  const posts = [];
  await page.route(`**/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() !== 'POST') return route.continue();
    posts.push(route.request().postDataJSON());
    if (posts.length > 1) return route.continue();
    return route.fulfill({ status: 409, json: { error: 'clientId was used for another message', code: 'client_id_reused' } });
  });
  await open(page, 'bot', bot);
  const input = page.locator('#chatInput');
  await input.fill('Neuer Inhalt'); await input.press('Enter');
  await expect(page.locator('[data-failed]')).toContainText('Nicht gesendet');
  const [saved] = await outbox(page);
  expect(saved.body.clientId).not.toBe(posts[0].clientId); // the stored retry already carries the new key
  await page.locator('[data-retry]').click();
  await expect.poll(() => outbox(page)).toEqual([]);
  expect(posts[1]).toEqual({ ...posts[0], clientId: saved.body.clientId });
});

chatTest('a card pick carries a key and retrying the same pick reuses it', async ({ page, bot }) => {
  const posts = [], now = Date.now();
  const card = { id: 900001, botId: bot.id, role: 'bot', text: '', at: now - 1000, status: 'done', card: { kind: 'handoff', question: 'Bitte melde dich an.', options: ['Fertig', 'Gerade nicht'] } };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: route.request().url().includes('?') ? [] : [card] });
    posts.push(route.request().postDataJSON());
    if (posts.length === 1) return route.abort(); // lost on the way: the card offers the options again
    return route.fulfill({ status: 202, json: { id: 900002, botId: bot.id, role: 'user', text: 'Fertig', at: Date.now(), status: 'queued', answer: { messageId: card.id, option: 0 } } });
  });
  await open(page, 'bot', bot);
  const done = page.locator(`[data-message-id="${card.id}"] [data-option="0"]`);
  await done.click();
  await expect.poll(() => posts.length).toBe(1);
  await expect(done).toBeEnabled();
  await done.click();
  await expect.poll(() => posts.length).toBe(2);
  expect(posts[0]).toEqual({ text: 'Fertig', answer: { messageId: card.id, option: 0 }, clientId: expect.any(String) });
  expect(posts[1]).toEqual(posts[0]);
});

chatTest('a click whose press and release straddle a feed update still reaches its card button', async ({ page, request, bot }) => {
  const posts = [], now = Date.now();
  const card = { id: 900011, botId: bot.id, role: 'bot', text: '', at: now - 1000, status: 'done', card: { kind: 'handoff', question: 'Bitte melde dich an.', options: ['Fertig', 'Gerade nicht'] } };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: route.request().url().includes('?') ? [] : [card] });
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 202, json: { id: 900012, botId: bot.id, role: 'user', text: 'Gerade nicht', at: Date.now(), status: 'queued', answer: { messageId: card.id, option: 1 } } });
  });
  await open(page, 'bot', bot);
  const later = page.locator(`[data-message-id="${card.id}"] [data-option="1"]`);
  await later.hover(); // waits until the button stands still under the pointer
  await page.mouse.down();
  // While the button is held, an update reaches the chat (another message arrives over the event stream, as when the
  // Orbi streams). Before the fix the feed was rebuilt under the pointer and the release clicked nothing.
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Zwischendurch' } });
  await page.waitForTimeout(800); // the event has arrived and its render had its frame
  await page.mouse.up();
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ text: 'Gerade nicht', answer: { messageId: card.id, option: 1 }, clientId: expect.any(String) });
  await expect(page.locator('#chatColumn')).toContainText('Zwischendurch'); // the held update is shown after the release
});

chatTest('a click still reaches its card button when the chat moves under a pointer that stays put', async ({ page, bot }) => {
  const posts = [], now = Date.now();
  const card = { id: 900021, botId: bot.id, role: 'bot', text: '', at: now - 1000, status: 'done', card: { kind: 'handoff', question: 'Bitte melde dich an.', options: ['Fertig', 'Gerade nicht'] } };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: route.request().url().includes('?') ? [] : [card] });
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 202, json: { id: 900022, botId: bot.id, role: 'user', text: 'Gerade nicht', at: Date.now(), status: 'queued', answer: { messageId: card.id, option: 1 } } });
  });
  await open(page, 'bot', bot);
  const later = page.locator(`[data-message-id="${card.id}"] [data-option="1"]`);
  await later.hover();
  // The press moves the card away under the pointer, as the feed does when it sticks to the bottom while an Orbi writes
  // or when WebKit clamps the scroll for a moment: the release lands next to the button.
  await page.evaluate(id => document.addEventListener('pointerdown', () => {
    const entry = document.querySelector(`#chatColumn [data-message-id="${id}"]`), gap = document.createElement('div');
    gap.style.height = '120px'; entry.before(gap);
  }, { once: true }), card.id);
  await page.mouse.down();
  await page.mouse.up();
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0]).toEqual({ text: 'Gerade nicht', answer: { messageId: card.id, option: 1 }, clientId: expect.any(String) });
});

chatTest('a press that the user drags off a card button and releases elsewhere clicks nothing', async ({ page, bot }) => {
  const posts = [], now = Date.now();
  const card = { id: 900031, botId: bot.id, role: 'bot', text: '', at: now - 1000, status: 'done', card: { kind: 'handoff', question: 'Bitte melde dich an.', options: ['Fertig', 'Gerade nicht'] } };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: route.request().url().includes('?') ? [] : [card] });
    posts.push(route.request().postDataJSON());
    return route.fulfill({ status: 202, json: {} });
  });
  await open(page, 'bot', bot);
  const later = page.locator(`[data-message-id="${card.id}"] [data-option="1"]`);
  await later.hover();
  const box = await later.boundingBox();
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2, box.y - 60, { steps: 4 }); // the user's own way of taking a press back
  await page.mouse.up();
  await page.waitForTimeout(300);
  expect(posts).toEqual([]);
});

chatTest('a lost receipt, then Edit and Send without a change, keeps the key: one message on the server', async ({ page, request, bot }) => {
  const path = `/api/bots/${bot.id}/messages`, posts = [];
  const original = await (await request.post(path, { data: { text: 'Bezug' } })).json();
  await page.route(`**${path}`, async route => {
    if (route.request().method() !== 'POST') return route.continue();
    posts.push(route.request().postDataJSON());
    if (posts.length === 1) return route.abort();
    await request.post(path, { data: posts[0] }); // the first one arrives after all, just before the second
    await route.continue();
  });
  await open(page, 'bot', bot);
  await page.locator(`[data-message-id="${original.id}"] .chat-bubble`).click({ button: 'right' });
  await page.locator('#chatMessageMenu [data-key="reply"]').click();
  const input = page.locator('#chatInput');
  await input.fill('Nur einmal'); await input.press('Enter');
  await expect(page.locator('[data-failed]')).toContainText('Versand nicht bestätigt');
  await page.reload();
  await page.locator('[data-edit-failed]').click();
  await expect(input).toHaveValue('Nur einmal');
  // Taking the reply away and setting it again is no new content.
  await page.locator('#chatReplyX').click();
  await page.locator(`[data-message-id="${original.id}"] .chat-bubble`).click({ button: 'right' });
  await page.locator('#chatMessageMenu [data-key="reply"]').click();
  await input.press('Enter');
  await expect.poll(() => outbox(page)).toEqual([]);
  expect(posts[1].clientId).toBe(posts[0].clientId);
  const rows = await (await request.get(path)).json();
  expect(rows.filter(row => row.text === 'Nur einmal')).toHaveLength(1);
});

chatTest('a second window drops its "not sent" copy once the first one delivered', async ({ page, context, bot }) => {
  await open(page, 'bot', bot);
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route(`**/api/bots/${bot.id}/messages`, async route => { if (route.request().method() === 'POST') await gate; return route.fallback(); });
  await page.locator('#chatInput').fill('Nur einmal, bitte.');
  await page.locator('#chatInput').press('Enter');
  await expect.poll(async () => (await outbox(page)).length).toBe(1);
  const second = await context.newPage();
  await open(second, 'bot', bot);
  await expect(second.locator('[data-failed]')).toHaveCount(1);
  release();
  await expect(second.locator('[data-failed]')).toHaveCount(0);
  await expect(second.locator('.chat-bubble.user', { hasText: 'Nur einmal, bitte.' })).toHaveCount(1);
  await second.close();
});

// The chat is drawn anew with every message, reaction or status of the server, also while a menu on a message is open.
chatTest('the message menu stays open when the chat is drawn anew under it, and goes with another chat', async ({ page, request, bot }) => {
  const path = `/api/bots/${bot.id}/messages`;
  const original = await (await request.post(path, { data: { text: 'Bezug' } })).json();
  await open(page, 'bot', bot);
  await page.locator(`[data-message-id="${original.id}"] .chat-bubble`).click({ button: 'right' });
  const menu = page.locator('#chatMessageMenu');
  await expect(menu).toBeVisible();
  await request.post(path, { data: { text: 'Noch etwas' } });
  await expect(page.locator('#chatColumn')).toContainText('Noch etwas');
  await expect(menu).toBeVisible();
  await menu.locator('[data-key="reply"]').click(); // still the menu of that message
  await expect(page.locator('#chatReplyX')).toBeVisible();
  await page.locator(`[data-message-id="${original.id}"] .chat-bubble`).click({ button: 'right' });
  await expect(menu).toBeVisible();
  const [other] = await (await request.get('/api/bots')).json();
  await page.evaluate(id => { location.hash = `#bot=${id}`; }, other.id);
  await expect(menu).toHaveCount(0);
});
