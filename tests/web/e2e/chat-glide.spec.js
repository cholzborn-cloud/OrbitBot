import { expect, test } from '@playwright/test';

// A new message: the chat makes room gliding. The reader who scrolled up is never moved.
const COUNT = 300;
let bot, other;

async function open(page, request) {
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await (await request.post('/api/bots', { data: { name: 'Gleitka', harness: 'claude' } })).json();
  other = await (await request.post('/api/bots', { data: { name: 'Anderka', harness: 'claude' } })).json();
  const now = Date.now() - 100000;
  const list = id => Array.from({ length: COUNT }, (_, i) => ({ id: 930000 + i, botId: id, role: i % 3 ? 'bot' : 'user', text: `Nachricht ${i}. Ein Satz, damit die Zeile eine Zeile ist.`, error: false, attachments: [], reactions: [], createdAt: now + i }));
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  for (const { id } of [bot, other]) await page.route(new RegExp(`/api/bots/${id}/messages(\\?.*)?$`), route => route.fulfill({ json: list(id) }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn')).toContainText(`Nachricht ${COUNT - 1}.`);
  await page.waitForTimeout(800);
}
test.afterEach(async ({ request }) => { for (const b of [bot, other]) if (b) await request.delete(`/api/bots/${b.id}`); });

let id = 940000;
const message = (role, text) => ({ type: 'message', message: { id: ++id, botId: bot.id, role, text, error: false, attachments: [], reactions: [], createdAt: Date.now() } });
const send = (page, event) => page.evaluate(event => window.__stream.onmessage({ data: JSON.stringify(event) }), event);
const atEnd = page => page.locator('#chatFeed').evaluate(feed => feed.scrollHeight - feed.scrollTop - feed.clientHeight);
/** Sends the events in the page and notes on every frame where the message `Nachricht 299` stands. */
const watch = (page, events, ms = 700) => page.evaluate(async ({ events, ms, last }) => {
  const find = () => [...document.querySelectorAll('#chatColumn [data-message-id]')].find(el => el.dataset.messageId === last);
  const tops = [find().getBoundingClientRect().top], times = [];
  const start = performance.now();
  let next = 0;
  await new Promise(done => {
    const frame = now => {
      times.push(now);
      tops.push(find().getBoundingClientRect().top);
      const due = events[next];
      if (due && now - start >= due.after) { window.__stream.onmessage({ data: JSON.stringify(due.event) }); tops.push(find().getBoundingClientRect().top); next += 1; }
      if (now - start < ms) requestAnimationFrame(frame); else done();
    };
    requestAnimationFrame(frame);
  });
  const gaps = times.slice(1).map((time, i) => time - times[i]).sort((a, b) => a - b);
  return { tops, median: gaps[Math.floor(gaps.length / 2)], worst: gaps.at(-1) };
}, { events, ms, last: String(930000 + COUNT - 1) });
/** The message only ever moves up, a little each frame: no jump, and nothing that goes back. */
function smooth(tops) {
  const steps = tops.slice(1).map((top, i) => top - tops[i]);
  expect(Math.max(...steps), `moved down: ${steps.filter(Boolean).join(' ')}`).toBeLessThan(1.5);
  return steps;
}

test('at the end of a long chat the messages glide up, also for a long one and two quick ones', async ({ page, request }) => {
  await open(page, request);
  for (const [name, events] of [
    ['own', [{ after: 0, event: message('user', 'Meine Frage.') }]],
    ['long', [{ after: 0, event: message('user', 'Eine lange Zeile.\n\n'.repeat(5)) }]],
    ['quick', [{ after: 0, event: message('user', 'Eins.') }, { after: 90, event: message('user', 'Zwei.') }]],
    ['answer', [{ after: 0, event: message('bot', 'Hier ist die Antwort.') }]],
  ]) {
    const { tops, median, worst } = await watch(page, events);
    const steps = smooth(tops), travelled = tops[0] - tops.at(-1);
    console.log(name, 'travelled', Math.round(travelled), 'largest step', Math.round(-Math.min(...steps)), 'frame median', Math.round(median), 'worst', Math.round(worst));
    expect(travelled).toBeGreaterThan(20);
    expect(-Math.min(...steps), name).toBeLessThan(travelled * 0.7); // not all at once
    await expect.poll(() => atEnd(page)).toBeLessThan(2);
    await expect(page.locator('#chatColumn')).not.toHaveClass(/is-carried/);
    expect(await page.locator('#chatColumn').evaluate(el => getComputedStyle(el).translate)).toBe('none');
  }
});

test('a reader further up is not moved by a pixel, and scrolling ends a glide', async ({ page, request }) => {
  await open(page, request);
  await page.mouse.move(700, 400);
  await page.mouse.wheel(0, -900);
  await page.waitForTimeout(600);
  const top = () => page.locator('#chatFeed').evaluate(feed => feed.scrollTop);
  const before = await top();
  await send(page, message('bot', 'Etwas Neues.'));
  await send(page, message('bot', 'Und noch etwas.'));
  await page.waitForTimeout(900);
  expect(await top()).toBe(before);
  expect(await page.locator('#chatColumn').evaluate(el => el.getAnimations().length)).toBe(0);

  await page.locator('#chatFeed').evaluate(feed => { feed.scrollTop = feed.scrollHeight; });
  await page.mouse.wheel(0, 2000);
  await page.waitForTimeout(600);
  await page.evaluate(() => document.documentElement.style.setProperty('--orbit-tempo', '8'));
  await send(page, message('user', 'Langsam.'));
  await expect.poll(() => page.locator('#chatColumn').evaluate(el => el.getAnimations().length)).toBe(1); // it starts with the next frame
  await page.mouse.wheel(0, -400);
  await expect.poll(() => page.locator('#chatColumn').evaluate(el => el.getAnimations().length)).toBe(0);
  await expect(page.locator('#chatColumn')).not.toHaveClass(/is-carried/);
  await page.waitForTimeout(400);
  expect(await atEnd(page)).toBeGreaterThan(100);
});

test('a chat switch takes no glide along, and reduced motion has none', async ({ page, request }) => {
  await open(page, request);
  await page.evaluate(() => document.documentElement.style.setProperty('--orbit-tempo', '8'));
  await send(page, message('user', 'Gleich weg.'));
  await page.evaluate(to => { location.hash = `#bot=${to}`; }, other.id);
  await expect(page.locator('#chatName')).toHaveText('Anderka');
  await expect.poll(() => page.locator('#chatColumn').evaluate(el => getComputedStyle(el).translate)).toBe('none');
  await expect(page.locator('#chatColumn')).not.toHaveClass(/is-carried/);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(to => { document.documentElement.style.removeProperty('--orbit-tempo'); location.hash = `#bot=${to}`; }, bot.id);
  await expect(page.locator('#chatName')).toHaveText('Gleitka');
  await page.waitForTimeout(500);
  await send(page, message('user', 'Sofort.'));
  await expect(page.locator('#chatColumn')).toContainText('Sofort.');
  expect(await page.locator('#chatColumn').evaluate(el => el.getAnimations({ subtree: true }).filter(a => a.playState === 'running' && a.effect.getComputedTiming().duration > 1).length)).toBe(0);
  await expect.poll(() => atEnd(page)).toBeLessThan(2);
});
