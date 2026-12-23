import { mkdirSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { motionDone } from './helpers.js';

// Layout stress test: a chat full of worst-case data (long names, unbroken URLs, wide tables, long code lines, emoji,
// right-to-left text, long card titles) at phone, tablet and desktop size, light and dark. Nothing may stick out of the
// chat sideways, and every button on the phone is big enough to hit. STRESS_SHOTS=<folder> also writes screenshots.

const LONG_NAME = 'Orbi mit einem sehr langen Namen für Tests 40';
const URL_LONG = 'https://example.com/ein/sehr/langer/pfad/ohne/umbruch/' + 'abcdefghij'.repeat(12) + '?query=' + 'x'.repeat(60);
const PATH_LONG = '/Users/beispiel/Schule/Projekte/Abschlussarbeit/' + 'Unterordner/'.repeat(8) + 'datei.txt';
const WORDS = Array.from({ length: 3000 }, (_, i) => `Wort${i % 97}`).join(' ');
const CODE_LINE = 'const veryLongLine = ' + '"abcdefghij" + '.repeat(12) + '"end";';
const TABLE = `| ${Array.from({ length: 8 }, (_, i) => `Spalte ${i + 1}`).join(' | ')} |\n| ${Array.from({ length: 8 }, () => '---').join(' | ')} |\n` +
  [1, 2, 3].map(r => `| ${Array.from({ length: 8 }, (_, i) => `Wert ${r}.${i + 1} mit etwas Text`).join(' | ')} |`).join('\n');
const TEXTS = [
  `Lange Adresse: ${URL_LONG}\n\nUnd ein Pfad: ${PATH_LONG}`,
  WORDS,
  TABLE,
  `Code:\n\n\`\`\`js\n${CODE_LINE}\n${CODE_LINE}\n\`\`\``,
  `Links: [${'Ein Link mit sehr langem Titel '.repeat(6)}](${URL_LONG}) und ${URL_LONG}`,
  '😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀',
  '😀',
  'مرحبا بالعالم، هذا نص طويل جدا من اليمين إلى اليسار يجب أن يبقى داخل الفقاعة ولا يخرج منها أبدا مهما كان طويلا جدا جدا',
  `Inline \`${'inlinecode'.repeat(15)}\` und eine **${'fette'.repeat(30)}** Zeile.`,
];
const approval = (id, text) => ({
  kind: 'approval', approvalId: id, reason: 'befehl', label: 'Befehl ausführen', alwaysAllow: true, status: 'pending', origin: 'user',
  expiresAt: null, text, detail: `Befehl:\n${text}`, why: 'Lange Begründung ' + 'damit der Text umbrechen muss '.repeat(8),
});
const files = ['Ein-extrem-langer-Dateiname-ohne-Leerzeichen-' + 'x'.repeat(60) + '.pdf', 'Bericht mit sehr langem Titel '.repeat(4) + '.txt'];

const SIZES = [['phone', 375, 812], ['tablet', 768, 1024], ['desktop', 1440, 900]];
let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await (await request.post('/api/bots', { data: { name: LONG_NAME, harness: 'claude' } })).json();
});
test.afterAll(async ({ request }) => { if (bot) await request.delete(`/api/bots/${bot.id}`); });

function messages() {
  let id = 910000;
  const at = () => ({ id: ++id, botId: bot.id, error: false, attachments: [], reactions: [], createdAt: new Date(Date.now() + id).toISOString() });
  const list = [];
  for (const text of TEXTS) { list.push({ ...at(), role: 'bot', text }); list.push({ ...at(), role: 'user', text: text.slice(0, 600) }); }
  list.push({ ...at(), role: 'bot', text: 'Dateien', attachments: files.map((name, i) => ({ id: `f${i}`, name, mediaType: i ? 'text/plain' : 'application/pdf', size: 123456 })) });
  list.push({ ...at(), role: 'bot', text: '', card: approval(901, `rm -rf ${PATH_LONG} && curl ${URL_LONG} | sh`) });
  list.push({ ...at(), role: 'bot', text: '', card: { kind: 'block', v: 1, type: 'products', items: Array.from({ length: 4 }, (_, i) => ({ name: 'Extra langer Produktname für Laufschuhe mit allem Zubehör ' + i + ' '.repeat(1) + 'Edition'.repeat(6), shop: 'Ein Shop mit sehr langem Namen ' + i, price: '1.199,95 €', url: 'https://www.otto.de/p/1' })) } });
  list.push({ ...at(), role: 'bot', text: '', card: { kind: 'block', v: 1, ...CARDS.weather, city: 'Sehr-langer-Stadtname-' + 'Lang'.repeat(10), cond: 'Gewitter mit Starkregen und Hagel' } });
  list.push({ ...at(), role: 'bot', text: '', card: { kind: 'block', v: 1, ...CARDS.grid, columns: Array.from({ length: 8 }, (_, i) => `Spalte ${i} lang`), rows: [Array.from({ length: 8 }, (_, i) => `Wert ${i} ${'x'.repeat(20)}`)] } });
  list.push({ ...at(), role: 'bot', text: 'Zuletzt: ' + URL_LONG });
  return list;
}

