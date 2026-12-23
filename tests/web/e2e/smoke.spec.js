import { expect, test } from '@playwright/test';

// Smoke check: the real server serves the UI, it renders, and the page logs no errors.
test('web UI loads without errors', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });

  const response = await page.goto('/');
  expect(response?.status()).toBe(200);
  await page.waitForLoadState('networkidle');
  await expect(page.locator('body')).toBeVisible();
  expect(await page.locator('body *:visible').count()).toBeGreaterThan(0);
  expect(errors).toEqual([]); // before the screenshot: Playwright's own style for it is refused by the page's CSP in WebKit
  await page.screenshot({ path: test.info().outputPath('start.png'), fullPage: true });
});

test('API answers', async ({ request }) => {
  const response = await request.get('/api/bots');
  expect(response.ok()).toBeTruthy();
});
