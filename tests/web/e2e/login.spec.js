import { expect, test } from '@playwright/test';

// A window without the login key of the server (ADR 35). The window of the Mac app is WebKit without a browser's name.
const MAC_APP = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)';
const nobody = { storageState: { cookies: [], origins: [] } };

test('an app without the key gets a form for it and is in after that', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ ...nobody, userAgent: MAC_APP });
  const page = await context.newPage();
  expect((await page.goto(baseURL)).status()).toBe(401);
  await expect(page.locator('code')).toContainText('login.key');
  await expect(page.locator('main')).toContainText(/remembers it|merkt ihn sich/);
  await page.locator('#key').fill('falsch');
  await page.locator('button').click();
  await expect(page.getByRole('alert')).toBeVisible();
  // Pasted with the line break the terminal shows behind it.
  await page.locator('#key').fill(` ${process.env.E2E_LOGIN_KEY} `);
  await page.locator('button').click();
  await expect(page.locator('#key')).toHaveCount(0);
  expect(await page.evaluate(() => fetch('/api/state').then(response => response.status))).toBe(200);
  expect(await page.evaluate(() => document.cookie)).toBe('');
  await context.close();
});

test('a browser signs in with the key as its password', async ({ browser, baseURL }) => {
  const stranger = await browser.newContext(nobody);
  expect((await stranger.request.get(`${baseURL}/api/state`)).status()).toBe(401);
  await stranger.close();
  const context = await browser.newContext({ ...nobody, httpCredentials: { username: 'ich', password: process.env.E2E_LOGIN_KEY } });
  const page = await context.newPage();
  expect((await page.goto(baseURL)).status()).toBe(200);
  expect(await page.evaluate(() => fetch('/api/state').then(response => response.status))).toBe(200);
  await context.close();
});
