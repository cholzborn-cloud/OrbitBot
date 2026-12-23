import { expect, test } from '@playwright/test';

// The text building blocks of an Orbi answer: headings, inline styles, inline
// code, links with the site's icon, quote, lists, task list, table and code blocks without a header whose copy button shows on hover.
// With UI_SHOTS set the spec saves a screenshot of each state in light and dark.
const SHOTS = process.env.UI_SHOTS;

const SHOWCASE = [
  '## 1. Text-Bausteine',
  '',
  'Eine Überschrift steht ganz oben. Dazu gibt\'s **fett**, *kursiv*, ~~durchgestrichen~~, `Code im Satz` und einen [Link zu OrbitBot auf GitHub](https://github.com/example/orbitbot). Ohne bekanntes Zeichen: https://orbitbot.invalid/seite',
  '',
  '> Ein Zitatblock, zum Beispiel aus Musters Mail: „Bitte vergiss nicht, den Gesamtbetrag von 123,45 € vor dem neuen Fälligkeitsdatum zu bezahlen.“',
  '',
  '- Liste mit Punkten',
  '- Musterhost: Server bleibt',
  '  - eingerückter Unterpunkt',
  '',
  '1. Nummerierte Liste',
  '2. Zweiter Schritt',
  '',
  '- [x] Geo-Einträge aus moodle geholt',
  '- [ ] Muster-Rechnung bezahlen',
].join('\n');
const TABLE = '| Abo | Status | Ende |\n| --- | --- | --- |\n| Musterhost E-Mail | gekündigt | 31.12.2026 |\n| Musterhost Server | läuft weiter | verlängert sich |\n| Domain example.org | läuft weiter | verlängert sich |';
const CODE = 'Ein Codeblock mit Farben (Beispiel):\n\n```rust\nfn main() {\n    println!("Hallo Orbi!");\n}\n```\n\nDas Prüf-Kommando von OrbitBot:\n\n```sh\nnpm run check\n```';
const LONG = `Eine lange Zeile:\n\n\`\`\`js\nconst url = "${'https://example.org/'.repeat(12)}";\n\`\`\``;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => bot.name === 'Toni')) await request.post('/api/bots', { data: { name: 'Toni', figure: 'strobi' } });
});

