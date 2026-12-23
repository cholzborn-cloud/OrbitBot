import { expect, test } from '@playwright/test';

// Formulas and flowcharts in the real chat against orbitbotd: $…$ and $$…$$ become MathML, a ```mermaid flowchart an SVG,
// prices stay text, an "@Name" in a diagram label or a formula stays inside the drawing (the mention pill is HTML and would break it),
// and a chart the parser cannot read fully stays a code block.
const ANSWER = [
  'Mathe im Satz: $a^2 + b^2 = c^2$ und $\\text{an @Romy}$. Abo 10$/Monat, Jahresabo 100$.',
  '',
  '$$\\frac{1}{2} + \\sqrt{x}$$',
  '',
  'Dein Team, frag @Romy:',
  '',
  '```mermaid',
  'flowchart LR',
  '  U[Du] --> R[@Romy]',
  '  R --> S["Schule [Mathe]"]',
  '  R --> F[Finanzen]',
  '```',
].join('\n');
const BROKEN = 'Kaputt:\n\n```mermaid\nflowchart LR\n  A(Start (jetzt)) --> B\n```';

// The specs share one server: Toni is the Orbi of the other format specs; Romy (for the mention) is removed again if this spec made her,
// so the Orbis of later specs keep their order.
let madeRomy = null;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => bot.name === 'Toni')) await request.post('/api/bots', { data: { name: 'Toni', figure: 'strobi' } });
  if (!bots.some(bot => bot.name === 'Romy')) madeRomy = await (await request.post('/api/bots', { data: { name: 'Romy' } })).json();
});
test.afterAll(async ({ request }) => { if (madeRomy?.id) await request.delete(`/api/bots/${madeRomy.id}`); });

test('formulas, a flowchart and mentions next to them render in the chat', async ({ page }) => {
  const bots = await (await page.request.get('/api/bots')).json();
  const me = bots.find(bot => bot.name === 'Toni');
  const now = Date.now();
  const messages = [
    { id: 1, botId: me.id, at: now - 3 * 60000, status: 'done', role: 'user', text: 'Zeig Mathe und dein Team.' },
    { id: 2, botId: me.id, at: now - 2 * 60000, status: 'done', role: 'bot', msgKind: 'final', text: ANSWER },
    { id: 3, botId: me.id, at: now - 60000, status: 'done', role: 'bot', msgKind: 'final', text: BROKEN },
  ];
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto(`/#bot=${me.id}`);
  const chat = page.locator('#chatColumn');
  await expect(chat.locator('.markdown__diagram svg')).toHaveCount(1);
  await page.waitForLoadState('networkidle');

  // Two inline formulas and one block formula; the prices stay text with their dollar signs.
  await expect(chat.locator('p > math')).toHaveCount(2);
  await expect(chat.locator('.markdown__math-block > math[display="block"] mfrac')).toHaveCount(1);
  await expect(chat.getByText('Abo 10$/Monat, Jahresabo 100$.')).toHaveCount(1);
  expect(await chat.locator('p > math').nth(1).locator('mtext').textContent()).toBe('an @Romy');

  // All four boxes stay inside the drawing; the label keeps "@Romy" as text, the sentence below gets the pill.
  const svg = chat.locator('.markdown__diagram svg');
  await expect(svg.locator('.markdown__diagram-box')).toHaveCount(4);
  await expect(chat.locator('.markdown__diagram-box')).toHaveCount(4);
  await expect(svg.locator('.chat-brand')).toHaveCount(0);
  await expect(svg.locator('.markdown__diagram-text')).toHaveText(['Du', '@Romy', 'Schule [Mathe]', 'Finanzen']);
  await expect(svg.locator('path.markdown__diagram-edge')).toHaveCount(3);
  await expect(chat.locator('p .chat-brand', { hasText: 'Romy' })).toHaveCount(1);
  await expect(chat.locator('math .chat-brand')).toHaveCount(0);

  // The chart Mermaid cannot read stays code the user can copy.
  await expect(chat.locator('.code-block')).toHaveCount(1);
  await expect(chat.locator('.code-block')).toContainText('A(Start (jetzt)) --> B');
  if (process.env.UI_SHOTS) await page.screenshot({ path: `${process.env.UI_SHOTS}/chat-math-diagram.png`, fullPage: true });
});
