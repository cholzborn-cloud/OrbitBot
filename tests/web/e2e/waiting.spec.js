import { expect, test } from '@playwright/test';

// A server that takes seconds: what was pressed or sent shows at once that it is on its way, and keeps moving until the answer.
let bot;
test.beforeEach(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await (await request.post('/api/bots', { data: { name: 'Wartina', harness: 'claude' } })).json();
});
test.afterEach(async ({ request }) => { await request.delete(`/api/bots/${bot.id}`); });

/** How many never-ending animations run in what matches `selector` (its ::before/::after too). */
const turning = (page, selector) => page.evaluate(selector => [...document.querySelectorAll(selector)].flatMap(el => el.getAnimations({ subtree: true }))
  .filter(animation => animation.playState === 'running' && animation.effect.getComputedTiming().iterations === Infinity).length, selector);

/** Holds the answers of `method url` back until release() is called. */
async function hold(page, method, url, answer) {
  let release; const free = new Promise(resolve => { release = resolve; });
  await page.route(url, async route => {
    if (route.request().method() !== method) return route.fallback();
    await free;
    return route.fulfill(answer(route.request()));
  });
  return release;
}

test('a sent message stands in the chat while the server is slow, once, and stays there', async ({ page }) => {
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  const row = text => ({ id: 970001, botId: bot.id, role: 'user', text, error: false, attachments: [], reactions: [], createdAt: Date.now() });
  const release = await hold(page, 'POST', new RegExp(`/api/bots/${bot.id}/messages$`), request => ({ status: 202, json: row(request.postDataJSON().text) }));
  await page.goto(`/#bot=${bot.id}`);
  await page.locator('#chatInput').fill('Kommt das an?');
  await page.keyboard.press('Enter');
  const bubble = page.locator('#chatColumn .chat-bubble.user', { hasText: 'Kommt das an?' });
  await expect(bubble).toHaveCount(1, { timeout: 1000 });
  expect(await turning(page, '#chatColumn [data-sending]')).toBe(1);
  // The live event can come before the answer to the request: still one bubble.
  await page.evaluate(message => window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message }) }), row('Kommt das an?'));
  await expect(page.locator('#chatColumn [data-message-id="970001"]')).toBeVisible();
  await expect(bubble).toHaveCount(1);
  await expect(page.locator('#chatColumn .chat-entry-in')).toHaveCount(0);
  release();
  await expect(page.locator('#chatColumn [data-sending]')).toHaveCount(0);
  await expect(bubble).toHaveCount(1);
});

test('the shared instructions say that they load, and saving them turns in the button', async ({ page }) => {
  const release = await hold(page, 'GET', '**/api/instructions', () => ({ json: { text: 'Kurz bitte.' } }));
  const saved = await hold(page, 'PUT', '**/api/instructions', request => ({ json: request.postDataJSON() }));
  await page.goto('/');
  await page.waitForFunction(() => document.documentElement.classList.contains('ob-clear'));
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'profile' }, cancelable: true })));
  await expect(page.locator('#settingsInstructionCount')).toHaveText('Wird geladen …');
  expect(await turning(page, '#settingsInstructionCount')).toBe(1);
  release();
  await expect(page.locator('[data-instructions]')).toHaveValue('Kurz bitte.');
  await page.locator('[data-instructions]').fill('Lang bitte.');
  const save = page.locator('[data-action="save-instructions"]');
  await save.click();
  await expect(save).toHaveAttribute('aria-busy', 'true');
  expect(await turning(page, '[data-action="save-instructions"]')).toBe(1);
  saved();
  await expect(save).toBeDisabled();
  await expect(save).not.toHaveAttribute('aria-busy', 'true');
});

for (const [name, mime, tag] of [['bild.svg', 'image/svg+xml', 'img'], ['brief.pdf', 'application/pdf', 'iframe']])
  test(`a slow ${name} says that it loads, until it is there`, async ({ page }) => {
    // The stand-in for the PDF is a plain page: a browser without a PDF viewer would download it.
    const release = await hold(page, 'GET', '**/api/attachments/slow', () => ({ contentType: tag === 'img' ? mime : 'text/html', body: '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"/>' }));
    await page.goto('/');
    await page.waitForFunction(() => document.documentElement.classList.contains('ob-clear'));
    await page.evaluate(async file => {
      const box = document.body.appendChild(document.createElement('div'));
      box.id = 'slowPreview';
      await (await import('/assets/core/file-preview.js')).fillPreview(box, file);
      box.id = 'slowPreview';
    }, { id: 'slow', name, mime, size: 9 });
    await expect(page.locator('#slowPreview .loading-ring')).toHaveCount(1);
    expect(await turning(page, '#slowPreview')).toBe(1);
    release();
    await expect(page.locator('#slowPreview .loading-ring')).toHaveCount(0);
    await expect(page.locator(`#slowPreview ${tag}`)).toHaveCount(1);
  });

test('an Orbi added to a group from its menu stands there at once, and goes again when the server refuses', async ({ page }) => {
  const first = (await (await page.request.get('/api/bots')).json()).find(entry => entry.id !== bot.id);
  const added = await (await page.request.post('/api/bots', { data: { name: 'Neuzugang' } })).json();
  const group = await (await page.request.post('/api/groups', { data: { name: 'Wartegruppe', members: [first.id, bot.id] } })).json();
  try {
    await page.goto('/');
    await page.waitForFunction(() => document.documentElement.classList.contains('ob-clear'));
    const members = () => page.evaluate(async id => (await import('/assets/core/app.js')).store.get().groups.find(group => group.id === id).members.length, group.id);
    const release = await hold(page, 'PATCH', `**/api/groups/${group.id}`, () => ({ status: 500, json: { error: 'x' } }));
    await page.locator('.sb-row', { hasText: 'Neuzugang' }).click({ button: 'right' });
    await page.getByRole('menuitem', { name: 'Zur Gruppe hinzufügen' }).click();
    await page.locator(`#orbisSubmenu [data-key="group:${group.id}"]`).click();
    await expect.poll(members).toBe(3);
    release();
    await expect.poll(members).toBe(2);
  } finally {
    await page.request.delete(`/api/groups/${group.id}`);
    await page.request.delete(`/api/bots/${added.id}`);
  }
});
