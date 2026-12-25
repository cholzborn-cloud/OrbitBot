import { expect, test } from '@playwright/test';

test('Mac permission reads repeat only on the Mac page; General reads once when opened and on focus', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await page.addInitScript(() => {
    window.permissionReads = 0;
    window.__TAURI__ = { core: { invoke: async command => {
      if (command !== 'permission_status') return null;
      window.permissionReads++;
      return { screen: true, microphone: true, input: true, notifications: true };
    } } };
  });
  await page.clock.install();
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const reads = () => page.evaluate(() => window.permissionReads);
  const open = name => page.evaluate(page => dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page } })), name);
  const focusAndWait = async () => {
    await page.evaluate(() => dispatchEvent(new Event('focus')));
    await page.clock.fastForward(9000);
  };
  await focusAndWait();
  expect(await reads()).toBe(0);
  await open('workspace');
  await expect.poll(reads).toBe(1);
  await page.clock.fastForward(4500);
  expect(await reads()).toBe(2);
  await open('general');
  await focusAndWait();
  expect(await reads()).toBe(4);
  await open('workspace');
  await expect.poll(reads).toBe(5);
  await page.keyboard.press('Escape');
  await expect(page.locator('#settingsWindow')).toHaveAttribute('aria-hidden', 'true');
  await focusAndWait();
  expect(await reads()).toBe(5);
});
