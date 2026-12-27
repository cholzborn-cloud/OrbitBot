import { expect, test } from '@playwright/test';

// Sending in a chat that scrolls: the view moves once, down to the new end, whatever arrives at the same time.
// Measured after every painted frame: a resize observer scrolls after the frame callbacks, so those alone would miss the jump.
const COUNT = 60, LAST = String(930000 + COUNT - 1);
let bot, id = 950000;

async function open(page, request, width) {
  await page.setViewportSize({ width, height: 900 });
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await (await request.post('/api/bots', { data: { name: 'Sprunga', harness: 'claude' } })).json();
  const now = Date.now() - 100000;
  const list = Array.from({ length: COUNT }, (_, i) => ({ id: 930000 + i, botId: bot.id, role: i % 3 ? 'bot' : 'user', text: `Nachricht ${i}. Ein Satz, damit die Zeile eine Zeile ist.`, error: false, attachments: [], reactions: [], createdAt: now + i }));
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), async route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: list });
    const { text, clientId } = route.request().postDataJSON();
    await new Promise(done => setTimeout(done, 40));
    return route.fulfill({ status: 202, json: { id: ++id, botId: bot.id, role: 'user', text, clientId, error: false, attachments: [], reactions: [], createdAt: Date.now(), status: 'queued' } });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn')).toContainText(`Nachricht ${COUNT - 1}.`);
  await page.waitForTimeout(800);
}
test.afterEach(async ({ request }) => { if (bot) await request.delete(`/api/bots/${bot.id}`); });

/** Sends `text` with the form and notes after each painted frame where the message that was last stands. `load`: busy ms per frame. */
const sendAndWatch = (page, text, events, load) => page.evaluate(async ({ text, events, load, last }) => {
  const input = document.querySelector('#chatInput'), feed = document.querySelector('#chatFeed');
  const top = () => document.querySelector(`#chatColumn [data-message-id="${last}"]`).getBoundingClientRect().top;
  const painted = () => new Promise(done => requestAnimationFrame(() => { const { port1, port2 } = new MessageChannel(); port1.onmessage = done; port2.postMessage(0); }));
  input.value = text; input.dispatchEvent(new Event('input', { bubbles: true }));
  await new Promise(done => setTimeout(done, 400));
  const tops = [top()], start = performance.now(), due = [...events];
  document.querySelector('#chatForm').requestSubmit();
  // A slow machine draws few frames: it ends when the chat has come to rest, not after a fixed time.
  for (let rest = 0; performance.now() - start < 8000 && (performance.now() - start < 1100 || rest < 8);) {
    await painted();
    tops.push(top());
    rest = tops[0] - top() > 20 && top() === tops.at(-2) ? rest + 1 : 0;
    while (due.length && performance.now() - start >= due[0].after) window.__stream.onmessage({ data: JSON.stringify(due.shift().event) });
    for (const until = performance.now() + load; performance.now() < until;);
  }
  return { tops, gap: feed.scrollHeight - feed.scrollTop - feed.clientHeight };
}, { text, events, load, last: LAST });

for (const [name, width] of [['narrow', 420], ['wide', 1280]]) test(`sending moves the view once, ${name}`, async ({ page, request }) => {
  test.setTimeout(120000);
  await open(page, request, width);
  const line = after => ({ after, event: { type: 'status', botId: bot.id, working: true, status: 'Ich denke nach' } });
  const answer = after => ({ after, event: { type: 'message', message: { id: ++id, botId: bot.id, role: 'bot', msgKind: 'final', text: 'Hier ist die Antwort.', error: false, attachments: [], reactions: [], createdAt: Date.now() } } });
  // The line of the last round is gone and the chat stands still before the next one is measured.
  const rest = async () => {
    await page.evaluate(botId => window.__stream.onmessage({ data: JSON.stringify({ type: 'status', botId, working: false, status: '' }) }), bot.id);
    await expect(page.locator('#chatColumn .chat-live')).toHaveCount(0);
    await page.waitForTimeout(300);
    await expect(page.locator('#chatColumn')).not.toHaveClass(/is-carried/);
  };
  const failures = [];
  for (const load of [0, 35]) for (const [what, text, events] of [
    ['alone', 'Kurz.', () => []],
    ['line at once', 'Kurz.', () => [line(0)]],
    ['line while it glides', 'Kurz.', () => [line(100)]],
    ['line and answer', 'Kurz.', () => [line(0), answer(60)]],
    ['several lines, line at once', 'Eins.\nZwei.\nDrei.\nVier.', () => [line(0)]],
  ]) {
    const { tops, gap } = await sendAndWatch(page, text, events(), load);
    const back = Math.max(...tops.slice(1).map((top, i) => top - tops[i])), past = tops.at(-1) - Math.min(...tops);
    if (back > 1.5 || past > 1.5 || gap > 1.5 || tops[0] - tops.at(-1) < 20) failures.push(`${what}, load ${load}: ${tops.map(Math.round).filter((top, i, all) => top !== all[i - 1]).join(' ')} (gap ${gap})`);
    await rest();
  }
  expect(failures).toEqual([]);
});
