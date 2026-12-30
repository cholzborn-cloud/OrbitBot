// Settings → Wissen, the upkeep of the memory (ADR 41): the switch is on by default, and "Aussortiert" lists what went
// and brings it back. The routes are mocked here; the real run is crates/server/tests/memory_care.rs.
import { expect, test } from '@playwright/test';

const DAY = 24 * 60 * 60 * 1000;
const entry = (id, more) => ({
  id, bot: 'b1', name: 'Mila', text: '- 2026-12-01: Flug nach Rom gesucht', replacement: '- 2026-12-03: Flug nach Rom gebucht', reason: 'outdated',
  removedAt: Date.now() - DAY, expiresAt: Date.now() + 29 * DAY, ...more,
});
const ENTRIES = [
  entry(1),
  entry(2, { bot: null, name: null, reason: 'duplicate', replacement: '- Der Drucker heißt Brother', text: '- Der Drucker heißt Brother', expiresAt: Date.now() + DAY / 2 }),
];

async function openKnowledge(page, request, settings = {}) {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test', ...settings } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#sbProfile').click();
  await page.locator('#sbProfileMenu [data-key="profile"]').click();
  await page.locator('.st-nav').getByRole('button', { name: /^(Wissen|Knowledge)$/ }).click();
  await expect(page.locator('#settingsContent h1')).toHaveText(/^(Wissen|Knowledge)$/);
}

test('the upkeep has no switch of its own: "Proaktiv" switches it', async ({ page, request }) => {
  await openKnowledge(page, request);
  await expect(page.locator('#settingsContent input[data-toggle="memoryCare"]')).toHaveCount(0);
  await page.locator('.st-nav').getByRole('button', { name: /^(Allgemein|General)$/ }).click();
  const toggle = page.locator('#settingsContent input[data-toggle="checkin.enabled"]');
  await expect(toggle).toBeEnabled();
  const before = await toggle.isChecked();
  await toggle.evaluate(input => input.click());
  await expect(toggle).toBeChecked({ checked: !before });
  await expect.poll(async () => (await (await request.get('/api/checkin')).json()).enabled).toBe(!before);
  await toggle.evaluate(input => input.click());
  await request.put('/api/checkin', { data: { enabled: before } });
});

test('removed entries are listed and one comes back', async ({ page, request }) => {
  let entries = ENTRIES;
  await page.route('**/api/memory/trash', route => route.fulfill({ json: { entries } }));
  await page.route('**/api/memory/trash/*/restore', route => {
    entries = entries.filter(item => !route.request().url().includes(`/trash/${item.id}/`));
    return route.fulfill({ json: { entries } });
  });
  await openKnowledge(page, request);
  await page.locator('#settingsContent [data-action="memory-trash"]').click();
  const dialog = page.getByRole('dialog', { name: 'Aussortiert' });
  const rows = dialog.locator('.st-row');
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText('Flug nach Rom gesucht');
  await expect(rows.first()).toContainText('Mila · Erledigt · noch 29 Tage');
  await expect(rows.first()).toContainText('Dafür steht jetzt: 2026-12-03: Flug nach Rom gebucht');
  await expect(rows.last()).toContainText('Über dich · Doppelt · noch 1 Tag');
  await rows.first().getByRole('button', { name: 'Zurückholen' }).click();
  await expect(rows).toHaveCount(1);
  await rows.first().getByRole('button', { name: 'Zurückholen' }).click();
  await expect(dialog).toContainText('Noch nichts aussortiert.');
});

test('a working Orbi is explained and the entry stays', async ({ page, request }) => {
  await page.route('**/api/memory/trash', route => route.fulfill({ json: { entries: ENTRIES } }));
  await page.route('**/api/memory/trash/*/restore', route => route.fulfill({ status: 409, json: { code: 'memory_busy', error: 'Der Orbi arbeitet gerade. Versuch es gleich noch einmal.' } }));
  await openKnowledge(page, request);
  await page.locator('#settingsContent [data-action="memory-trash"]').click();
  const dialog = page.getByRole('dialog', { name: 'Aussortiert' });
  const restore = dialog.getByRole('button', { name: 'Zurückholen' }).first();
  await restore.click();
  await expect(page.getByText('Der Orbi arbeitet gerade. Versuch es gleich noch einmal.')).toBeVisible();
  await expect(restore).toBeEnabled();
  await expect(dialog.locator('.st-row')).toHaveCount(2);
});

test('a removed entry can be deleted for good', async ({ page, request }) => {
  let entries = ENTRIES;
  const deleted = [];
  await page.route('**/api/memory/trash', route => route.fulfill({ json: { entries } }));
  await page.route('**/api/memory/trash/*', route => {
    deleted.push(`${route.request().method()} ${new URL(route.request().url()).pathname}`);
    entries = entries.filter(item => !route.request().url().endsWith(`/trash/${item.id}`));
    return route.fulfill({ json: { entries } });
  });
  await openKnowledge(page, request);
  await page.locator('#settingsContent [data-action="memory-trash"]').click();
  const dialog = page.getByRole('dialog', { name: 'Aussortiert' });
  const sure = page.getByRole('alertdialog', { name: 'Endgültig löschen?' });
  await dialog.getByRole('button', { name: 'Löschen' }).first().click();
  await sure.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(dialog.locator('.st-row')).toHaveCount(2);
  await expect(dialog.getByRole('button', { name: 'Löschen' }).first()).toBeFocused();
  expect(deleted).toEqual([]);
  await dialog.getByRole('button', { name: 'Löschen' }).first().click();
  await sure.getByRole('button', { name: 'Löschen' }).click();
  await expect(dialog.locator('.st-row')).toHaveCount(1);
  await expect(dialog).toBeFocused(); // the pressed button is gone: the keyboard stays in the dialog
  expect(deleted).toEqual(['DELETE /api/memory/trash/1']);
});

// Pictures for the review, both themes.
for (const theme of ['dark', 'light']) {
  test(`pictures ${theme}`, async ({ page, request }) => {
    test.skip(!process.env.MEMORY_SHOTS, 'only for the pictures');
    await page.route('**/api/memory/trash', route => route.fulfill({ json: { entries: ENTRIES } }));
    await openKnowledge(page, request, { theme });
    // A late repaint of the page replaces the row under the scroll.
    await expect(async () => page.locator('#settingsContent [data-action="memory-trash"]').scrollIntoViewIfNeeded({ timeout: 2000 })).toPass();
    await page.screenshot({ path: `${process.env.MEMORY_SHOTS}/wissen-${theme}.png` });
    await page.locator('#settingsContent [data-action="memory-trash"]').click();
    await expect(page.getByRole('dialog', { name: 'Aussortiert' }).locator('.st-row')).toHaveCount(2);
    await page.waitForTimeout(800); // the window fades in
    await page.screenshot({ path: `${process.env.MEMORY_SHOTS}/aussortiert-${theme}.png` });
    await request.put('/api/settings', { data: { theme: 'dark' } });
  });
}
