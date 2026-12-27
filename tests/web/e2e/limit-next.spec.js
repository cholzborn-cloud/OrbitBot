import { expect, test } from '@playwright/test';

// A full usage limit: the line offers the next program with a similar model; only "Weiter" changes it (GET the offer from
// the message, PATCH the Orbi). The server's line is a stand-in.
const NAME = 'E2E Limit';
let bot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  bot = await (await request.post('/api/bots', { data: { name: NAME } })).json();
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'light' } }); if (bot) await request.delete(`/api/bots/${bot.id}`); });

for (const theme of ['light', 'dark']) test(`${theme}: the limit line offers the next program and switches only on a click`, async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
  const card = { kind: 'line', icon: 'clock', title: 'Nutzungslimit erreicht', text: 'Geht 18:00 weiter', next: { harness: 'claude', model: 'claude-sonnet-5-6', effort: null, label: 'Claude Code · Sonnet 5.6' } };
  await page.route(`**/api/bots/${bot.id}/messages*`, route => route.fulfill({ json: [{ id: 1, botId: bot.id, role: 'bot', text: '', card, error: false, reactions: [], attachments: [], createdAt: new Date().toISOString() }] }));
  const patches = [];
  await page.route(`**/api/bots/${bot.id}`, route => {
    if (route.request().method() !== 'PATCH') return route.fallback();
    patches.push(route.request().postDataJSON());
    return route.fulfill({ json: { ...bot, harness: 'claude', model: 'claude-sonnet-5-6' } });
  });
  await page.goto(`/#bot=${bot.id}`);
  const line = page.locator('#chatFeed .chat-card.hint');
  await expect(line).toContainText('Weiter mit Claude Code · Sonnet 5.6?');
  expect(patches).toHaveLength(0);
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/limit-weiter-${theme}.png` });
  await line.getByRole('button', { name: 'Weiter' }).click();
  await expect.poll(() => patches.length).toBe(1);
  expect(patches[0]).toMatchObject({ harness: 'claude', model: 'claude-sonnet-5-6' });
});