async function open(page) {
  const bots = await (await page.request.get('/api/bots')).json();
  const me = bots.find(bot => bot.name === 'Toni');
  const now = Date.now(), at = n => now - n * 60000;
  const row = (id, minutes, extra) => ({ id, botId: me.id, at: at(minutes), status: 'done', role: 'bot', msgKind: 'final', ...extra });
  const messages = [
    { id: 1, botId: me.id, at: at(9), status: 'done', role: 'user', text: 'Zeig mal alle Chat-Bausteine.' },
    row(2, 8, { text: SHOWCASE }),
    row(3, 7, { text: TABLE }),
    row(4, 6, { text: CODE }),
    row(5, 5, { text: LONG }),
  ];
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto(`/#bot=${me.id}`);
  await expect(page.locator('#chatColumn .code-block')).toHaveCount(3);
  await page.waitForLoadState('networkidle'); // the first paint is replaced once the chat has loaded
}
const shoot = async (page, name, theme) => { if (SHOTS) { await page.waitForTimeout(450); await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` }); } };

for (const theme of ['light', 'dark']) {
  test.describe(theme, () => {
    test.beforeEach(async ({ request, page }) => { await request.put('/api/settings', { data: { theme } }); await page.emulateMedia({ colorScheme: theme }); });
    test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'dark' } }); });

    test(`code block: no header, the copy button shows on hover and copies (${theme})`, async ({ page, context, browserName }) => {
      // WebKit knows no clipboard permissions and cannot read the clipboard back: there `data-copied` (set only after a
      // successful write) is the proof.
      const readBack = browserName === 'chromium';
      if (readBack) await context.grantPermissions(['clipboard-read', 'clipboard-write']);
      await open(page);
      const blocks = page.locator('#chatColumn .code-block');
      await blocks.first().scrollIntoViewIfNeeded();
      await blocks.first().hover();
      await shoot(page, 'chat-code-hover', theme);
      await expect(blocks).toHaveCount(3);
      await expect(page.locator('#chatColumn .code-block__header')).toHaveCount(0);
      await expect(page.locator('#chatColumn [data-slot="code-block-language"]')).toHaveCount(0);
      const button = blocks.first().locator('.code-block__copy-button');
      const opacity = () => button.evaluate(el => Number(getComputedStyle(el).opacity));
      await page.mouse.move(0, 0);
      await expect.poll(opacity).toBe(0);
      await blocks.first().hover();
      await expect.poll(opacity).toBe(1);
      // the button sits in the top right corner of the block
      const [box, btn] = await Promise.all([blocks.first().boundingBox(), button.boundingBox()]);
      expect(box.x + box.width - (btn.x + btn.width)).toBeLessThan(10);
      expect(btn.y - box.y).toBeLessThan(10);
      await button.click();
      await expect(button).toHaveAttribute('data-copied', 'true');
      if (readBack) expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('fn main() {\n    println!("Hallo Orbi!");\n}');
      // a one-line command is the same block, with the same button
      await expect(blocks.nth(1).locator('.code-block__copy-button')).toHaveCount(1);
      // keyboard: the button shows while it has focus
      await page.mouse.move(0, 0);
      await blocks.nth(1).locator('.code-block__copy-button').focus();
      await expect.poll(() => blocks.nth(1).locator('.code-block__copy-button').evaluate(el => Number(getComputedStyle(el).opacity))).toBe(1);
      // syntax colours: keyword, function and string differ
      const colour = selector => blocks.first().locator(selector).first().evaluate(el => getComputedStyle(el).color);
      const [k, f, s] = await Promise.all([colour('.tok-k'), colour('.tok-f'), colour('.tok-s')]);
      expect(new Set([k, f, s]).size).toBe(3);
    });

    test(`code block with a long line: the wrap toggle floats beside the copy button on the block's surface and wraps (${theme})`, async ({ page }) => {
      await open(page);
      const block = page.locator('#chatColumn .code-block').nth(2);
      await block.scrollIntoViewIfNeeded();
      await block.hover();
      const wrap = block.locator('.code-block__tools--floating > .code-block__wrap-button');
      await expect(wrap).toBeVisible();
      const surface = await block.evaluate(el => getComputedStyle(el).backgroundColor);
      expect(await wrap.evaluate(el => getComputedStyle(el).backgroundColor)).toBe(surface);
      expect(await block.locator('.code-block__copy-button').evaluate(el => getComputedStyle(el).backgroundColor)).toBe(surface);
      const width = await block.evaluate(el => el.querySelector('pre').scrollWidth);
      await wrap.click();
      await expect(wrap).toHaveAttribute('aria-pressed', 'true');
      await expect(block).toHaveAttribute('data-wrap', 'true');
      expect(await block.evaluate(el => el.querySelector('pre').scrollWidth)).toBeLessThan(width);
      await shoot(page, 'chat-code-wrap', theme);
    });

    test(`text blocks: heading bigger, link with site icon, quote bar, lists, task boxes in the Orbi colour (${theme})`, async ({ page }) => {
      await open(page);
      const md = page.locator('#chatColumn .chat-bubble.bot .markdown').nth(0);
      await md.scrollIntoViewIfNeeded();
      await shoot(page, 'chat-text-blocks', theme);
      const size = locator => locator.evaluate(el => parseFloat(getComputedStyle(el).fontSize));
      expect(await size(md.locator('h2'))).toBeGreaterThan(await size(md.locator('p').first()));
      const link = md.locator('a.markdown__link').first();
      await expect(link).toHaveText('Link zu OrbitBot auf GitHub');
      await expect(link.locator('[data-slot="markdown-link-icon"]')).toHaveCount(1);
      const textColour = await md.locator('p').first().evaluate(el => getComputedStyle(el).color);
      expect(await link.evaluate(el => getComputedStyle(el).textDecorationLine)).toBe('underline');
      // The link has the text colour; the icon and the underline mark it
      expect(await link.evaluate(el => getComputedStyle(el).color)).toBe(textColour);
      // a site the server keeps no favicon for: the server is not sent to it (?cached=1), the picture removes itself, the globe shows
      const unknown = md.locator('a.markdown__link').nth(1);
      await expect(unknown).toHaveText('Orbitbot');
      await expect(unknown.locator('[data-slot="markdown-link-icon"] img')).toHaveCount(0);
      await expect(unknown.locator('[data-slot="markdown-link-icon"] > svg')).toBeVisible();
      // *kursiv* slants
      expect(await md.locator('em').first().evaluate(el => getComputedStyle(el).fontSynthesisStyle)).toBe('auto');
      const code = md.locator('.markdown__inline-code').first();
      expect(await code.evaluate(el => getComputedStyle(el).fontFamily)).toMatch(/mono/i);
      const quote = md.locator('blockquote');
      expect(await quote.evaluate(el => getComputedStyle(el).borderInlineStartWidth)).toBe('2px');
      expect(await quote.evaluate(el => getComputedStyle(el).color)).toBe(textColour);
      expect(await md.locator('ul ul').evaluate(el => getComputedStyle(el).listStyleType)).toBe('circle');
      const box = md.locator('.task-list-item > input:checked');
      const accent = await box.evaluate(el => getComputedStyle(el).backgroundColor);
      // the checked box is filled in the Orbi's own colour (the colour of its name in a mention and of its links)
      const orbi = await md.evaluate(el => { const probe = document.createElement('span'); probe.style.color = 'var(--link-accent)'; el.append(probe); const c = getComputedStyle(probe).color; probe.remove(); return c; });
      expect(accent).toBe(orbi);
    });

    test(`table: own soft box, bold header, lines between rows only (${theme})`, async ({ page }) => {
      await open(page);
      const table = page.locator('#chatColumn [data-slot="markdown-table"]');
      await expect(table).toBeVisible();
      await table.scrollIntoViewIfNeeded();
      await shoot(page, 'chat-table', theme);
      expect(await page.locator('#chatColumn th').first().evaluate(el => Number(getComputedStyle(el).fontWeight))).toBeGreaterThanOrEqual(600);
      expect(await page.locator('#chatColumn td').first().evaluate(el => getComputedStyle(el).borderLeftWidth)).toBe('0px');
      // a message that is only a table is one box: no second tint inside the bubble, and the bubble takes its full width
      expect(await table.evaluate(el => getComputedStyle(el).backgroundColor)).toBe('rgba(0, 0, 0, 0)');
      const bubble = table.locator('xpath=ancestor::*[contains(concat(" ", @class, " "), " chat-bubble ")][1]');
      expect((await bubble.boundingBox()).width).toBeGreaterThanOrEqual(560);
    });
  });
}
