// The pictures of the README and the tour: the real web UI (crates/server/assets) with a made-up team, shot in Chromium.
//   node design/readme/shoot.mjs                 all pictures
//   node design/readme/shoot.mjs team approval   only these
//   ORBITBOT_URL=http://127.0.0.1:7420 ORBITBOT_KEY=… node …    draws the map of places.png with a running orbitbotd (else a plain stand-in)
// Output: docs/assets/readme/<name>.png (team also as team-dark.png). The drawings come from graphics.py. No server is needed: every request of the page is answered here, from the
// repository's assets and the demo data below, so nothing real can get into a picture. Needs `npm ci` and
// `npx playwright install chromium`. Photos: photos/SOURCES.md (CC0). Nothing here ships with the app.
import { mkdirSync, readFileSync } from 'node:fs';
import { extname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';

const at = path => fileURLToPath(new URL(path, import.meta.url));
const ASSETS = at('../../crates/server/assets/'), PHOTOS = at('./photos/'), OUT = at('../../docs/assets/readme/');
const ICON = at('../app-icon/orbitbot-icon-light.png');
const ORIGIN = 'http://orbitbot.localhost';
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };

// ---------------------------------------------------------------- demo data (all of it is made up)
const MIN = 60000, NOW = new Date(2026, 11, 8, 9, 30).getTime(); // a Tuesday morning, so every run shows the same day
const bot = (id, name, figure, color, job, preview, ago, extra = {}) => ({
  id, name, figure, color, job, preview, harness: 'claude', model: 'claude-opus-5-6', effort: 'high', fast: false, primary: false, version: 1,
  unread: 0, lastMessageAt: NOW - ago * MIN, working: false, paused: false, takeover: false, task: null, ...extra,
});
const BOTS = [
  bot('romy', 'Romy', 'strobi', '#de3a8e', 'Plans your day', 'Three things. You are free from 3:30 pm.', 4, { primary: true }),
  bot('kai', 'Kai', 'nova', '#3378ec', 'Writes and reviews code', 'The first draft is online.', 1, { harness: 'codex', model: 'gpt-6', working: true, status: 'Running the tests' }),
  bot('lio', 'Lio', 'cubee', '#43a561', 'Research and summaries', 'Two new sources for you.', 120, { unread: 2 }),
  bot('mila', 'Mila', 'freddy', '#8152eb', 'Mail and travel', 'Best fit: TAP at 12:50.', 1440),
];
const MODELS = {
  claude: [{ id: 'claude-opus-5-6', label: 'Opus 5.6', efforts: ['low', 'medium', 'high'] }, { id: 'claude-sonnet-5-6', label: 'Sonnet 5.6', efforts: ['low', 'medium', 'high'] }],
  codex: [{ id: 'gpt-6', label: 'GPT-6', efforts: ['low', 'medium', 'high'] }],
};
const ask = text => ({ role: 'user', text });
const say = (text, card = null) => ({ role: 'bot', text, card });
const block = (type, data) => ({ kind: 'block', v: 1, rev: 1, type, ...data });
const photo = name => `attachment:${name}`;
const flight = (dep, arr, dur, price, no, extra = {}) => ({ airline: 'TAP Air Portugal', code: 'TAP', color: '#2e7d32', cls: 'Economy', dep, arr, dur, stops: 'Direct', price, date: 'Fri, 15 Jan', from: 'MUC · Munich', to: 'LIS · Lisbon', no, ...extra });
const BACK = { date: 'Fri, 22 Jan', from: 'LIS · Lisbon', to: 'MUC · Munich' };

