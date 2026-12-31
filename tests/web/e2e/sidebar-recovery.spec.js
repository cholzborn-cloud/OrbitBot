import { expect, test } from '@playwright/test';

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

// The live stream reconnects and the open chat reads its list again (chat.js resyncChat). When that read fails
// (the network is still shaky right after the stream came back), the chat keeps what it had: a full first page still
// offers "Ältere Nachrichten laden". Earlier the failed resync had already cleared hasMore, so older messages could no
// longer be reached until the page was reloaded.
test('a failed resync keeps "Ältere Nachrichten laden" of a full first page', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const message = id => ({ id, botId: bot.id, role: 'bot', text: `Nachricht ${id}`, at: Date.now() - (1000 - id) * 1000 });
  let reads = 0, failed;
  const resyncFailed = new Promise(resolve => { failed = resolve; });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET' || url.search) return route.fallback(); // the sidebar previews read with ?limit=
    if (++reads === 1) return route.fulfill(json(Array.from({ length: 200 }, (_, index) => message(index + 101))));
    failed();
    return route.fulfill(json({ error: 'unavailable' }, 503)); // the resync read fails
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await resyncFailed;
  await page.waitForTimeout(500);
  await expect(page.locator('#chatColumn')).toContainText('Nachricht 300');
  await expect(page.locator('#chatColumn [data-load-more]')).toHaveCount(1);
});

// The sidebar reads each chat's last messages (sidebar.js loadLast) on load and again on every resync. A live event that
// arrives while that read is on its way is newer than the list: here the person answers in the chat, which takes the
// "Braucht dich" mark away. The older list, which still ends on an open question, must not put the mark back.
test('an older sidebar list does not bring back "Braucht dich" after a newer message', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  await request.delete(`/api/bots/${bot.id}/messages`);
  let release, held;
  const gate = new Promise(resolve => { release = resolve; });
  const reading = new Promise(resolve => { held = resolve; });
  const question = { id: 999_001, botId: bot.id, role: 'bot', text: 'Passt das so?', at: Date.now() - 60_000, card: { kind: 'question', question: 'Passt das so?', options: ['Ja', 'Nein'] } };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && url.searchParams.get('limit') === '12', async route => {
    held();
    await gate;
    return route.fulfill(json([question])); // read before the answer below: it still ends on the open question
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await reading;
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Ja, passt.' } });
  await expect(page.locator('#chatColumn')).toContainText('Ja, passt.'); // the live event has arrived
  release();
  await page.waitForTimeout(800);
  await expect(page.locator(`#sidebar [data-key="bot:${bot.id}"] [data-dot="needs-you"]`)).toHaveCount(0);
});

// The server ends a turn that waits for the user, and the Orbi writes one more line under its card: that is the normal case,
// so the mark must not hang on the very last message. A reload and a resync read the same list.
test('"Braucht dich" survives a reload when a line follows the open card', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const line = (id, role, extra) => ({ id, botId: bot.id, role, text: 'Ich warte auf dich.', at: Date.now() - (1000 - id) * 1000, ...extra });
  const approval = status => ({ card: { kind: 'approval', approvalId: 77, status, text: 'Datei löschen' } }), question = { card: { kind: 'question', question: 'Passt das so?', options: ['Ja', 'Nein'] } };
  let list = [];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && url.searchParams.get('limit') === '12', route => route.fulfill(json(list)));
  const dot = page.locator(`#sidebar [data-key="bot:${bot.id}"] [data-dot="needs-you"]`);
  for (const [name, messages, open] of [
    ['an approval and a line', [line(1, 'bot', approval('pending')), line(2, 'bot')], true],
    ['an approval stays open after the user writes', [line(1, 'bot', approval('pending')), line(2, 'user')], true],
    ['a question and a line', [line(1, 'bot', question), line(2, 'bot')], true],
    ['a question the user wrote past', [line(1, 'bot', question), line(2, 'user'), line(3, 'bot')], false],
    ['a decided approval', [line(1, 'bot', approval('allowed')), line(2, 'bot')], false],
  ]) {
    list = messages;
    await page.goto('about:blank');
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.waitForTimeout(open ? 0 : 500);
    await expect(dot, name).toHaveCount(open ? 1 : 0);
  }
});

