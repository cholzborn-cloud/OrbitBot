import { expect, test } from '@playwright/test';

// Search hits show why they match (Nutzertest step 8, bundle "suche").

const NAME = 'E2E Suchtest';
let bot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  for (const old of await (await request.get('/api/bots')).json()) if (old.name === NAME) await request.delete(`/api/bots/${old.id}`);
  bot = await (await request.post('/api/bots', { data: { name: NAME, job: 'Hilft mir bei Python-Kram und Skripten' } })).json();
});

test.afterAll(async ({ request }) => {
  if (bot) await request.delete(`/api/bots/${bot.id}`);
});

test.beforeEach(async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

test('an Orbi found through its job shows the job with the word marked; a typo in the job finds nothing', async ({ page }) => {
  await page.locator('#openSearch').click();
  const hit = page.locator('.search-hit', { hasText: NAME });
  await page.locator('#globalSearchInput').fill('python');
  await expect(hit.locator('small')).toHaveText('Hilft mir bei Python-Kram und Skripten');
  await expect(hit.locator('small mark')).toHaveText('Python');
  await page.locator('#globalSearchInput').fill('hilfe'); // "hilfe" is no word of "Hilft mir …"
  await expect(page.locator('.command__empty, .search-hit').first()).toBeVisible();
  await expect(hit).toHaveCount(0);
});

test('a message hit is plain text near the match, without Markdown or the file path, and marks the search word', async ({ page }) => {
  const text = '🙂 Vorweg ein paar Sätze, damit der Treffer weit hinten steht. Das Codewort ist **Zitronenfalter-42**, steht in [Test-W3-Notiz.md](datei:/Users/jemand/Second Brain/Test-W3-Notiz.md).';
  await page.route(/\/api\/search\?/, route => route.fulfill({ json: { hits: [{ kind: 'message', chatType: 'bot', chatId: bot.id, message: { id: 987654, botId: bot.id, role: 'user', text, createdAt: Date.now() } }] } }));
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('zitronenFALTER');
  const line = page.locator('.search-hit', { hasText: 'Codewort' }).locator('small');
  await expect(line).toHaveText('… steht. Das Codewort ist Zitronenfalter-42, steht in Test-W3-Notiz.md.');
  await expect(line.locator('mark')).toHaveText('Zitronenfalter');
});

test('a routine found through its instruction keeps its Orbi in front of the instruction, both words marked', async ({ page, request }) => {
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Wochenblick', instruction: 'Fasse die Straße der Woche zusammen', cron: '0 8 1 1 *' } })).json();
  try {
    await page.locator('#openSearch').click();
    await page.locator('#globalSearchInput').fill('suchtest strasse'); // the Orbi's name and an ss for the ß in the instruction
    const line = page.locator('.search-hit', { hasText: 'Wochenblick' }).locator('small');
    await expect(line).toHaveText(`${NAME}: Fasse die Straße der Woche zusammen`);
    await expect(line.locator('mark')).toHaveText(['Suchtest', 'Straße']);
  } finally {
    await request.delete(`/api/routines/${made.id}`);
  }
});

// A hit outside the newest page is reached by loading the pages back to it: no hole in the history.
async function longHistory(page, rows) {
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET') return route.fallback();
    const before = Number(url.searchParams.get('before') || Infinity), limit = Number(url.searchParams.get('limit') || 200);
    return route.fulfill({ json: rows.filter(row => row.id < before).slice(-limit) });
  });
}
const rowsOf = count => Array.from({ length: count }, (_, i) => ({ id: i + 1, botId: bot.id, role: i % 2 ? 'bot' : 'user', text: `Zeile ${i + 1}`, at: Date.now() - (count - i) * 1000, status: 'done' }));
async function openHit(page, hit) {
  await page.route(/\/api\/search\?/, route => route.fulfill({ json: { hits: [hit] } }));
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('nadel');
  await page.locator('.search-hit', { hasText: 'Nadel' }).click();
}
const ids = page => page.locator('#chatColumn [data-message-id]').evaluateAll(list => list.map(el => Number(el.dataset.messageId)));

test('a hit far back loads everything between it and the newest page', async ({ page }) => {
  const rows = rowsOf(450);
  rows[9].text = 'Die Nadel';
  await longHistory(page, rows);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn [data-message-id="450"]')).toBeVisible();
  await openHit(page, { kind: 'message', chatType: 'bot', chatId: bot.id, message: rows[9] });
  await expect(page.locator('#chatColumn [data-message-id="10"]')).toBeInViewport();
  await expect(page.locator('#chatColumn [data-message-id="150"]')).toHaveCount(1);
  const shown = await ids(page), from = Math.min(...shown);
  expect(shown.length).toBe(450 - from + 1);
});

test('a hit folded into a handoff line flashes that line', async ({ page }) => {
  const hand = id => ({ id, rootId: 1, fromBot: bot.id, toBot: 'other', say: 'kurz fragen', brief: 'Frage', reply: null, state: 'queued', reason: null, createdAt: Date.now() - 60000, finishedAt: null, notes: [], files: [], approval: null });
  const sent = id => ({ id: id + 1, botId: bot.id, role: 'sent', fromBot: 'other', text: `Die Nadel ${id}`, at: Date.now() - 50000 + id, status: 'done', delegationId: id, handoff: hand(id) });
  const rows = [sent(1), sent(2)];
  await longHistory(page, rows);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.hl-line')).toHaveCount(1);
  await openHit(page, { kind: 'message', chatType: 'bot', chatId: bot.id, message: rows[1] });
  await expect(page.locator('.hl-line')).toHaveClass(/flash/);
});

test('a hit of a member folded into the routing line opens it', async ({ page, request }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'E2E Suchtest Zwei' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'E2E Suchrunde', members: [bot.id, other.id] } })).json();
  try {
    const at = Date.now() - 60000;
    const rows = [
      { id: 1, groupId: group.id, sender: null, text: 'Wer weiß das?', at },
      { id: 2, groupId: group.id, sender: bot.id, kind: 'route', msgKind: 'route', requestId: 1, text: '', at: at + 1, route: { voice: bot.id, members: [bot.id, other.id] } },
      { id: 3, groupId: group.id, sender: other.id, msgKind: 'member', requestId: 1, text: 'Die Nadel liegt hier.', at: at + 2 },
    ];
    await page.route(url => url.pathname === `/api/groups/${group.id}/messages`, route => route.request().method() === 'GET' ? route.fulfill({ json: rows }) : route.fallback());
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('[data-handoff-toggle]')).toHaveCount(1);
    await openHit(page, { kind: 'message', chatType: 'group', chatId: group.id, message: rows[2] });
    await expect(page.locator('[data-handoff-toggle]')).toHaveAttribute('aria-expanded', 'true');
    await expect(page.locator('[data-member-id="3"]')).toBeInViewport();
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});

test('⌘K opens the search at once, a click lets it come in', async ({ page }) => {
  const entering = () => page.evaluate(() => Math.max(0, ...document.getAnimations().filter(a => a.effect.target?.closest?.('#globalSearch') && a.playState === 'running').map(a => a.effect.getComputedTiming().duration)));
  await page.evaluate(() => document.documentElement.style.setProperty('--orbit-tempo', '8'));
  await page.keyboard.press('ControlOrMeta+k');
  await expect(page.locator('#globalSearchInput')).toBeVisible();
  expect(await entering()).toBeLessThanOrEqual(1);
  await page.keyboard.press('Escape');
  await expect(page.locator('#globalSearch')).not.toHaveClass(/\bopen\b/);
  await page.locator('#openSearch').click();
  expect(await entering()).toBeGreaterThan(1000);
});