/** One chat per picture: who answers and what is said. */
const CHATS = {
  approval: { bot: 'mila', chat: [
    ask('Answer Anna, move my dentist and clear out the old drafts.'),
    say('', { kind: 'batch', approvalId: 7, status: 'pending', expiresAt: NOW + 28 * MIN, questions: [], items: [
      { n: 1, reason: 'nachricht', text: 'Send your reply to anna@example.com', detail: 'Thursday at 7 pm is perfect. I will bring dessert.', why: '', rule: false, overwrite: false, status: 'pending' },
      { n: 2, reason: 'kalender', text: 'Move the dentist to Friday, 2 pm', detail: 'Dentist: Wed 14:00 to Fri 14:00', why: '', rule: false, overwrite: false, status: 'pending' },
      { n: 3, reason: 'loeschen', text: 'Delete 12 old mail drafts', detail: '12 drafts older than a year', why: '', rule: false, overwrite: false, status: 'pending' },
    ] }),
    ask('And get us two cinema tickets for Saturday.'),
    say('Buys 2 tickets for Saturday, 8:15 pm, for €27.80.', { kind: 'approval', reason: 'geld', status: 'pending', expiresAt: NOW + 28 * MIN }),
  ] },
  modes: { bot: 'kai', chat: [
    ask('Tidy up the project folder, please.'),
    say('I found build leftovers and two old logs. I will ask you before anything is deleted.'),
    ask('Good. Ask less for the small things.'),
    say('You choose that here, for each Orbi.'),
  ] },
  flights: { bot: 'mila', chat: [
    ask('Flights to Lisbon on 15 January, back on the 22nd'),
    say('Best fit: **TAP at 12:50**, direct, **€262** return. Nothing is booked yet.', block('flights', { pax: '1 adult', cls: 'Economy', total: '€262', legs: [
      { route: 'Munich → Lisbon', date: 'Fri, 15 Jan', rows: [flight('12:50', '15:20', '3h 30m', '€262', 'TP 553'), flight('06:05', '08:30', '3h 25m', '€274', 'TP 551'),
        flight('09:40', '13:05', '4h 25m', '€231', 'LH 1792', { airline: 'Lufthansa', code: 'LH', color: '#05164d', stops: '1 stop' })] },
      { route: 'Lisbon → Munich', date: 'Fri, 22 Jan', rows: [flight('12:25', '16:40', '3h 15m', '€262', 'TP 558', BACK), flight('17:30', '21:45', '3h 15m', '€262', 'TP 560', BACK)] },
    ] })),
  ] },
  places: { bot: 'mila', chat: [
    ask('Somewhere nice for dinner near the hotel?'),
    say('**Taberna Azul** is small and cosy. Book ahead, it fills up in the evening.', block('places', { items: [
      { name: 'Taberna Azul', image: photo('tapa2'), open: true, hours: 'until 11 pm', kind: 'Tapas', price: '€€', address: 'Rua Exemplo 22', rating: 4.8, table: true, lat: 38.7136, lon: -9.1255 },
      { name: 'Casa do Largo', image: photo('rest1'), open: true, hours: 'until 11:30 pm', kind: 'Restaurant', price: '€€', address: 'Largo Exemplo 3', rating: 4.6, table: true, lat: 38.7113, lon: -9.1290 },
      { name: 'Café Janela', image: photo('rest3'), open: false, hours: 'opens 8 am', kind: 'Café', price: '€', address: 'Rua Exemplo 41', rating: 4.5, table: false, lat: 38.7107, lon: -9.1330 },
    ] })),
    ask('A table for two at 8, please.'),
    say('I can ask them by mail. You see the message before it goes out.'),
  ] },
  shopping: { bot: 'romy', chat: [
    ask('Gift idea for my brother? He loves music. Under €80.'),
    say('These four fit. My pick: the **over-ear headphones**, 30 % off right now.', block('products', { items: [
      { id: 'a', name: 'Over-ear headphones', shop: 'Soundshop', color: '#3378ec', price: '€69.00', was: '€99.00', rating: 4.7, reviews: 312, image: photo('hp1'), note: 'Wireless, 30 h battery.' },
      { id: 'b', name: 'Studio headphones', shop: 'Audioworld', color: '#de3a8e', price: '€79.90', rating: 4.5, reviews: 96, image: photo('hp2'), note: 'Light and comfy.' },
      { id: 'c', name: 'Retro headphones', shop: 'Soundshop', color: '#3378ec', price: '€39.00', rating: 4.3, reviews: 540, image: photo('head2'), note: 'A classic, folds small.' },
      { id: 'd', name: 'Mini speaker', shop: 'Audioworld', color: '#de3a8e', price: '€34.99', rating: 4.4, reviews: 128, image: photo('spk3'), note: 'Fits in a pocket.' },
    ] })),
  ] },
  calendar: { bot: 'romy', chat: [
    ask('What is on tomorrow?'),
    say('Four things. You are free from 6 pm.', block('calendar', { day: 'Tomorrow, Wed 9 Dec', sub: '4 events', free: 'Free from 6 pm', items: [
      { from: '08:00', to: '09:30', title: 'Team meeting', where: 'Room 204', color: '#3378ec' },
      { from: '12:15', to: '13:00', title: 'Lunch with Jonas', where: 'Café Lumen', color: '#43a561' },
      { from: '14:00', to: '15:30', title: 'Dentist', where: 'Main Street 3', color: '#df6521' },
      { from: '17:00', to: '18:00', title: 'Running with Sam', where: 'City park', color: '#8152eb' },
    ] })),
  ] },
};
const GROUP = { id: 'launch', name: 'Website launch', members: ['romy', 'kai', 'lio'], instruction: null, lead: 'romy', waiting: [], harness: 'claude', model: 'claude-opus-5-6', effort: 'high', createdAt: NOW - 4000 * MIN, lastMessageAt: NOW - 2 * MIN, unread: 0 };
const GROUP_CHAT = [
  [null, 'Let\'s plan the launch of the new website. Who does what?', 24],
  ['romy', 'I\'ll keep the dates: rehearsal on Thursday, launch on Friday at 10:00.\n\n@Kai builds the page, @Lio collects examples.', 23],
  ['lio', 'Three examples worth a look:\n\n- one page, large pictures\n- one clear button at the top\n- opening hours without scrolling', 14, { reactions: [{ emoji: '🔥', count: 2, me: true }] }],
  ['kai', 'The first draft is online. Start it with `npm run dev`. I am running the tests now.', 3],
  [null, 'Looks great! Make the button a bit larger, please.', 2],
];