// Live events fed in by hand: what the sidebar keeps of a chat depends on their order, which the real server cannot be told.
async function stream(page) {
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  // Two frames later the sidebar is painted: a mark that should stay is checked on the new picture, not on the old one.
  return event => page.evaluate(event => {
    window.__stream.onmessage({ data: JSON.stringify(event) });
    return new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  }, event);
}

test('"Braucht dich" stays while the question is open, whatever other cards arrive', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && url.searchParams.get('limit') === '12', route => route.fulfill(json([])));
  const send = await stream(page);
  await page.goto(`/#bot=${bot.id}`);
  const dot = page.locator(`#sidebar [data-key="bot:${bot.id}"] [data-dot="needs-you"]`);
  await expect(page.locator(`#sidebar [data-key="bot:${bot.id}"]`)).toHaveCount(1);
  const message = (id, card, role = 'bot') => send({ type: 'message', message: { id, botId: bot.id, role, text: 'Zeile', card, attachments: [], reactions: [], createdAt: Date.now(), at: Date.now() } });
  const question = picked => ({ kind: 'question', question: 'Passt das so?', options: ['Ja', 'Nein'], picked });
  const approval = status => ({ kind: 'approval', approvalId: 78, status, text: 'Datei löschen' });
  const decided = status => send({ type: 'approval', approval: { id: 78, botId: bot.id, status } });

  await message(10, question(null));
  await expect(dot).toHaveCount(1);
  await message(11, { kind: 'line' });
  await decided('allowed');
  await expect(dot).toHaveCount(1);
  await message(10, question(0));
  await expect(dot).toHaveCount(0);

  await message(12, question(null));
  await message(13, question(null));
  await message(12, question(0));
  await expect(dot).toHaveCount(1);
  await message(14, null, 'user');
  await expect(dot).toHaveCount(0);

  // The person's earlier message comes again once the Orbi has heard it: the question asked since stays open.
  await message(16, question(null));
  await message(14, null, 'user');
  await expect(dot).toHaveCount(1);
  await message(16, question(0));
  await expect(dot).toHaveCount(0);

  await message(17, approval('pending'));
  await expect(dot).toHaveCount(1);
  // "Chat leeren" keeps the open approval, and its mark with it.
  await send({ type: 'messagesCleared', chatType: 'bot', chatId: bot.id, kept: [{ id: 17, botId: bot.id, role: 'bot', text: 'Zeile', card: approval('pending'), attachments: [], reactions: [], at: Date.now() }] });
  await expect(dot).toHaveCount(1);
  await message(17, approval('allowed'));
  await expect(dot).toHaveCount(0);
});

test('an older handoff line sent again does not take the place of the answer in a direct row', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [main] = await (await request.get('/api/bots')).json();
  const helper = await (await request.post('/api/bots', { data: { name: 'Zeilenhelfer' } })).json();
  try {
    await page.route(url => url.pathname === `/api/bots/${helper.id}/messages` && url.searchParams.get('limit') === '12', route => route.fulfill(json([])));
    const send = await stream(page);
    await page.goto(`/#bot=${main.id}`);
    const row = page.locator(`#sbList [data-key="bot:${helper.id}"]`);
    await expect(row).toHaveCount(1);
    const bot = { ...helper, preview: 'Das Paket ist da.', working: false, paused: false };
    const message = (id, role) => send({ type: 'message', message: { id, botId: helper.id, role, text: 'Zeile', attachments: [], reactions: [], at: Date.now() }, bot });
    await message(20, 'sent');
    await expect(row).toContainText('Hat mit anderen Orbis gesprochen');
    await message(21, 'bot');
    await expect(row).toContainText('Das Paket ist da.');
    await message(20, 'sent');
    await expect(row).toContainText('Das Paket ist da.');
  } finally { await request.delete(`/api/bots/${helper.id}`); }
});

