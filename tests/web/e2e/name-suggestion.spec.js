import { expect, test } from '@playwright/test';

// Found by a typing user (2026-12-03): a click into the prefilled name and typing made "IrisTheo".
test('new Orbi: clicking into the suggested name and typing replaces it', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await page.goto('/');
  await page.locator('#sbNew').click();
  await page.locator('#sbNewMenu').getByRole('menuitem', { name: 'Neuer Orbi' }).click();
  const name = page.locator('#orbiName');
  await expect(name).not.toHaveValue('');
  await name.click();
  await page.keyboard.type('Theo');
  await expect(name).toHaveValue('Theo');
  await page.waitForTimeout(600); // not a double click
  await name.click(); // a second click places the caret as usual
  await page.keyboard.press('End');
  await page.keyboard.type('dor');
  await expect(name).toHaveValue('Theodor');
});
