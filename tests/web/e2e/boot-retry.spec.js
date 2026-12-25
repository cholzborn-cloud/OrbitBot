import { test, expect } from '@playwright/test';

test.use({ locale: 'de-DE' });

// The Mac app refuses every reload of the page while its connection is down. The page then stays, so it has to
// go on counting; before, it stood at "0 s" for good, also when the server was back.
test('a page whose reload is refused keeps trying and comes back with the server', async ({ page }) => {
  let down = true, refused = 0;
  await page.route(url => url.pathname === '/api/state', route => down ? route.abort() : route.continue());
  await page.goto('/');
  await expect(page.locator('[data-boot-wait]')).toBeVisible();
  // 204: the browser stays on the page it has.
  await page.route(url => url.pathname === '/', route => {
    if (!down) return route.continue();
    refused++;
    return route.fulfill({ status: 204 });
  });
  await expect.poll(() => refused, { timeout: 5000 }).toBe(1);
  await expect(page.locator('[data-boot-wait]')).toContainText(/in [1-9]\d* s/);
  down = false;
  await expect(page.locator('[data-boot-wait]')).toHaveCount(0, { timeout: 15000 });
  await expect(page.locator('#chatColumn')).toBeVisible();
});