// ---------------------------------------------------------------- the page's requests
const json = value => ({ contentType: 'application/json', body: JSON.stringify(value) });
const file = (path, type) => ({ contentType: type || TYPES[extname(path)] || 'application/octet-stream', body: readFileSync(path) });

async function answer(url, demo) {
  if (!url.pathname.startsWith('/api/')) return file(ASSETS + (url.pathname === '/' ? 'index.html' : url.pathname.replace(/^\/assets\//, '')));
  const path = url.pathname.slice(5);
  if (path === 'state') return json({ me: { name: 'Alex' }, harnesses: ['claude', 'codex'], defaultHarness: 'claude', computer: 'local', browser: 'off', speech: true, tz: 'Europe/Berlin', bots: demo.bots || BOTS });
  if (path === 'groups') return json(demo.groups || []);
  if (path === 'settings') return json({ name: 'Alex', language: 'en', replyLength: 'medium', theme: 'light', accent: '#de3a8e', reduceMotion: 'on', sound: false, defaultHarness: null, notifications: { enabled: false }, pins: null, sidebar: { collapsed: false, width: 300, panelWidth: 340 }, setupDone: true, ...demo.settings });
  const messages = /^(?:bots|groups)\/([^/]+)\/messages$/.exec(path);
  if (messages) return json(url.searchParams.get('before') ? [] : demo.messages?.[messages[1]] || []);
  const models = /^harnesses\/([^/]+)\/models$/.exec(path);
  if (models) return json({ harness: models[1], fast: false, models: MODELS[models[1]] || [] });
  if (path === 'harnesses/auth') return json({ harnesses: [{ id: 'claude', state: 'ok' }, { id: 'codex', state: 'ok' }] });
  if (/^plugins\/[^/]+$/.test(path)) return json({ slug: 'gmail', name: 'Gmail' });
  if (path.startsWith('plugins')) return json({ plugins: [{ name: 'Gmail', slug: 'gmail' }] });
  if (path.startsWith('attachments/')) return file(`${PHOTOS}${decodeURIComponent(path.split('/')[1])}.jpg`, 'image/jpeg');
  if (path === 'map') {
    if (process.env.ORBITBOT_URL) {
      // A server wants its login key (ADR 35): ORBITBOT_KEY is the content of its login.key.
      const map = await fetch(new URL(url.pathname + url.search, process.env.ORBITBOT_URL), { headers: { cookie: `orbitbot_login=${process.env.ORBITBOT_KEY || ''}` } });
      if (map.ok) return { contentType: map.headers.get('content-type'), body: Buffer.from(await map.arrayBuffer()) };
      console.warn('The map could not be drawn, status', map.status);
    }
    return { contentType: 'image/svg+xml', body: `<svg xmlns="http://www.w3.org/2000/svg" width="${Number(url.searchParams.get('w')) || 560}" height="${Number(url.searchParams.get('h')) || 360}"><defs><pattern id="p" width="260" height="260" patternUnits="userSpaceOnUse"><rect width="260" height="260" fill="#f6f4ef"/><rect x="90" y="110" width="70" height="70" fill="#d3ebc4"/><path d="M0 90h260M0 200h260M70 0v260M180 0v260" stroke="#fff" stroke-width="9"/></pattern></defs><rect width="100%" height="100%" fill="url(#p)"/></svg>` };
  }
  return json([]);
}

const browser = await chromium.launch();
/** A page of the app that sees only the demo data. Requests to any other address are cut off. */
async function open(demo, { width, height, scale = 2, css = '', hash = '' }) {
  const context = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, locale: 'en-US', colorScheme: 'light', timezoneId: 'Europe/Berlin' });
  await context.clock.setFixedTime(NOW);
  await context.route('**/*', async route => {
    const url = new URL(route.request().url());
    if (url.origin !== ORIGIN) return url.protocol === 'data:' || url.protocol === 'blob:' ? route.continue() : route.abort();
    try { await route.fulfill(await answer(url, demo)); } catch { await route.fulfill({ status: 404, body: '' }); }
  });
  await context.addInitScript(text => {
    try { localStorage.setItem('orbit.lang', 'en'); } catch { /* the first, blank page has no storage */ }
    // The live updates stay open and silent: an answer from route.fulfill would end, and the page would say "Connecting".
    window.EventSource = class extends EventTarget { constructor() { super(); setTimeout(() => this.onopen?.(new Event('open'))); } close() {} };
    addEventListener('DOMContentLoaded', () => { const style = document.createElement('style'); style.textContent = text; document.head.append(style); });
  }, css);
  const page = await context.newPage();
  await page.goto(`${ORIGIN}/${hash}`);
  return page;
}
const settle = async (page, ms = 2500) => {
  await page.waitForTimeout(ms);
  // A lazy picture out of view never loads, and decoding it would wait for ever.
  await page.evaluate(() => Promise.all([...document.images].map(image => { image.loading = 'eager'; return image.decode().catch(() => {}); })));
};

// ---------------------------------------------------------------- the pictures
/** The preview GitHub shows for a shared link: the first-run stage with its Orbis, the app icon and the name in the middle. */
async function social() {
  const crop = { x: 160, y: 170, width: 1120, height: 560 };
  const page = await open({ settings: { setupDone: false, reduceMotion: null } }, { width: 1440, height: 900, scale: 2560 / crop.width, css: `
    .window-bar,.ob-title,.ob-sub,.ob-go{visibility:hidden!important}
    .readme-hero{position:fixed;inset:0;display:grid;place-content:center;justify-items:center;text-align:center;pointer-events:none;z-index:99999;font-family:var(--font-ui,Inter),system-ui,sans-serif;color:#0f121a}
    .readme-hero img{width:112px;height:112px;border-radius:26px;box-shadow:0 8px 28px rgba(15,18,26,.12)}
    .readme-hero h1{margin:22px 0 0;font-size:44px;font-weight:600;letter-spacing:-.02em;line-height:1.05}
    .readme-hero p{margin:10px 0 0;font-size:17px;color:rgba(15,18,26,.55)}` });
  await page.locator('.ob-title').waitFor({ state: 'attached' });
  await page.evaluate(src => {
    const box = document.createElement('div');
    box.className = 'readme-hero';
    box.innerHTML = `<img src="${src}" alt=""><h1>OrbitBot</h1><p>A self-hosted team of AI assistants.</p>`;
    document.body.append(box);
  }, `data:image/png;base64,${readFileSync(ICON).toString('base64')}`);
  await settle(page, 6000);
  await page.screenshot({ path: `${OUT}social.png`, clip: crop });
  await page.context().close();
}

/** The whole window: the team at the side, three Orbis and the user in one group. */
async function team(theme) {
  const messages = GROUP_CHAT.map(([sender, text, ago, extra], i) => ({ id: i + 1, groupId: 'launch', sender, text, replyTo: null, reactions: [], attachments: [], at: NOW - ago * MIN, ...extra }));
  const page = await open({ groups: [GROUP], messages: { launch: messages }, settings: { theme } }, { width: 1280, height: 800, hash: '#group=launch' });
  await settle(page);
  await page.screenshot({ path: `${OUT}team${theme === 'dark' ? '-dark' : ''}.png` });
  await page.context().close();
}

const messagesOf = name => {
  const { bot: id, chat: rows } = CHATS[name];
  return rows.map((row, i) => ({ id: 1000 + i, botId: id, error: false, fromBot: null, replyTo: null, reactions: [], attachments: [], status: 'done', at: NOW - (rows.length - i) * MIN, ...row }));
};
const openChat = (name, size, css) => {
  const id = CHATS[name].bot;
  return open({ bots: BOTS.filter(b => b.id === id).map(b => ({ ...b, working: false, status: null })), messages: { [id]: messagesOf(name) }, settings: { approvalMode: 'auto', sidebar: { collapsed: true, width: 336, panelWidth: 340 } } },
    { ...size, hash: `#bot=${id}`, css: `.window-bar,.chat-top,#chatFeed .chat-time{visibility:hidden!important}#chatFeed .chat-time{height:0!important;margin:0!important}${css}` });
};

/** One short chat from its first to its last message: no sidebar, no header, no message box. Returns its height;
 * given a larger one, the chat stands in the middle of it. */
async function chat(name, height) {
  const page = await openChat(name, { width: 960, height: 1600 }, '#chatComposer,.composer{visibility:hidden!important}');
  await settle(page);
  const box = await page.evaluate(() => {
    const rows = [...document.querySelectorAll('#chatColumn > :not(.chat-time)')].map(el => el.getBoundingClientRect()).filter(r => r.height > 0);
    const column = document.getElementById('chatColumn').getBoundingClientRect();
    const top = Math.min(...rows.map(r => r.top)), bottom = Math.max(...rows.map(r => r.bottom));
    return { x: column.left - 24, y: top, width: column.width + 48, height: bottom - top + 48 };
  });
  if (height) await page.screenshot({ path: `${OUT}${name}.png`, clip: { ...box, y: Math.max(0, box.y - 24 - (height - box.height) / 2), height } });
  await page.context().close();
  return box.height;
}
/** The message box with its plus menu open and the three approval modes beside it, as high as its neighbour. */
async function modes(height) {
  const page = await openChat('modes', { width: 960, height: Math.round(height) }, '');
  await settle(page);
  await page.locator('#chatAttach').click();
  await page.locator('.context-menu__popover [data-key="approvals"]').hover();
  await page.locator('.context-menu__popover--sub').waitFor();
  await settle(page, 1000);
  const column = await page.locator('#chatColumn').boundingBox();
  await page.screenshot({ path: `${OUT}modes.png`, clip: { x: column.x - 24, y: 0, width: column.width + 48, height } });
  await page.context().close();
}
/** Two pictures stand side by side in the README, so both get the height of the taller one. */
const pair = (...names) => async () => {
  const heights = [];
  for (const name of names) heights.push(await chat(name));
  for (const name of names) await chat(name, Math.max(...heights));
};

const JOBS = [[['social'], social], [['team'], () => team('light').then(() => team('dark'))], [['flights', 'places'], pair('flights', 'places')],
  [['approval', 'modes'], () => chat('approval').then(height => chat('approval', height).then(() => modes(height)))],
  [['shopping', 'calendar'], pair('shopping', 'calendar')]];
const wanted = process.argv.slice(2);
mkdirSync(OUT, { recursive: true });
for (const [names, job] of JOBS) if (!wanted.length || names.some(name => wanted.includes(name))) { await job(); console.log('ok', names.join(', ')); }
await browser.close();
