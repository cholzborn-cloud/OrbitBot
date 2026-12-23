import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// Keyboard and screen reader audit of the chat: every interactive thing in the cards (question, approval, login form,
// draft, products, weather, files, links) is reachable with Tab in reading order, has a name, shows a focus ring in light
// and dark, and Escape closes the settings dialog and gives focus back. New Orbi messages are announced once.

let bot, savedTheme;
test.beforeAll(async ({ request }) => {
  savedTheme = (await (await request.get('/api/settings')).json()).theme;
  // "system": the light and dark runs below come from emulateMedia; a fixed theme setting would keep both dark.
  await request.put('/api/settings', { data: { setupDone: true, theme: 'system' } });
  bot = await (await request.post('/api/bots', { data: { name: 'Tastatur', harness: 'claude' } })).json();
});
test.afterAll(async ({ request }) => {
  if (bot) await request.delete(`/api/bots/${bot.id}`);
  if (savedTheme) await request.put('/api/settings', { data: { theme: savedTheme } });
});

function messages() {
  let id = 920000;
  const at = () => ({ id: ++id, botId: bot.id, error: false, attachments: [], reactions: [], createdAt: new Date(Date.now() + id).toISOString() });
  const card = (kind, extra) => ({ ...at(), role: 'bot', text: '', card: { kind, ...extra } });
  return [
    card('question', { question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee'], picked: 1 }), // "Beantwortet" in green, also on white
    { ...at(), role: 'bot', text: 'Hier der Link: https://example.com/seite und eine Datei.', attachments: [{ id: 'f1', name: 'Bericht.pdf', mediaType: 'application/pdf', size: 1234 }] },
    card('question', { question: 'Wie lang soll es sein?', options: ['Kurz', 'Lang'], allowCustom: true, allowSkip: true }),
    card('approval', { approvalId: 'a11y-1', reason: 'befehl', label: 'Befehl ausführen', alwaysAllow: true, status: 'pending', origin: 'user', text: 'ls', detail: 'ls' }),
    card('secureForm', { secretName: 'moodle', secretKind: 'login', fields: ['username', 'password'], status: 'pending' }),
    card('draft', { status: 'draft', channel: 'email', recipients: ['anna@example.org'], subject: 'Hallo', body: 'Hallo Anna', options: ['Senden', 'Bearbeiten', 'Verwerfen'] }),
    card('block', { v: 1, type: 'products', items: [{ name: 'Gel-Nimbus', shop: 'Otto', price: '109,95 €', url: 'https://www.otto.de/p/1' }] }),
    card('block', { v: 1, ...CARDS.weather }),
  ];
}

/** What the keyboard user sees on the focused element: name, role and whether anything marks the focus. */
const probe = page => page.evaluate(() => {
  const el = document.activeElement;
  if (!el || el === document.body) return null;
  const s = getComputedStyle(el), ring = (s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0) || (s.boxShadow !== 'none' && /\dpx/.test(s.boxShadow));
  const name = el.getAttribute('aria-label') || (el.getAttribute('aria-labelledby') && document.getElementById(el.getAttribute('aria-labelledby'))?.textContent) || el.labels?.[0]?.textContent || el.textContent || el.getAttribute('title') || el.getAttribute('placeholder') || '';
  return { tag: el.tagName.toLowerCase(), cls: String(el.className).split(' ').slice(0, 2).join('.'), name: name.trim().slice(0, 40), ring, inCard: el.closest('[data-message-id], .chat-card, .approval-card, .chat-bubble')?.getAttribute('data-message-id') ?? null };
});

for (const theme of ['light', 'dark']) {
  test(`${theme}: Tab reaches every card control with a name and a visible focus ring`, async ({ page, browserName }) => {
    test.skip(browserName === 'webkit', 'Safari leaves buttons out of Tab unless the user turns that on; Chromium covers the order');
    await page.emulateMedia({ colorScheme: theme });
    await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: messages() }));
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await expect(page.locator('#chatColumn .chat-card, #chatColumn .approval-card').first()).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await page.locator('#chatFeed').focus();
    const seen = [];
    for (let i = 0; i < 60; i++) {
      await page.keyboard.press('Tab');
      const now = await probe(page);
      if (now) seen.push(now);
      if (now?.name === 'Nachricht an Tastatur' || now?.cls.includes('chat-model')) break;
    }
    const show = s => `${s.tag}.${s.cls} "${s.name}" ring=${s.ring}`;
        // The composer shows its focus as a line around the whole bar (and the caret), so it is not counted here.
    const bad = seen.filter(s => !s.name || !s.ring && s.cls !== '' && s.tag !== 'hr').map(show);
    expect(bad, 'unnamed or without focus ring').toEqual([]);
    for (const word of ['Kurz', 'Erlauben', 'Öffnen', 'Senden']) expect(seen.some(s => s.name.includes(word)), word).toBe(true);
  });
}

