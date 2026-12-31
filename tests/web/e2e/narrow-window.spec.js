import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// The web UI in a narrow browser window (Nutzertest step 8, area 23): the chat fills the height, the window bar
// covers nothing, settings pills stay in their card, and an error card keeps its text wide.

test.describe.configure({ mode: 'serial' });

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => bot.name === 'Orbi')) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function start(page, width, height) {
  await page.setViewportSize({ width, height });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.chat-composer')).toBeVisible();
  await motionDone(page);
  return errors;
}

for (const [width, height] of [[420, 780], [600, 700]]) {
  test(`${width}x${height}: the composer sits at the bottom edge and the window bar covers neither the name nor a button`, async ({ page }) => {
    const errors = await start(page, width, height);
    const composer = await page.locator('.chat-composer').boundingBox();
    expect(composer.y + composer.height).toBeGreaterThan(height - 4);
    const main = await page.locator('.main').boundingBox();
    expect(main.height).toBeGreaterThan(height - 2);
    const bar = await page.locator('.window-bar').boundingBox();
    const pill = await page.locator('#pill').boundingBox();
    expect(pill.x).toBeGreaterThanOrEqual(bar.x + bar.width);
    expect(pill.x + pill.width).toBeLessThanOrEqual(width);
    expect(await page.locator('#mobileMenu').count()).toBe(0); // the window bar's own sidebar button opens the navigation
    await page.locator('.window-bar #toggleSide').click();
    await expect(page.locator('body')).toHaveClass(/nav-open/);
    expect(errors).toEqual([]);
  });
}

test('420 wide: the choice of light or dark stays inside its settings card', async ({ page }) => {
  const errors = await start(page, 420, 780);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' }, cancelable: true })));
  const pills = page.locator('#setting-theme');
  await expect(pills).toBeVisible();
  await motionDone(page);
  const card = pills.locator('xpath=ancestor::*[contains(concat(" ", @class, " "), " card ")][1]');
  await expect.poll(async () => { // null while the page draws itself again
    const box = await pills.boundingBox(), cardBox = await card.boundingBox();
    return box && cardBox ? box.x + box.width - cardBox.x - cardBox.width : Infinity;
  }).toBeLessThanOrEqual(1);
  expect(await pills.locator('.cell-select__value').evaluate(element => element.scrollWidth <= element.clientWidth + 1)).toBe(true); // "System" is not cut
  expect(errors).toEqual([]);
});

test('390 wide: a long app name in the summary does not squeeze the title beside it', async ({ page, request }) => {
  const rule = await (await request.post('/api/approval-rules', { data: { reason: 'dauerhaft', mode: 'ask', contains: `Lange App ${'x'.repeat(60)}` } })).json();
  try {
    await request.put('/api/settings', { data: { language: 'de' } });
    await start(page, 390, 800);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'security' }, cancelable: true })));
    const title = page.locator('#sec-apps').getByText('Bei diesen Apps zuerst fragen', { exact: true });
    await expect(title).toBeVisible();
    await expect.poll(async () => (await title.boundingBox())?.width ?? 0).toBeGreaterThan(60); // null while the page draws itself again
  } finally { await request.delete(`/api/approval-rules/${rule.id}`); }
});

test('420 wide: an error card puts its buttons below the text instead of squeezing it word by word', async ({ page }) => {
  const errors = await start(page, 420, 780);
  await page.evaluate(() => {
    const run = document.createElement('div');
    run.className = 'chat-run from-bot';
    run.id = 'narrowHint';
    run.innerHTML = '<div class="chat-card hint"><span class="chat-tile danger"></span><span class="chat-texts"><b>Claude Code ist nicht angemeldet</b><small>Melde dich an, dann kann Orbi weitermachen.</small></span><button class="btn" type="button">Schließen</button><button class="btn primary" type="button">Jetzt anmelden</button></div>';
    document.querySelector('#chatFeed').append(run);
  });
  const title = page.locator('#narrowHint .chat-texts > b');
  const lines = await title.evaluate(element => Math.round(element.getBoundingClientRect().height / parseFloat(getComputedStyle(element).lineHeight)));
  expect(lines).toBeLessThanOrEqual(2);
  const text = await page.locator('#narrowHint .chat-texts').boundingBox();
  const button = await page.locator('#narrowHint .btn.primary').boundingBox();
  expect(button.y).toBeGreaterThanOrEqual(text.y + text.height - 1);
  expect(errors).toEqual([]);
});

