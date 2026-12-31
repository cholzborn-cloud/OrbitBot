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
/** Sends the events in the page and notes on every frame where the message `Nachricht 299` stands, `at` which time, and
 *  whether the column `ran` an animation at all. */
const watch = (page, events, ms = 700) => page.evaluate(async ({ events, ms, last }) => {
  const find = () => [...document.querySelectorAll('#chatColumn [data-message-id]')].find(el => el.dataset.messageId === last);
  const tops = [find().getBoundingClientRect().top], times = [];
  const start = performance.now(), at = [start];
  let next = 0, ran = false;
  await new Promise(done => {
    const frame = now => {
      times.push(now);
      tops.push(find().getBoundingClientRect().top);
      at.push(now);
      if (document.querySelector('#chatColumn').getAnimations().length) ran = true;
      const due = events[next];
      if (due && now - start >= due.after) { window.__stream.onmessage({ data: JSON.stringify(due.event) }); tops.push(find().getBoundingClientRect().top); at.push(now); next += 1; }
      if (now - start < ms) requestAnimationFrame(frame); else done();
    };
    requestAnimationFrame(frame);
  });
  const gaps = times.slice(1).map((time, i) => time - times[i]).sort((a, b) => a - b);
  return { tops, at, ran, median: gaps[Math.floor(gaps.length / 2)], worst: gaps.at(-1) };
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
    const { tops, at, ran, median, worst } = await watch(page, events);
    const steps = smooth(tops), travelled = tops[0] - tops.at(-1);
    console.log(name, 'travelled', Math.round(travelled), 'largest step', Math.round(-Math.min(...steps)), 'frame median', Math.round(median), 'worst', Math.round(worst));
    expect(travelled).toBeGreaterThan(20);
    expect(ran, name).toBe(true);
    // Not all at once. A step over frames the machine left out says nothing: the way is fastest at its start. What jumps
    // in the message's own frame has no time between and still counts.
    const quick = steps.filter((_, i) => at[i + 1] - at[i] <= 40);
    expect(-Math.min(0, ...quick), name).toBeLessThan(travelled * 0.7);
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

const gliding = page => page.locator('#chatColumn').evaluate(el => parseFloat(getComputedStyle(el).translate.split(' ')[1]) || 0);

test('a message that keeps growing is followed to its end, without holding the column', async ({ page, request }) => {
  await open(page, request);
  const first = message('bot', 'Anfang.');
  await send(page, first);
  await page.waitForTimeout(600);
  // The same message again and again, longer each time.
  const trace = await page.evaluate(async base => {
    const column = document.querySelector('#chatColumn'), feed = document.querySelector('#chatFeed'), offsets = [];
    for (let i = 1; i <= 40; i += 1) {
      window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message: { ...base, text: `Anfang.${' Und noch ein Satz, der die Zeile länger macht.'.repeat(i)}` } }) });
      await new Promise(done => setTimeout(done, 25));
      offsets.push(Math.abs(parseFloat(getComputedStyle(column).translate.split(' ')[1]) || 0));
    }
    await new Promise(done => setTimeout(done, 400));
    return { most: Math.max(...offsets), end: getComputedStyle(column).translate, gap: feed.scrollHeight - feed.scrollTop - feed.clientHeight };
  }, first.message);
  console.log('growing: most offset', Math.round(trace.most));
  expect(trace.most).toBeLessThan(2);
  expect(trace.end).toBe('none');
  expect(trace.gap).toBeLessThan(2);
});