/** Controls without any name a screen reader could read, and quiet text under the contrast minimum. */
const audit = page => page.evaluate(() => {
  const visible = el => { const r = el.getBoundingClientRect(), s = getComputedStyle(el); return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && !el.closest('[inert], [hidden]'); };
  const nameOf = el => el.getAttribute('aria-label') || el.getAttribute('title') || (el.getAttribute('aria-labelledby') && [...el.getAttribute('aria-labelledby').split(' ')].map(i => document.getElementById(i)?.textContent).join('')) || el.labels?.[0]?.textContent || el.textContent.trim() || el.querySelector('img[alt]')?.alt || el.getAttribute('placeholder') || '';
  const unnamed = [...document.querySelectorAll('button, a[href], [role="button"], [role="switch"], [role="menuitem"], [role="tab"], input:not([type=hidden]), select, textarea, summary')]
    .filter(el => visible(el) && !nameOf(el).trim()).map(el => `${el.tagName.toLowerCase()}.${String(el.className).split(' ').slice(0, 2).join('.')}`);
  const canvas = document.createElement('canvas').getContext('2d');
  const rgba = c => { canvas.clearRect(0, 0, 1, 1); canvas.fillStyle = '#000'; canvas.fillStyle = c; canvas.fillRect(0, 0, 1, 1); const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data; return { r, g, b, a: a / 255 }; };
  const over = (top, under) => ({ r: top.r * top.a + under.r * (1 - top.a), g: top.g * top.a + under.g * (1 - top.a), b: top.b * top.a + under.b * (1 - top.a), a: 1 });
  const background = el => { const layers = []; for (let p = el; p; p = p.parentElement) { const c = rgba(getComputedStyle(p).backgroundColor); if (c.a > 0) { layers.push(c); if (c.a === 1) break; } } let base = { r: 255, g: 255, b: 255, a: 1 }; if (matchMedia('(prefers-color-scheme: dark)').matches) base = { r: 0, g: 0, b: 0, a: 1 }; for (const c of layers.reverse()) base = over(c, base); return base; };
  const lum = ({ r, g, b }) => { const f = v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
  const low = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const el = node.parentElement;
    if (!node.textContent.trim() || !visible(el) || el.closest('.hl-line, [class*="handoff"], script, style, svg, .sr-only, :disabled, [aria-disabled="true"]')) continue;
    const s = getComputedStyle(el); if (s.opacity === '0') continue;
    let opacity = 1; for (let p = el; p; p = p.parentElement) opacity *= Number(getComputedStyle(p).opacity);
    const fg = rgba(s.color); fg.a *= opacity;
    const bg = background(el), text = over(fg, bg), l1 = lum(text), l2 = lum(bg), ratio = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    const size = parseFloat(s.fontSize), large = size >= 24 || (size >= 18.66 && Number(s.fontWeight) >= 700);
    if (ratio < (large ? 3 : 4.5)) low.push(`${ratio.toFixed(2)} ${el.tagName.toLowerCase()}.${String(el.className).split(' ')[0]} "${node.textContent.trim().slice(0, 24)}"`);
  }
  return { unnamed: [...new Set(unnamed)], low: [...new Set(low)] };
});

for (const theme of ['light', 'dark']) {
  test(`${theme}: every control has a name and quiet text keeps its contrast`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: theme });
    await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: messages() }));
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await expect(page.locator('#chatColumn .chat-card, #chatColumn .approval-card').first()).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await page.waitForTimeout(800);
    const result = await audit(page);
    console.log(JSON.stringify(result, null, 1));
    expect(result.unnamed, 'controls without a name').toEqual([]);
    expect(result.low, 'text under the contrast minimum').toEqual([]);
  });
}

test('settings dialog: Escape closes it and focus goes back to where it was', async ({ page }) => {
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: messages() }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const opener = page.locator('#chatInput');
  await opener.focus();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'security' }, cancelable: true })));
  const dialog = page.locator('dialog[open], [role="dialog"]:visible').first();
  await expect(dialog).toBeVisible();
  await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest('dialog, [role="dialog"], #settings, .settings'))).toBe(true); // focus moves into the dialog
  // Contrast is measured on the settled dialog, not halfway through its fade-in.
  await page.waitForFunction(() => document.getAnimations().every(a => a.playState !== 'running'));
  const result = await audit(page);
  expect(result.unnamed, 'controls without a name').toEqual([]);
  expect(result.low, 'text under the contrast minimum').toEqual([]);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();
});