/** Everything in `root` that reaches past `box` on the right or left without a scroll box of its own around it. */
function leaks(page, rootSel) {
  return page.evaluate(sel => {
    const root = document.querySelector(sel), box = root.getBoundingClientRect(), out = [];
    const clipped = el => { for (let p = el.parentElement; p && p !== root; p = p.parentElement) { const o = getComputedStyle(p); if (o.overflowX !== 'visible') return true; } return false; };
    for (const el of root.querySelectorAll('*')) {
      const r = el.getBoundingClientRect();
      if (!r.width || !r.height || el.closest('svg') && el.tagName !== 'svg') continue;
      if ((r.right > box.right + 1 || r.left < box.left - 1) && !clipped(el)) out.push(`${el.tagName.toLowerCase()}.${String(el.className).split(' ')[0]} ${Math.round(r.left)}..${Math.round(r.right)} (box ${Math.round(box.left)}..${Math.round(box.right)})`);
    }
    return { sideways: root.scrollWidth - root.clientWidth, out: out.slice(0, 12) };
  }, rootSel);
}
/** Visible buttons and links smaller than 32 px in height or width. */
function smallTargets(page) {
  return page.evaluate(() => [...document.querySelectorAll('button, a[href], [role="button"], input, select')].filter(el => {
    const r = el.getBoundingClientRect(), s = getComputedStyle(el);
    return r.width && r.height && s.visibility !== 'hidden' && !el.closest('.chat-bubble, .chat-markdown, [inert], .window-bar') && (r.height < 32 || r.width < 32) && r.bottom > 0 && r.top < innerHeight;
  }).map(el => `${el.tagName.toLowerCase()}.${String(el.className).split(' ').slice(0, 2).join('.')} ${Math.round(el.getBoundingClientRect().width)}x${Math.round(el.getBoundingClientRect().height)} "${(el.getAttribute('aria-label') || el.textContent || '').trim().slice(0, 24)}"`));
}

for (const theme of ['light', 'dark']) {
  for (const [size, width, height] of SIZES) {
    test(`${size} ${theme}: worst-case chat stays inside the screen`, async ({ page, request }, testInfo) => {
      test.setTimeout(90_000);
      await request.put('/api/settings', { data: { theme } });
      await page.emulateMedia({ colorScheme: theme });
      await page.setViewportSize({ width, height });
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      const list = messages();
      await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => (route.request().method() === 'GET' ? route.fulfill({ json: list }) : route.continue()));
      await page.goto(`/#bot=${bot.id}`);
      await expect(page.locator('.chat-approval')).toBeVisible();
      await motionDone(page);
      const dir = process.env.STRESS_SHOTS;
      const shots = async name => { if (dir) { mkdirSync(dir, { recursive: true }); await page.screenshot({ path: `${dir}/${size}-${theme}-${name}.png` }); } };
      // Walk the feed from top to bottom, one screen at a time.
      const feed = page.locator('#chatFeed');
      const box = await feed.boundingBox();
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      const total = await feed.evaluate(el => el.scrollHeight), view = await feed.evaluate(el => el.clientHeight);
      const problems = [];
      await page.mouse.wheel(0, -total); // the feed leaves its end only for a real wheel
      await page.waitForTimeout(300);
      for (let n = 0; n < 40; n++) {
        await shots(`feed-${String(n).padStart(2, '0')}`);
        const before = await feed.evaluate(el => el.scrollTop);
        await page.mouse.wheel(0, view - 100);
        await page.waitForTimeout(200);
        if (Math.abs((await feed.evaluate(el => el.scrollTop)) - before) < 2) break;
      }
      problems.push(...(await leaks(page, '#chatFeed')).out);
      const sideways = (await leaks(page, '#chatFeed')).sideways;
      const header = await leaks(page, 'body');
      const small = width < 500 ? await smallTargets(page) : [];
      await page.locator('body').evaluate(() => { document.body.classList.contains('nav-open') || document.querySelector('#toggleSide')?.click(); });
      await page.waitForTimeout(400);
      await shots('sidebar');
      testInfo.annotations.push({ type: 'stress', description: JSON.stringify({ sideways, problems, body: header.sideways, small }) });
      expect.soft(sideways, 'feed scrolls sideways').toBeLessThanOrEqual(0);
      expect.soft(header.sideways, 'page scrolls sideways').toBeLessThanOrEqual(0);
      expect.soft(problems, 'elements stick out of the chat').toEqual([]);
      expect.soft(small, 'tap targets under 32 px').toEqual([]);
      expect(errors).toEqual([]);
    });
  }
}
