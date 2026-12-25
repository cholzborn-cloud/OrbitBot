import { expect, test } from '@playwright/test';

// Keyboard and screen reader findings of the step 8 user test (bundle "a11y"). Against the real orbitbotd with
// throwaway data; the chat history comes from page.route, so the tests choose its length and its cards.

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await (await request.post('/api/bots', { data: { name: 'Fokus', harness: 'claude' } })).json();
});
test.afterAll(async ({ request }) => { if (bot) await request.delete(`/api/bots/${bot.id}`); });

const focused = page => page.evaluate(() => {
  const el = document.activeElement;
  if (!el || el === document.body) return 'BODY';
  return el.id ? `#${el.id}` : `${el.tagName.toLowerCase()}.${String(el.className).split(' ')[0]}${el.closest('[data-message-id]') ? `@${el.closest('[data-message-id]').dataset.messageId}` : ''}`;
});
const message = (id, extra = {}) => ({ id, botId: bot.id, role: id % 2 ? 'bot' : 'user', text: `Nachricht ${id}`, error: false, attachments: [], reactions: [], createdAt: new Date(Date.UTC(2026, 0, 1) + id * 1000).toISOString(), ...extra });
/** Live events of the page: the test hands it events as if the server sent them. */
const pushable = page => page.addInitScript(() => {
  const Native = window.EventSource;
  window.__sources = [];
  window.EventSource = class extends Native { constructor(...args) { super(...args); window.__sources.push(this); } };
  window.__push = value => window.__sources.forEach(source => source.onmessage?.({ data: JSON.stringify(value), lastEventId: '' }));
});

test('the window bar (sidebar, search, new) comes first in Tab order, where it sits on screen', async ({ page, browserName }) => {
  test.skip(browserName === 'webkit', 'Safari leaves buttons out of Tab unless the user turns that on');
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => { document.activeElement?.blur(); });
  const order = [];
  for (let i = 0; i < 3; i++) { await page.keyboard.press('Tab'); order.push(await focused(page)); }
  expect(order).toEqual(['#toggleSide', '#openSearch', '#sbNew']);
});

test('every choice row in the settings tells a screen reader what it is about', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const names = {};
  for (const target of ['general', 'appearance', 'profile', 'usage']) {
    await page.evaluate(name => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: name, anchor: null }, cancelable: true })), target);
    await expect(page.locator('#settingsWindow')).toHaveAttribute('data-page', target);
    // General has no pills since the language became a menu; its choice is checked below.
    await expect(page.locator(target === 'general' ? '#settingsLanguage' : '#settingsWindow .st-pills').first()).toBeVisible();
    if (target === 'general') await expect(page.locator('#settingsLanguage').getByRole('button', { name: /Sprache/ })).toBeVisible();
    names[target] = await page.locator('#settingsWindow [role="radiogroup"]').evaluateAll(groups => groups.filter(group => group.checkVisibility()).map(group => group.getAttribute('aria-label') || (group.getAttribute('aria-labelledby') && document.getElementById(group.getAttribute('aria-labelledby'))?.textContent) || ''));
  }
  for (const [target, list] of Object.entries(names)) expect(list.filter(name => !name.trim()), `${target}: ${JSON.stringify(list)}`).toEqual([]);
  expect(names.profile).toContain('Länge der Antworten');
  expect(names.appearance).toContain('Hell oder dunkel');
});