test('reduced motion: no transition or animation keeps running', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: messages() }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.waitForTimeout(500);
  const moving = await page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running' && !a.effect?.target?.closest('.sr-only')).map(a => `${a.effect?.target?.tagName?.toLowerCase()}.${String(a.effect?.target?.className).split(' ')[0]} ${a.animationName || a.transitionProperty}`));
  expect([...new Set(moving)], 'running animations').toEqual([]);
});

test('a new Orbi message is announced once, the chat itself is not a live region', async ({ page, request }) => {
  const [first] = await (await request.get('/api/bots')).json();
  await page.goto(`/#bot=${first.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatFeed')).toHaveAttribute('aria-live', 'off');
  await page.evaluate(() => {
    window.__said = [];
    new MutationObserver(() => { const text = document.querySelector('#chatAnnounce').textContent; if (text) window.__said.push(text); }).observe(document.querySelector('#chatAnnounce'), { childList: true, characterData: true, subtree: true });
  });
  await runAsOrbi(request, `${orbiCall('show', { card: { type: 'weather', city: 'Hamburg', icon: 'rain', temp: 4, cond: 'Regen', hi: 6, lo: 2, hours: [], days: [] }, text: 'Heute wird es nass in Hamburg.' })}\necho END`);
  await expect.poll(() => page.evaluate(() => window.__said.length), { timeout: 10_000 }).toBeGreaterThan(0);
  await page.waitForTimeout(1500);
  const said = await page.evaluate(() => window.__said);
  expect(said.filter(text => text.includes('nass in Hamburg')), 'announced once').toHaveLength(1);
});

test('a new Orbi line in a group is announced, and again when it becomes the answer', async ({ page, request }) => {
  const member = await (await request.post('/api/bots', { data: { name: 'Ansage', harness: 'claude' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Ansagen', members: [bot.id, member.id] } })).json();
  try {
    const base = { groupId: group.id, replyTo: null, reactions: [], attachments: [] };
    const root = { ...base, id: 930001, sender: null, text: 'Wie wird das Wetter?', at: Date.now() - 60000 };
    await page.route(new RegExp(`/api/groups/${group.id}/messages(\\?.*)?$`), route => route.request().method() === 'GET' ? route.fulfill({ json: [root] }) : route.continue());
    // The live events of the page: the test hands it events as if the server sent them.
    await page.addInitScript(() => {
      const Native = window.EventSource;
      window.__sources = [];
      window.EventSource = class extends Native { constructor(...args) { super(...args); window.__sources.push(this); } };
      window.__push = value => window.__sources.forEach(source => source.onmessage?.({ data: JSON.stringify(value), lastEventId: '' }));
    });
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await expect(page.locator('#chatName')).toHaveText('Ansagen');
    await expect(page.locator('#chatColumn')).toContainText('Wie wird das Wetter?');
    await page.evaluate(() => {
      window.__said = [];
      new MutationObserver(() => { const text = document.querySelector('#chatAnnounce').textContent; if (text) window.__said.push(text); }).observe(document.querySelector('#chatAnnounce'), { childList: true, characterData: true, subtree: true });
    });
    const line = extra => ({ type: 'groupMessage', message: { ...base, id: 930002, sender: member.id, requestId: root.id, at: Date.now(), ...extra } });
    await page.evaluate(value => window.__push(value), line({ text: 'Morgen wird es sonnig in Hamburg, bis 12 Grad.', msgKind: 'interim' }));
    await expect.poll(() => page.evaluate(() => window.__said), { timeout: 10_000 }).toContain('Ansage: Morgen wird es sonnig in Hamburg, bis 12 Grad.');
    // The final takes the interim's place (same id): it is read once more, with its new words.
    await page.evaluate(value => window.__push(value), line({ text: 'Morgen wird es sonnig in Hamburg, bis 12 Grad, am Abend Wind.', msgKind: 'final' }));
    await expect.poll(() => page.evaluate(() => window.__said), { timeout: 10_000 }).toContain('Ansage: Morgen wird es sonnig in Hamburg, bis 12 Grad, am Abend Wind.');
    // A status line of the server is no Orbi message.
    await page.evaluate(value => window.__push(value), { type: 'groupMessage', message: { ...base, id: 930003, sender: null, kind: 'status_answer', text: 'Ansage arbeitet.', at: Date.now() } });
    await page.waitForTimeout(1500);
    const said = await page.evaluate(() => window.__said);
    expect(said.filter(text => text.includes('sonnig')), 'interim once, final once').toHaveLength(2);
    expect(said.filter(text => text.includes('arbeitet')), 'no status line').toHaveLength(0);
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${member.id}`);
  }
});