test('a dialog title wraps to a second line instead of cutting off the question', async ({ page }) => {
  const errors = await start(page, 1080, 760);
  await page.evaluate(async () => {
    const { confirmDialog } = await import('/assets/core/ui.js');
    confirmDialog({ title: 'Koordinator an T2-Paulchen 🍳 übertragen?', text: 'Ein ruhiger Satz.', confirm: 'Koordinator übertragen', className: 'oo-question' });
  });
  const h2 = page.locator('.dialog h2');
  await expect(h2).toBeVisible();
  expect(await h2.evaluate(element => element.scrollHeight <= element.clientHeight + 1 && element.scrollWidth <= element.clientWidth + 1)).toBe(true);
  expect(errors).toEqual([]);
});

test('420 wide: the main Orbi stands clear of the window bar', async ({ page }) => {
  const errors = await start(page, 420, 780);
  const bar = await page.locator('.window-bar').boundingBox();
  await page.locator('.window-bar #toggleSide').click();
  await motionDone(page);
  expect((await page.locator('#sidebar .sb-tile .sb-fig').first().boundingBox()).y).toBeGreaterThanOrEqual(bar.y + bar.height);
  expect(errors).toEqual([]);
});

test('420 wide: the hint under the shared instructions has its own lines above the buttons', async ({ page }) => {
  await start(page, 420, 780);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'profile' }, cancelable: true })));
  const footer = page.locator('.st-footer');
  await footer.scrollIntoViewIfNeeded();
  await motionDone(page);
  const hint = await footer.locator('small').boundingBox(), button = await footer.locator('button').first().boundingBox();
  expect(hint.width).toBeGreaterThan(200);
  expect(hint.y + hint.height).toBeLessThanOrEqual(button.y);
});

test('480 wide, keyboard only: Escape goes back to the sidebar button, a picked chat takes the focus along', async ({ page }) => {
  const errors = await start(page, 480, 700);
  const toggle = page.locator('.window-bar #toggleSide'), row = page.locator('.side .sb-tile, .side .sb-row').first();
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('body')).toHaveClass(/nav-open/);
  await row.focus();
  await page.keyboard.press('Escape');
  await expect(page.locator('body')).not.toHaveClass(/nav-open/);
  await expect(toggle).toBeFocused();
  await page.keyboard.press('Enter');
  await row.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('body')).not.toHaveClass(/nav-open/);
  await expect(page.locator('#pill')).toBeFocused();
  expect(errors).toEqual([]);
});

test('a lower window keeps the end of the chat in sight, and the spot of who reads further up', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const list = Array.from({ length: 30 }, (_, n) => ({ id: 9000 + n, botId: bot.id, role: n % 2 ? 'bot' : 'user', text: `Nachricht ${n}`, at: Date.now() - 100_000 + n * 1000, status: 'done' })).reverse();
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: list }));
  await page.setViewportSize({ width: 600, height: 800 });
  await page.goto(`/#bot=${bot.id}`);
  const feed = page.locator('#chatFeed'), left = () => feed.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight);
  await expect(page.locator('#chatColumn [data-message-id="9029"]')).toBeVisible();
  await expect.poll(left).toBeLessThan(2);
  await page.setViewportSize({ width: 600, height: 420 });
  await expect.poll(left).toBeLessThan(2);
  await page.setViewportSize({ width: 600, height: 800 });
  await expect.poll(left).toBeLessThan(2);
  await page.mouse.move(300, 300);
  await page.mouse.wheel(0, -600);
  await expect.poll(left).toBeGreaterThan(400);
  await page.waitForTimeout(400); // the wheel has come to rest
  const top = await feed.evaluate(el => el.scrollTop);
  await page.setViewportSize({ width: 600, height: 420 });
  await page.waitForTimeout(300);
  expect(Math.abs(await feed.evaluate(el => el.scrollTop) - top)).toBeLessThan(2);
});
