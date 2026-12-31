import { expect, test } from '@playwright/test';

// The web UI on a phone: a finger instead of a mouse, 390 px wide.
test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, locale: 'de-DE' });

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  [bot] = await (await request.get('/api/bots')).json();
});

const open = async (page, hash = `bot=${bot.id}`) => {
  await page.goto(`/#${hash}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
};

test('a tap on a message shows react, reply and more; a tap elsewhere hides them', async ({ page }) => {
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: [
    { id: 8101, botId: bot.id, role: 'bot', text: 'Morgen wird es sonnig.', at: Date.now() - 60_000 },
  ] }));
  await open(page);
  const entry = page.locator('#chatColumn article[data-message-id="8101"]'), bar = entry.locator('.chat-hover');
  await expect(bar).toHaveCSS('opacity', '0');
  await entry.locator('.chat-bubble').tap();
  await expect(bar).toHaveCSS('opacity', '1');
  // Safari would take the focus from the message on the press and hide the bar under the finger: the press must not move it.
  expect(await bar.getByRole('button', { name: 'Mehr' }).evaluate(el => el.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })))).toBe(false);
  await bar.getByRole('button', { name: 'Mehr' }).tap();
  await expect(page.locator('#chatMessageMenu').getByRole('menuitem', { name: 'Kopieren' })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.locator('#chatInput').tap();
  await expect(bar).toHaveCSS('opacity', '0');
});

test('an empty chat with a very long one-word name stays inside the window', async ({ page, request }) => {
  const second = await (await request.post('/api/bots', { data: { name: 'Zweiter' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Rindfleischetikettierungsüberwachungsgruppe', members: [bot.id, second.id] } })).json();
  try {
    await open(page, `group=${group.id}`);
    const hello = page.locator('.chat-hello');
    await expect(hello.locator('h2')).toHaveText(group.name);
    const parts = await hello.locator('h2, .suggestion').evaluateAll(all => all.map(el => { const box = el.getBoundingClientRect(); return [box.left, box.right]; }));
    expect(parts.length).toBeGreaterThan(1);
    for (const [left, right] of parts) { expect(left).toBeGreaterThanOrEqual(0); expect(right).toBeLessThanOrEqual(390); }
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${second.id}`);
  }
});

test('picking another chat closes the details that lie over it', async ({ page, request }) => {
  const second = await (await request.post('/api/bots', { data: { name: 'Zweiter' } })).json();
  try {
    await open(page);
    await page.locator('#pill').tap();
    await expect(page.locator('body')).toHaveClass(/\bpanel\b/);
    await page.locator('#toggleSide').tap();
    await page.locator('.side').getByRole('button', { name: /^Zweiter/ }).tap();
    await expect(page.locator('#pill')).toContainText('Zweiter');
    await expect(page.locator('body')).not.toHaveClass(/\bpanel\b/);
    await page.locator('#chatInput').tap(); // nothing lies over the message box
    await expect(page.locator('#chatInput')).toBeFocused();
  } finally { await request.delete(`/api/bots/${second.id}`); }
});

test('wide initials stay inside the circle of the profile', async ({ page, request }) => {
  const { name } = await (await request.get('/api/settings')).json();
  await request.put('/api/settings', { data: { name: 'Maximilian Weber' } });
  try {
    await open(page);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'profile' }, cancelable: true })));
    const circle = page.locator('.st-profile-header .avatar-circle');
    await expect(circle).toHaveText('MW');
    const [text, box] = await circle.evaluate(el => { const range = document.createRange(); range.selectNodeContents(el); return [range.getBoundingClientRect().width, el.getBoundingClientRect().width]; });
    expect(text).toBeLessThan(box * 0.8);
  } finally { await request.put('/api/settings', { data: { name } }); }
});

test('the figure is called Puffee in the editor of an Orbi too', async ({ page }) => {
  await open(page);
  await page.locator('#sbNew').tap();
  await page.getByRole('menuitem', { name: 'Neuer Orbi' }).tap();
  await expect(page.locator('#orbiForms').getByRole('radio', { name: 'Puffee' })).toBeVisible();
  await expect(page.locator('#orbiForms').getByRole('radio', { name: 'Kirby' })).toHaveCount(0);
});

const zoom = page => page.locator('meta[name="viewport"]').getAttribute('content');
test('two fingers can zoom on every phone but the iPhone, which keeps its own zoom', async ({ page }) => {
  await open(page);
  expect(await zoom(page)).not.toContain('maximum-scale');
});
test.describe('iPhone', () => {
  test.use({ userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1' });
  test('a field does not zoom the page in', async ({ page }) => {
    await open(page);
    expect(await zoom(page)).toContain('maximum-scale=1');
  });
});
