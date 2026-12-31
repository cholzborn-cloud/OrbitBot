import { expect, test } from '@playwright/test';

// The settings stay where the person scrolled to: a switch, an unfolded line or a reload in the background draws the page
// anew, and none of that may jump to its top. A search hit goes to its place and stays there.

test.use({ viewport: { width: 1100, height: 520 } });
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  if (!(await (await request.get('/api/bots')).json()).length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

const top = page => page.locator('.st-scroll').evaluate(element => Math.round(element.scrollTop));
const scroll = (page, to) => page.locator('.st-scroll').evaluate((element, to) => { element.scrollTop = to; }, to);
async function open(page, name, anchor) {
  await page.evaluate(detail => dispatchEvent(new CustomEvent('orbit:open-settings', { detail, cancelable: true })), { page: name, anchor });
  await expect(page.locator('#settingsWindow')).toHaveClass(/\bopen\b/);
}
test.beforeEach(async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

test('a switch and an unfolded line far down leave the page where it is, a failure shows its reason at the top', async ({ page }) => {
  const calls = [];
  let fail = false;
  await page.route('**/api/approval-rules**', async route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: calls.length ? [{ id: 1, reason: 'kalender', mode: 'ask', contains: '', botId: null }] : [] });
    calls.push(route.request().method());
    return fail ? route.fulfill({ status: 500, json: { error: 'boom' } }) : route.fulfill({ json: { id: 1, reason: 'kalender', mode: 'ask', contains: '', botId: null } });
  });
  await open(page, 'security');
  await expect(page.locator('#sec-apps')).toBeVisible();
  await scroll(page, 280);
  await page.locator('[data-toggle="except.kalender"]').evaluate(input => input.click());
  await expect.poll(() => calls.length).toBe(1);
  await page.waitForTimeout(600); // also the reload of the rules behind it
  expect(await top(page)).toBe(280);
  await page.locator('#sec-apps').evaluate(line => line.click());
  await expect(page.locator('#settingsRule')).toBeVisible();
  expect(await top(page)).toBe(280);
  // What was typed is refused: the reason stands under the title, so the page goes there.
  fail = true;
  await page.locator('#settingsRuleContains').fill('Gmail');
  await page.keyboard.press('Enter');
  await expect(page.locator('#settingsContent > .st-error')).toBeInViewport();
});

test('a place asked for is reached and stays, until the person scrolls on', async ({ page }) => {
  await open(page, 'general', 'reset');
  const target = page.locator('#settingsContent [data-anchor="reset"]');
  await expect(target).toBeInViewport();
  await page.waitForTimeout(600);
  await expect(target).toBeInViewport();
  await scroll(page, 60);
  await page.locator('.st-nav [data-page="security"]').click();
  await expect(page.locator('#sec-apps')).toBeAttached();
  await page.locator('.st-nav [data-page="general"]').click();
  await expect(target).toBeAttached();
  await expect.poll(() => top(page)).toBe(60);
});

test('a place on the page that is already open is reached too, also after scrolling and after closing', async ({ page }) => {
  await open(page, 'general');
  const target = page.locator('#settingsContent [data-anchor="reset"]');
  await expect(target).toBeAttached();
  await page.waitForTimeout(600); // the page has loaded
  await scroll(page, 60);
  await expect(target).not.toBeInViewport();
  await open(page, 'general', 'reset'); // a search hit over the open settings
  await expect(target).toBeInViewport();
  await scroll(page, 60);
  await page.evaluate(() => dispatchEvent(new CustomEvent('orbit:close-settings')));
  await expect(page.locator('#settingsWindow')).not.toHaveClass(/\bopen\b/);
  await open(page, 'general', 'reset');
  await expect(target).toBeInViewport();
});