test('status redraws while a new message glides do not stall it, and a decided card does not glide', async ({ page, request }) => {
  await open(page, request);
  const card = { kind: 'approval', approvalId: 601, reason: 'veroeffentlichen', label: 'Veröffentlichen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, detail: null, why: null, text: 'Die Seite veröffentlichen' };
  const asked = { type: 'message', message: { ...message('bot', '').message, card } };
  await send(page, asked);
  await page.waitForTimeout(700);
  await send(page, { type: 'message', message: { ...asked.message, card: { ...card, status: 'allowed' } } });
  expect(await gliding(page)).toBe(0);
  await page.waitForTimeout(600);
  await expect.poll(() => atEnd(page)).toBeLessThan(2);

  await send(page, message('user', 'Los.'));
  for (let i = 0; i < 16; i += 1) { await send(page, { type: 'status', botId: bot.id, working: true, status: `Schritt ${i}` }); await page.waitForTimeout(25); }
  expect(Math.abs(await gliding(page))).toBeLessThan(2);
  await expect.poll(() => atEnd(page)).toBeLessThan(2);
});

const live = page => page.locator('#chatColumn .chat-live');
const working = (status = 'Ich denke nach', on = true) => ({ type: 'status', botId: bot.id, working: on, status });
const final = (text, more) => { const event = message('bot', text); Object.assign(event.message, { msgKind: 'final', ...more }); return event; };
async function thinking(page) {
  await send(page, message('user', 'Frage?'));
  await send(page, working());
  await expect(live(page)).toBeVisible();
  await page.waitForTimeout(600);
}

for (const gap of [0, 16, 150, 600]) test(`the answer takes the place of the live line, the run ends ${gap} ms later: nothing falls or jumps`, async ({ page, request }) => {
  await open(page, request);
  await thinking(page);
  const { tops } = await watch(page, [{ after: 0, event: final('Hier ist die Antwort.') }, { after: gap, event: working('', false) }], gap + 600);
  const steps = smooth(tops);
  expect(-Math.min(...steps)).toBeLessThan(20);
  await expect(live(page)).toHaveCount(0);
});

test('after the answer the line returns only for a new step, and it comes gliding', async ({ page, request }) => {
  await open(page, request);
  await thinking(page);
  await send(page, final('Schon fertig.'));
  await send(page, working());
  await page.waitForTimeout(400);
  await expect(live(page)).toHaveCount(0);
  const { tops } = await watch(page, [{ after: 0, event: working('Speichert eine Datei') }]);
  expect(-Math.min(...smooth(tops))).toBeLessThan(40);
  expect(tops[0] - tops.at(-1)).toBeGreaterThan(20);
  await expect(live(page)).toContainText('Speichert eine Datei');
  await send(page, message('user', 'Noch was.'));
  await expect(live(page)).toHaveCount(1);
});

test('an interim that turns into the answer lets the line go without a jump', async ({ page, request }) => {
  await open(page, request);
  await thinking(page);
  const interim = message('bot', 'Ich sehe nach.');
  interim.message.msgKind = 'interim';
  await send(page, interim);
  await page.waitForTimeout(600);
  await expect(live(page)).toBeVisible();
  const { tops } = await watch(page, [{ after: 0, event: { type: 'message', message: { ...interim.message, msgKind: 'final' } } }]);
  expect(Math.max(...tops.slice(1).map((top, i) => Math.abs(top - tops[i])))).toBeLessThan(40);
  await expect(live(page)).toHaveCount(0);
  await expect.poll(() => atEnd(page)).toBeLessThan(2);
});

test('a message that grows while it still glides in carries on, without a jump, and ends at the end', async ({ page, request }) => {
  await open(page, request);
  const first = message('bot', 'Anfang.');
  const grown = i => ({ ...first, message: { ...first.message, text: `Anfang.${' Und noch ein Satz, der die Zeile länger macht.'.repeat(i)}` } });
  const { tops } = await watch(page, [{ after: 0, event: first }, ...[1, 2, 3, 4, 5, 6].map(i => ({ after: 20 + 30 * i, event: grown(i) }))], 1100);
  smooth(tops);
  expect(tops[0] - tops.at(-1)).toBeGreaterThan(20);
  await expect.poll(() => atEnd(page)).toBeLessThan(2);
  await expect(page.locator('#chatColumn')).not.toHaveClass(/is-carried/);
});

test('the first status that names its turn brings no line back under the answer', async ({ page, request }) => {
  await open(page, request);
  await thinking(page);
  await send(page, final('Fertig.'));
  await send(page, { ...working(), turn: 7 });
  await page.waitForTimeout(400);
  await expect(live(page)).toHaveCount(0);
  await send(page, { ...working(), turn: 8 });
  await expect(live(page)).toHaveCount(1);
});

test('in a group only the Orbi that answered leaves the live line', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await (await request.post('/api/bots', { data: { name: 'Gruppa', harness: 'claude' } })).json();
  other = await (await request.post('/api/bots', { data: { name: 'Gruppb', harness: 'claude' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Gleitgruppe', members: [bot.id, other.id] } })).json();
  try {
    await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
    await page.route(new RegExp(`/api/groups/${group.id}/messages(\\?.*)?$`), route => route.fulfill({ json: [{ id: 1, groupId: group.id, sender: null, text: 'Los.', replyTo: null, reactions: [], attachments: [], createdAt: Date.now() }] }));
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatColumn')).toContainText('Los.');
    for (const { id } of [bot, other]) await send(page, { type: 'status', botId: id, working: true, status: 'Ich denke nach', groupId: group.id });
    const figures = page.locator('#chatColumn .chat-live-group .chat-live-figures > *');
    await expect(figures).toHaveCount(2);
    await send(page, { type: 'groupMessage', message: { id: 2, groupId: group.id, sender: bot.id, text: 'Meine Antwort.', msgKind: 'final', replyTo: null, reactions: [], attachments: [], createdAt: Date.now() } });
    await expect(page.locator('#chatColumn')).toContainText('Meine Antwort.');
    await expect(figures).toHaveCount(1);
  } finally { await request.delete(`/api/groups/${group.id}`); }
});