test('answering a question card with the keyboard leaves the focus in the message box', async ({ page, browserName }) => {
  test.skip(browserName === 'webkit', 'Safari leaves buttons out of Tab unless the user turns that on');
  const question = message(5001, { role: 'bot', text: '', card: { kind: 'question', question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee'] } });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: [question] });
    // The answer as the server stores it (the user's line); the card itself stays as it was in this fake.
    return route.fulfill({ json: message(5002, { role: 'user', text: 'Kaffee' }) });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('#chatColumn [data-question-group]');
  await expect(card).toBeVisible();
  await card.locator('.approval-card__option-content').first().focus();
  await page.keyboard.press('ArrowDown');
  await expect(card.locator('.approval-card__option-content[aria-checked="true"]')).toHaveText(/Kaffee/);
  const send = card.locator('button', { hasText: 'Senden' });
  for (let i = 0; i < 6 && !(await send.evaluate(el => el === document.activeElement)); i++) await page.keyboard.press('Tab');
  await expect(send).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(() => focused(page)).toBe('#chatInput');
});

test('Tab onto "Ältere Nachrichten laden" keeps the focus; Enter loads and the focus stays on the button', async ({ page, browserName }) => {
  test.skip(browserName === 'webkit', 'Safari leaves buttons out of Tab unless the user turns that on');
  const older = [];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    const before = new URL(route.request().url()).searchParams.get('before');
    if (before) older.push(before);
    if (!before) return route.fulfill({ json: Array.from({ length: 200 }, (_, index) => message(1000 + index)) });
    return route.fulfill({ json: before === '1000' ? Array.from({ length: 200 }, (_, index) => message(600 + index)) : Array.from({ length: 3 }, (_, index) => message(100 + index)) });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const more = page.locator('#chatColumn [data-load-more]');
  await expect(more).toHaveCount(1);
  // From the first message backwards onto the button, as a keyboard user goes up the history.
  await page.locator('#chatColumn .chat-bubble').first().focus();
  await page.keyboard.press('Shift+Tab');
  await expect(more).toBeFocused();
  await page.waitForTimeout(800);
  expect(older, 'Tab alone does not load').toEqual([]);
  await expect(more).toBeFocused();
  await page.keyboard.press('Enter');
  await expect.poll(() => older).toEqual(['1000']);
  await expect(page.locator('#chatColumn')).toContainText('Nachricht 600');
  await expect(more).toBeFocused();
  expect(await more.evaluate(el => { const r = el.getBoundingClientRect(), feed = document.querySelector('#chatFeed').getBoundingClientRect(); return r.top >= feed.top && r.bottom <= feed.bottom; }), 'the focused button stays in sight').toBe(true);
  // The last page: the button goes, its place goes to the oldest message.
  await page.keyboard.press('Enter');
  await expect.poll(() => older).toEqual(['1000', '600']);
  await expect(more).toHaveCount(0);
  await expect.poll(() => focused(page)).toBe('div.chat-bubble@100');
});

test('a focused message keeps the focus when a new message redraws the chat', async ({ page }) => {
  await pushable(page);
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => route.request().method() === 'GET' ? route.fulfill({ json: Array.from({ length: 6 }, (_, index) => message(3000 + index)) }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatColumn')).toContainText('Nachricht 3005');
  await page.locator('#chatColumn [data-message-id="3002"] .chat-bubble').focus();
  await page.evaluate(value => window.__push(value), { type: 'message', message: message(3007, { role: 'bot', text: 'Neue Nachricht' }) });
  await expect(page.locator('#chatColumn')).toContainText('Neue Nachricht');
  await expect.poll(() => focused(page)).toBe('div.chat-bubble@3002');
});

// Round 2 of the focus fix: every block with controls keeps the focus, not only messages; a tap or click never moves
// it into the message box; a failed card request gives it back to the card. These use element.focus() and Enter, no
// Tab, so they also run in WebKit (the Mac app's WKWebView).
const messagesRoute = (page, botId, list, post) => page.route(url => url.pathname === `/api/bots/${botId}/messages`, route => route.request().method() === 'GET' ? route.fulfill({ json: list }) : post(route));

test('"Erneut senden" of a failed message with Enter leaves the focus in the message box, not on the page', async ({ page }) => {
  await messagesRoute(page, bot.id, [message(7001, { role: 'bot' })], route => route.fulfill({ status: 500, json: { error: 'kaputt' } }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#chatInput').fill('Hallo');
  await page.keyboard.press('Enter');
  const retry = page.locator('#chatColumn [data-failed] [data-retry]');
  await expect(retry).toBeVisible();
  await retry.focus();
  await page.keyboard.press('Enter');
  await expect(retry).toBeVisible(); // it failed again
  await expect.poll(() => focused(page)).toBe('#chatInput');
  await page.locator('#chatColumn [data-discard-failed]').click();
});

test('a paused Orbi: the focused "Fortsetzen" keeps the focus across a redraw', async ({ page, request }) => {
  await pushable(page);
  const paused = await (await request.post('/api/bots', { data: { name: 'Pause', harness: 'claude' } })).json();
  try {
    await request.post(`/api/bots/${paused.id}/pause`, { data: { paused: true } });
    await messagesRoute(page, paused.id, [message(7101, { botId: paused.id, role: 'bot' }), message(7102, { botId: paused.id, role: 'user', text: 'Mach weiter' })], route => route.continue());
    await page.goto(`/#bot=${paused.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    const resume = page.locator('#chatPaused [data-resume]');
    await expect(resume).toBeVisible();
    await resume.focus();
    // The same row once more (as after a reconnect): the chat is drawn again, nothing else changes.
    await page.evaluate(value => window.__push(value), { type: 'message', message: message(7102, { botId: paused.id, role: 'user', text: 'Mach weiter', reactions: [{ emoji: '👍', count: 1, me: true }] }) });
    await expect(page.locator('#chatColumn [data-message-id="7102"]')).toContainText('👍');
    await expect.poll(() => page.evaluate(() => document.activeElement?.matches('#chatPaused [data-resume]'))).toBe(true);
  } finally { await request.delete(`/api/bots/${paused.id}`); }
});

test('a question card answered by mouse leaves the focus where it was (a tap never opens the screen keyboard)', async ({ page }) => {
  const question = message(7201, { role: 'bot', text: '', card: { kind: 'question', question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee'] } });
  await messagesRoute(page, bot.id, [question], route => route.fulfill({ json: message(7202, { role: 'user', text: 'Tee' }) }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('#chatColumn [data-question-group]');
  await card.locator('.approval-card__option-content').first().click();
  const posted = page.waitForRequest(request => request.method() === 'POST' && request.url().includes(`/api/bots/${bot.id}/messages`));
  await card.locator('button', { hasText: 'Senden' }).click();
  await posted;
  await page.waitForTimeout(300);
  expect(await focused(page)).not.toBe('#chatInput');
});

test('a question card whose answer fails gives the keyboard focus back to its Send button', async ({ page, browserName }) => {
  test.skip(browserName === 'webkit', 'Safari leaves buttons out of Tab unless the user turns that on');
  const question = message(7301, { role: 'bot', text: '', card: { kind: 'question', question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee'] } });
  await messagesRoute(page, bot.id, [question], route => route.fulfill({ status: 500, json: { error: 'kaputt' } }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('#chatColumn [data-question-group]');
  await card.locator('.approval-card__option-content').first().focus();
  await page.keyboard.press('ArrowDown');
  const send = card.locator('button', { hasText: 'Senden' });
  for (let i = 0; i < 6 && !(await send.evaluate(el => el === document.activeElement)); i++) await page.keyboard.press('Tab');
  await expect(send).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(send).toBeEnabled();
  await expect(send).toBeFocused();
});

test('a question card whose answer fails late leaves the focus in the message box once the user types there', async ({ page, browserName }) => {
  test.skip(browserName === 'webkit', 'Safari leaves buttons out of Tab unless the user turns that on');
  const question = message(7351, { role: 'bot', text: '', card: { kind: 'question', question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee'] } });
  let release;
  const answered = new Promise(resolve => { release = resolve; });
  await messagesRoute(page, bot.id, [question], async route => { await answered; await route.fulfill({ status: 500, json: { error: 'kaputt' } }); });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('#chatColumn [data-question-group]');
  await card.locator('.approval-card__option-content').first().focus();
  await page.keyboard.press('ArrowDown');
  const send = card.locator('button', { hasText: 'Senden' });
  for (let i = 0; i < 6 && !(await send.evaluate(el => el === document.activeElement)); i++) await page.keyboard.press('Tab');
  await expect(send).toBeFocused();
  await page.keyboard.press('Enter');
  // While the answer is on its way the render puts the focus in the message box; the user starts typing there.
  await expect.poll(() => focused(page)).toBe('#chatInput');
  await page.keyboard.type('Hallo');
  release();
  await expect(send).toBeEnabled();
  await page.waitForTimeout(200);
  expect(await focused(page)).toBe('#chatInput');
  await expect(page.locator('#chatInput')).toHaveValue('Hallo');
});

test('a "Du bist dran" card whose answer fails keeps the focus on the pressed button', async ({ page }) => {
  const handoff = message(7401, { role: 'bot', text: '', card: { kind: 'handoff', question: 'Bitte kurz einloggen.', options: ['Erledigt', 'Gerade nicht'] } });
  await messagesRoute(page, bot.id, [handoff], route => route.fulfill({ status: 500, json: { error: 'kaputt' } }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const done = page.locator('#chatColumn [data-option="0"]');
  await done.focus();
  await page.keyboard.press('Enter');
  await expect(done).toBeEnabled();
  await expect(done).toBeFocused();
});

test('an approval whose decision fails: its buttons work again and the focus is back on the pressed one', async ({ page }) => {
  const approval = message(7501, { role: 'bot', text: 'Datei löschen', card: { kind: 'approval', status: 'pending', reason: 'loeschen', label: 'Endgültig löschen', alwaysAllow: false, approvalId: 'ap-7501' } });
  await messagesRoute(page, bot.id, [approval], route => route.continue());
  await page.route(url => url.pathname.startsWith('/api/approvals/'), route => route.fulfill({ status: 500, json: { error: 'kaputt' } }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const deny = page.locator('#chatColumn [data-approval="deny"]');
  await deny.focus();
  await page.keyboard.press('Enter');
  await expect(deny).toBeEnabled();
  await expect(deny).toBeFocused();
});

test('a focused new Orbi answer keeps the focus across a redraw', async ({ page }) => {
  await pushable(page);
  await messagesRoute(page, bot.id, [message(7601, { role: 'bot' })], route => route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const long = Array.from({ length: 60 }, (_, index) => `Wort${index}`).join(' ');
  await page.evaluate(([first, second]) => {
    window.__push({ type: 'message', message: first });
    const bubble = document.querySelector('#chatColumn [data-message-id="7603"] .chat-bubble');
    bubble.focus();
    window.__push({ type: 'message', message: second });
  }, [message(7603, { role: 'bot', text: long }), message(7605, { role: 'bot', text: 'Noch eine' })]);
  await expect(page.locator('#chatColumn')).toContainText('Noch eine');
  await expect.poll(() => focused(page)).toBe('div.chat-bubble@7603');
});
