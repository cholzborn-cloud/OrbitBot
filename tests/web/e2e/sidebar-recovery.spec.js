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