test('a group row keeps its newest message: an older one sent again and a silent routine change nothing', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, archived: {} } });
  const [bot] = await (await request.get('/api/bots')).json();
  const helper = await (await request.post('/api/bots', { data: { name: 'Leistenhilfe' } })).json(); // a group needs two
  const made = [];
  for (const name of ['Leistengruppe', 'Nachbargruppe']) made.push(await (await request.post('/api/groups', { data: { name, members: [bot.id, helper.id] } })).json());
  const [group, other] = made;
  try {
    const at = minute => new Date(2030, 0, 1, 10, minute).getTime();
    const line = (groupId, id, minute, text, more = {}) => ({ id, groupId, sender: bot.id, text, at: at(minute), createdAt: at(minute), attachments: [], reactions: [], ...more });
    const lists = { [group.id]: [line(group.id, 1, 0, 'Alt')], [other.id]: [line(other.id, 2, 1, 'Nebenan')] };
    await page.route(url => /^\/api\/groups\/[^/]+\/messages$/.test(url.pathname) && url.searchParams.get('limit') === '12', route => route.fulfill(json(lists[new URL(route.request().url()).pathname.split('/')[3]] || [])));
    const send = await stream(page);
    await page.goto(`/#bot=${bot.id}`);
    const row = page.locator(`#sbList [data-key="group:${group.id}"]`);
    const order = () => page.locator('#sbList [data-key^="group:"]').evaluateAll((rows, keys) => rows.map(row => row.dataset.key).filter(key => keys.includes(key)), made.map(item => `group:${item.id}`));
    const first = [`group:${group.id}`, `group:${other.id}`], second = [...first].reverse();
    await expect(row).toContainText('Alt');
    await expect.poll(order).toEqual(second);
    const push = message => send({ type: 'groupMessage', message });

    // A routine line, then the same number again as hidden.
    const routine = line(group.id, 3, 3, 'Schau nach dem Paket', { sender: null, routine: 'Paket' });
    await push(routine);
    await expect(row).toContainText('Schau nach dem Paket');
    await expect.poll(order).toEqual(first);
    await push({ ...routine, cardAnswer: true });
    await expect(row).toContainText('Alt');
    await expect(row).not.toContainText('Schau nach dem Paket');
    await expect.poll(order).toEqual(second);

    // A newer answer, then the older message again (its steps).
    await push(line(group.id, 4, 2, 'Neue Antwort'));
    await expect(row).toContainText('Neue Antwort');
    await push(line(group.id, 1, 0, 'Alt', { steps: 14 }));
    await push(line(group.id, 4, 2, 'Geänderte Antwort'));
    await expect(row).toContainText('Geänderte Antwort');
    await push(line(group.id, 1, 0, 'Alt', { steps: 14 }));
    await page.waitForTimeout(300);
    await expect(row).toContainText('Geänderte Antwort');
    await expect.poll(order).toEqual(first);

    await send({ type: 'messagesCleared', chatType: 'group', chatId: group.id });
    await push(line(group.id, 1, 4, 'Nach dem Leeren'));
    await expect(row).toContainText('Nach dem Leeren');
  } finally { for (const item of made) await request.delete(`/api/groups/${item.id}`); await request.delete(`/api/bots/${helper.id}`); }
});

// A mail draft and a file come without words of their own: the line under the group used to read "Orbi: " and nothing.
test('a group whose last message is a draft or a file says which one', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const make = async name => (await request.post('/api/bots', { data: { name } })).json();
  const bots = [await make('Vorschau A'), await make('Vorschau B')], groups = [];
  try {
    for (const name of ['Mit Entwurf', 'Mit Datei']) groups.push(await (await request.post('/api/groups', { data: { name, members: bots.map(bot => bot.id), welcome: false } })).json());
    const last = [{ card: { kind: 'draft', status: 'draft', channel: 'email', recipients: ['a@b.de'], subject: 'Samstag', body: 'Hallo' } }, { attachments: [{ id: 'x', name: 'plan.pdf', mediaType: 'application/pdf', size: 3 }] }];
    for (const [at, group] of groups.entries()) await page.route(url => url.pathname === `/api/groups/${group.id}/messages`, route => route.request().method() === 'GET'
      ? route.fulfill(json([{ id: 5, groupId: group.id, sender: bots[0].id, text: '', at: Date.now(), attachments: [], ...last[at] }])) : route.fallback());
    await page.goto('/');
    await expect(page.locator(`[data-key="group:${groups[0].id}"] small`)).toHaveText('Vorschau A: Samstag');
    await expect(page.locator(`[data-key="group:${groups[1].id}"] small`)).toHaveText('Vorschau A: plan.pdf');
  } finally {
    for (const group of groups) await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});
