import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

// The measures of the chat bubbles and of what belongs to them (maintainer's reference): 560 px at most, 8/14 px inside
// including the line, 22 px lines, 10 px between paragraphs, 4 px and tight corners between boxes of one side, a picture
// with a fixed height, a full-window preview.
let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'dark' } });
  bot = (await (await request.get('/api/bots')).json())[0];
});

async function open(page, messages) {
  await page.addInitScript(() => { window.EventSource = class { close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => (route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue()));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn .chat-bubble').first()).toBeVisible();
}
const row = (id, extra) => ({ id, botId: bot.id, at: Date.now() - (60 - id) * 1000, status: 'done', role: 'bot', msgKind: 'final', ...extra });
const styles = locator => locator.evaluate(element => {
  const s = getComputedStyle(element);
  return { padding: [s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft].join(' '), border: s.borderTopWidth, font: `${s.fontSize}/${s.lineHeight}`, spacing: s.letterSpacing,
    corners: [s.borderTopLeftRadius, s.borderTopRightRadius, s.borderBottomRightRadius, s.borderBottomLeftRadius].join(' ') };
});

test('bubbles hold together with tight corners, a document stands on its own', async ({ page, request }) => {
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=plan.pdf`, { data: readFileSync(new URL('../fixtures/media/bericht.pdf', import.meta.url)), headers: { 'Content-Type': 'application/pdf' } });
  const file = await upload.json();
  const long = 'Ein Satz, der die Blase bis an ihre größte Breite füllt. '.repeat(6);
  await open(page, [row(1, { text: long }), row(2, { text: 'Erstens.\n\nZweitens.', attachments: [file] }), row(3, { role: 'user', text: 'Danke.' }), row(4, { role: 'user', text: 'Bis morgen.' })]);

  const bot1 = page.locator('.chat-bubble.bot').nth(0), bot2 = page.locator('.chat-bubble.bot').nth(1), card = page.locator('a.chat-doc');
  expect((await bot1.boundingBox()).width).toBe(560);
  expect(await styles(bot1)).toEqual({ padding: '7px 13px 7px 13px', border: '1px', font: '15px/22px', spacing: 'normal', corners: '19px 19px 19px 4px' });
  expect((await styles(bot2)).corners).toBe('4px 19px 19px 19px');
  expect((await styles(card)).corners, 'a document stands on its own').toBe('19px 19px 19px 19px');
  // Two paragraphs: 2 × 22 px lines, 10 px between them, 8 px above and below.
  expect((await bot2.boundingBox()).height).toBe(2 * 22 + 10 + 16);
  const top = await bot1.boundingBox(), next = await bot2.boundingBox();
  expect(next.y - top.y - top.height).toBeCloseTo(4, 1);
  const file1 = await card.boundingBox();
  expect(file1.y - next.y - next.height).toBeCloseTo(8, 1);
  const users = page.locator('.chat-bubble.user');
  expect((await styles(users.nth(0))).corners).toBe('19px 19px 4px 19px');
  expect((await styles(users.nth(1))).corners).toBe('19px 4px 19px 19px');
});

test('a picture has a fixed height and no frame, a gone file says so in its place', async ({ page, request }) => {
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=bild.png`, { data: readFileSync(new URL('../fixtures/media/bild.png', import.meta.url)), headers: { 'Content-Type': 'image/png' } });
  const file = await upload.json();
  await open(page, [row(1, { text: 'Bilder.', attachments: [file, { ...file, id: 'weg', name: 'weg.png' }] })]);
  const picture = page.locator('.chat-media').first();
  await expect.poll(async () => (await picture.boundingBox()).height).toBe(192);
  expect((await picture.boundingBox()).width).toBeLessThanOrEqual(341);
  expect(await picture.evaluate(element => getComputedStyle(element).borderTopWidth)).toBe('0px');
  const gone = page.locator('.chat-media[data-missing]');
  await expect(gone).toContainText('Datei nicht geladen');
  expect((await gone.boundingBox()).height).toBe(192);
  // The preview fills the window.
  await picture.click();
  const view = page.viewportSize();
  await expect.poll(async () => { const box = await page.locator('.fp-dialog').boundingBox(); return [box.width, box.height]; }).toEqual([view.width, view.height]);
  await expect(page.getByRole('link', { name: 'Herunterladen' })).toBeVisible();
});

test('a small picture keeps its real size in a place that is there before it loads', async ({ page, request }) => {
  await page.goto('/');
  const small = await page.evaluate(() => { const canvas = Object.assign(document.createElement('canvas'), { width: 40, height: 30 }); canvas.getContext('2d').fillRect(0, 0, 40, 30); return canvas.toDataURL().split(',')[1]; });
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=klein.png`, { data: Buffer.from(small, 'base64'), headers: { 'Content-Type': 'image/png' } });
  const file = await upload.json();
  await page.goto('about:blank'); // else only the hash changes and the page keeps the messages it has
  let release;
  const held = new Promise(resolve => { release = resolve; });
  await page.route(`**/api/attachments/${file.id}`, async route => { await held; await route.continue(); });
  await open(page, [row(1, { text: 'Klein.', attachments: [file] }), row(2, { text: 'Darunter.' })]);
  const picture = page.locator('.chat-media'), below = page.locator('.chat-bubble', { hasText: 'Darunter.' });
  expect((await picture.boundingBox()).height).toBe(192);
  const before = (await below.boundingBox()).y;
  release();
  await expect(picture).toHaveAttribute('data-small', '');
  await expect(picture.locator('img')).toHaveCSS('object-fit', 'none');
  expect((await picture.boundingBox()).height).toBe(192);
  expect((await below.boundingBox()).y).toBe(before);
});

for (const theme of ['light', 'dark']) test(`${theme}: the name at the foot gets no surface, only greyer words`, async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme, name: 'Charlotte', sidebar: { width: 335, collapsed: false } } });
  await page.goto('/');
  const button = page.locator('#sbProfile');
  const look = () => button.evaluate(element => { const s = getComputedStyle(element); return { background: s.backgroundColor, shadow: s.boxShadow, color: s.color }; });
  await expect(button).toBeVisible();
  const rest = await look();
  expect(rest.background).toBe('rgba(0, 0, 0, 0)');
  expect(rest.shadow).toBe('none');
  // The colour fades: compare with the finished value of the token, not with a frame in between.
  const grey = await button.evaluate(element => { const probe = element.appendChild(document.createElement('i')); probe.style.color = 'var(--text-sekundaer)'; const color = getComputedStyle(probe).color; probe.remove(); return color; });
  expect(grey).not.toBe(rest.color);
  await button.hover();
  await expect.poll(look).toEqual({ background: 'rgba(0, 0, 0, 0)', shadow: 'none', color: grey });
  await button.click();
  await page.mouse.move(700, 300);
  await expect(button).toHaveAttribute('aria-expanded', 'true');
  await expect.poll(async () => (await look()).color).toBe(grey);
});
