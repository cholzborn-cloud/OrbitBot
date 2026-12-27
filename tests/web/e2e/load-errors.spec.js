import { expect, test } from '@playwright/test';

// One look for "still loading" and "did not load" (loadingLine and errorBand in core/ui.js), always with a way out, and red words
// that can be read in both themes (RED WORDS in core/tokens.css). The APIs that fail are mocked.
let me, nova;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  for (const name of ['Orbi', 'Nova']) {
    const bots = await (await request.get('/api/bots')).json();
    if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
  }
  const bots = await (await request.get('/api/bots')).json();
  nova = bots.find(bot => bot.name === 'Nova');
  me = bots.find(bot => bot.id !== nova.id);
});

const hand = { id: 1, rootId: 1, say: 'kurz fragen', brief: 'Wie viel Geld ist übrig?', reply: 'Es sind 412 Euro.', state: 'replied', reason: null, createdAt: Date.now() - 1200000, finishedAt: Date.now() - 1100000, notes: [], files: [], approval: null };

test('pair page: it says that it loads, offers a retry, and a refresh that fails leaves the messages', async ({ page }) => {
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  let mode = 'hold', release;
  const held = new Promise(resolve => { release = resolve; });
  let calls = 0;
  await page.route(url => url.pathname.startsWith('/api/pairs/'), async route => {
    calls++;
    if (mode === 'hold') await held;
    return mode === 'ok' ? route.fulfill({ json: { a: me.id, b: nova.id, handoffs: [{ ...hand, fromBot: me.id, toBot: nova.id }] } })
      : route.fulfill({ status: 500, json: { error: 'boom', code: 'internal' } });
  });
  await page.goto('/');
  await expect(page.locator('#sidebar')).toContainText('Nova');
  await page.evaluate(hash => { location.hash = hash; }, `#pair=${encodeURIComponent(me.id)},${encodeURIComponent(nova.id)}`);
  const column = page.locator('#pairColumn');
  await expect(column.getByRole('status')).toHaveText('Wird geladen …');
  mode = 'down'; release();
  await expect(column.getByRole('alert')).toContainText('Die Unterhaltung konnte nicht geladen werden.');
  mode = 'ok';
  await column.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(column).toContainText('Es sind 412 Euro.');
  await expect(column.getByRole('alert')).toHaveCount(0);

  mode = 'down';
  const before = calls;
  const bot = (await (await page.request.get('/api/bots')).json()).find(item => item.id === me.id);
  await page.evaluate(value => window.__stream.onmessage({ data: JSON.stringify(value) }), { type: 'message', bot, message: { id: 60, botId: me.id, fromBot: nova.id, role: 'sent', text: 'x', at: Date.now(), status: 'done', handoff: { ...hand, fromBot: me.id, toBot: nova.id } } });
  await expect.poll(() => calls).toBeGreaterThan(before);
  await page.waitForTimeout(200);
  await expect(column).toContainText('Es sind 412 Euro.');
});

test('own MCP servers that did not load offer a retry', async ({ page }) => {
  let down = true;
  await page.route(url => url.pathname === '/api/mcp', route => down ? route.fulfill({ status: 500, json: { error: 'boom', code: 'internal' } })
    : route.fulfill({ json: [{ id: 'm1', name: 'wetter', kind: 'https', url: 'https://example.com/mcp', headers: [] }] }));
  await page.goto('/');
  await expect(page.locator('#sidebar')).toContainText('Nova', { timeout: 20_000 });
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'providers' }, cancelable: true })));
  await page.getByRole('tab', { name: 'Verbunden' }).click();
  const part = page.locator('section', { has: page.getByRole('heading', { name: 'Eigene MCP-Server' }) }).last();
  await expect(part.getByRole('alert')).toBeVisible();
  down = false;
  await part.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(part).toContainText('wetter');
  await expect(part.getByRole('alert')).toHaveCount(0);
});

for (const theme of ['light', 'dark']) test(`${theme}: red words keep 4.5:1 on a menu, a card and the page`, async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme } });
  try {
    await page.goto('/');
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    const low = await page.evaluate(() => {
      const context = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
      const paint = (...colors) => { context.clearRect(0, 0, 1, 1); for (const color of colors) { context.fillStyle = color; context.fillRect(0, 0, 1, 1); } return [...context.getImageData(0, 0, 1, 1).data].slice(0, 3); };
      const light = rgb => rgb.map(value => value / 255).map(value => value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4).reduce((sum, value, i) => sum + value * [.2126, .7152, .0722][i], 0);
      const host = document.body.appendChild(document.createElement('div'));
      host.innerHTML = `<button class="menu-item menu-item--danger">a</button><div class="context-menu__menu"><button class="menu-item menu-item--danger"><span data-slot="label">a</span></button></div>
        <div class="pop open"><button class="danger">a</button></div><div class="chat-attachment" data-invalid="true"><span class="chat-attachment__size">a</span></div>
        <span class="drop-zone__file-meta" data-status="failed">a</span><div class="radio-button-group"><p class="field-error">a</p></div><div class="checkbox-button-group"><p class="field-error">a</p></div>`;
      const words = host.querySelectorAll('.menu-item--danger:not(:has(span)), [data-slot="label"], .pop .danger, .chat-attachment__size, .drop-zone__file-meta, .field-error');
      const out = [], root = getComputedStyle(document.documentElement);
      for (const word of words) for (const name of ['--overlay', '--flaeche-erhoeht', '--flaeche-hintergrund']) {
        host.style.backgroundColor = `var(${name})`;
        const ground = getComputedStyle(host).backgroundColor;
        const a = light(paint(ground, getComputedStyle(word).color)), b = light(paint(ground));
        const ratio = (Math.max(a, b) + .05) / (Math.min(a, b) + .05);
        if (!(ratio >= 4.5)) out.push(`${word.className || word.parentElement.className} on ${name} ${root.getPropertyValue(name)}: ${ratio.toFixed(2)}`);
      }
      host.remove();
      return { count: words.length, out };
    });
    expect(low.count).toBe(7);
    expect(low.out).toEqual([]);
  } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
});
