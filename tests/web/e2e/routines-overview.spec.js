import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';
import { shot } from './helpers/shots.js';

test.beforeEach(async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

test('New menu and search both start a local planning chat without sending anything', async ({ page }) => {
  const writes = [];
  page.on('request', request => {
    if (request.method() === 'POST' && /\/(messages|routines|chat)(\?|$)/.test(request.url())) writes.push(request.url());
  });
  await page.locator('#chatInput').fill('Mein anderer Entwurf');
  await page.locator('#sbNew').click();
  await page.locator('#sbNewMenu [data-key="routine"]').click();
  await expect(page.locator('#rtMessage')).toBeFocused();
  await page.locator('#rtMessage').fill('Morgen um 16:30 die Pflanzen gießen.');
  await page.locator('#rtMessage').press('Enter');
  await expect(page.locator('#rtSentence')).toHaveText('Läuft einmal morgen um 16:30 Uhr.');
  await page.keyboard.press('Escape');
  await motionDone(page);
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Neue Routine');
  await page.locator('.search-hit', { hasText: 'Neue Routine' }).click();
  await expect(page.locator('#rtMessage')).toBeFocused();
  await page.locator('#rtMessage').fill('Montags und freitags um 7:45 meine Termine zusammenfassen.');
  await page.locator('#rtPreview').click();
  await expect(page.locator('#rtSentence')).toHaveText('Läuft montags und freitags um 7:45 Uhr.');
  await page.locator('.rt-summary').screenshot({ path: test.info().outputPath('routine-summary.png') });
  await page.keyboard.press('Escape');
  await expect(page.locator('#chatInput')).toHaveValue('Mein anderer Entwurf');
  expect(writes).toEqual([]);
});

test('all routines from search: inspect, pause, edit and create across Orbis without switching chat', async ({ page, request }) => {
  const [first] = await (await request.get('/api/bots')).json();
  const other = await (await request.post('/api/bots', { data: { name: 'Wochenplaner', harness: 'claude' } })).json();
  const make = async (bot, name) => (await request.post(`/api/bots/${bot.id}/routines`, { data: { name, instruction: 'Fasse alle offenen Aufgaben zusammen.', cron: '15 9 * * 1-5' } })).json();
  const own = await make(first, 'Meine Aufgaben');
  try {
    const remote = await make(other, 'Wochenüberblick');
    await page.goto(`/#bot=${first.id}`);
    await expect(page.locator('#chatName')).toHaveText(first.name);
    await page.locator('#chatInput').fill('Später senden');
    await page.keyboard.press('ControlOrMeta+k');
    await page.locator('#globalSearchInput').fill('Alle Routinen');
    await page.locator('.search-hit', { hasText: 'Alle Routinen' }).click();
    const view = page.getByRole('dialog', { name: 'Alle Routinen' });
    const row = view.locator(`[data-routine="${remote.id}"]`);
    await expect(view.locator(`[data-routine="${own.id}"]`)).toContainText(first.name);
    await expect(row).toContainText(other.name);
    await expect(row.locator('.rt-next')).toContainText('Nächster Lauf');
    await expect(row.locator('.rt-switch input')).toBeChecked();
    await expect(row.locator('.rt-pause')).toHaveCount(0);
    await row.locator('.rt-row-text').click();
    await view.screenshot({ path: test.info().outputPath('all-routines.png') });
    await row.locator('[data-history]').click();
    await expect(page.getByRole('dialog', { name: 'Verlauf: Wochenüberblick' })).toContainText('Noch nicht gelaufen');
    await page.keyboard.press('Escape');
    await row.getByRole('switch').click();
    await expect(row.locator('.rt-pause')).toHaveText('Pausiert');
    await expect(row.locator('.rt-next')).toHaveCount(0);
    await row.getByRole('switch').click();
    await expect(row.locator('.rt-switch input')).toBeChecked();
    await expect(row.locator('.rt-pause')).toHaveCount(0);
    await row.locator('[data-change]').click();
    await page.locator('#rtName').fill('Neue Woche');
    const patch = page.waitForRequest(req => req.method() === 'PATCH' && req.url().endsWith(`/routines/${remote.id}`));
    await page.locator('#rtSave').click();
    expect((await patch).postDataJSON()).toEqual({ name: 'Neue Woche' }); // resending an unchanged schedule would revoke a grant
    await expect(row).toContainText('Neue Woche');
    await view.locator('[data-new]').click();
    await page.locator('#rtMessage').fill('Werktags um 6 Uhr den Wetterbericht holen.');
    await page.locator('#rtPreview').click();
    await expect(page.locator('#rtSentence')).toHaveText('Läuft werktags um 6 Uhr.');
    await page.locator('#rtName').fill('Wetterbericht');
    const creation = page.waitForResponse(res => res.request().method() === 'POST' && res.url().endsWith(`/bots/${first.id}/routines`));
    await page.locator('#rtSave').click();
    const saved = await (await creation).json();
    try {
      expect(saved.cron).toBe('0 6 * * 1-5');
      await expect(view.locator(`[data-routine="${saved.id}"]`)).toContainText('Wetterbericht');
      await expect(page.locator('#chatInput')).toHaveValue('Später senden');
      await expect(page.locator('#chatName')).toHaveText(first.name);
    } finally { await request.delete(`/api/routines/${saved.id}`); }
  } finally {
    await request.delete(`/api/routines/${own.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});

test('a partial overview offers retry, lists purchase limits and revokes only after confirmation', async ({ page, request }) => {
  const [first] = await (await request.get('/api/bots')).json();
  const other = await (await request.post('/api/bots', { data: { name: 'Einkaufshelfer', harness: 'claude' } })).json();
  try {
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    let offline = true, revoked = false;
    const grant = { routineId: 'coffee', state: 'active', perOrderCents: 1500, perMonthCents: 4500, expiresAt: Date.now() + 86400000 };
    await page.route(`**/api/bots/${other.id}/routines`, route => offline ? route.fulfill({ status: 503, json: { error: 'offline' } }) : route.fulfill({ json: [{ id: 'coffee', botId: other.id, name: 'Kaffee', instruction: 'Kaffee bestellen', cron: '0 9 1 * *', enabled: true, grant: revoked ? null : grant }] }));
    await page.route('**/api/routines/coffee/grant', route => {
      revoked = route.request().method() === 'DELETE';
      return route.fulfill({ json: { ok: true } });
    });
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines')));
    await expect(page.locator('#rtAll [role="alert"]')).toContainText(other.name);
    await expect(page.locator('#rtAll .rt-empty')).toHaveCount(0);
    offline = false;
    await page.locator('#rtAll [data-retry]').click();
    const row = page.locator('#rtAll [data-routine="coffee"]');
    await row.locator('.rt-row-text').click();
    await expect(row.locator('.rt-grant')).toContainText('15,00 € pro Kauf, 45,00 € im Monat');
    await row.locator('[data-revoke]').click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Abbrechen' }).click();
    expect(revoked).toBe(false);
    await page.locator('.rt-overview [data-limits]').click();
    const limits = page.locator('#settingsWindow [data-anchor="limits"]');
    await expect(limits).toContainText('Kaffee');
    await expect(limits).toContainText(other.name);
    await expect(limits).not.toContainText(`Kaffee · ${first.name}`);
    await limits.locator('[data-revoke-grant="coffee"]').click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Widerrufen' }).click();
    await expect(limits).not.toContainText('Kaffee');
    expect(revoked).toBe(true);
  } finally { await request.delete(`/api/bots/${other.id}`); }
});

// A new limit the Orbi asked for waits for "Erlauben"; until then the old one still pays. Both must be visible, at the
// routine and centrally, or the user believes purchases are off while they are not.
const coffee = (botId, grants) => ({ id: 'coffee', botId, name: 'Kaffee', instruction: 'Kaffee bestellen', cron: '0 9 1 * *', enabled: true, ...grants });
const active = { id: 'g1', routineId: 'coffee', state: 'active', perOrderCents: 1500, perMonthCents: 4500, expiresAt: Date.now() + 86400000 };
const waiting = { id: 'g2', routineId: 'coffee', state: 'pending', perOrderCents: 2500, perMonthCents: 6000, expiresAt: Date.now() + 900000 };

test('a limit that still pays stays visible next to a new one that waits for Allow', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  await page.route(`**/api/bots/${bot.id}/routines`, route => route.fulfill({ json: [coffee(bot.id, { grant: active, pendingGrant: waiting })] }));
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines')));
  const row = page.locator('#rtAll [data-routine="coffee"]');
  await row.locator('.rt-row-text').click();
  await expect(row.locator('.rt-grant[data-grant="active"]')).toContainText('Darf kaufen: bis 15,00 € pro Kauf, 45,00 € im Monat');
  await expect(row.locator('.rt-grant[data-grant="pending"]')).toHaveText('Neues Limit wartet auf Erlauben: bis 25,00 € pro Kauf, 60,00 € im Monat. Bis dahin gilt das bisherige.');
  await expect(row.locator('[data-revoke]')).toBeVisible();
  await motionDone(page);
  await shot(page, 'routine-limits-active-and-pending', { locator: row });
  await page.locator('.rt-overview [data-limits]').click();
  const limits = page.locator('#settingsWindow [data-anchor="limits"]');
  await expect(limits).toContainText('Darf kaufen: bis 15,00 € pro Kauf');
  await expect(limits).toContainText('Neues Limit wartet auf Erlauben: bis 25,00 € pro Kauf');
  await expect(limits.locator('[data-revoke-grant="coffee"]')).toHaveCount(1);
  await motionDone(page);
  await shot(page, 'settings-limits-active-and-pending');
  // A waiting request alone says what it waits for, and can be revoked too.
  await page.unroute(`**/api/bots/${bot.id}/routines`);
  await page.route(`**/api/bots/${bot.id}/routines`, route => route.fulfill({ json: [coffee(bot.id, { grant: null, pendingGrant: waiting })] }));
  await page.reload(); // the open Approvals page comes back by itself (settings.js LANGUAGE_RETURN)
  await expect(limits).toContainText('Wartet auf Erlauben: bis 25,00 € pro Kauf, 60,00 € im Monat');
  await expect(limits).not.toContainText('Darf kaufen');
  await expect(limits.locator('[data-revoke-grant="coffee"]')).toHaveCount(1);
});

test('Approvals restored right after a reload lists the limits once the Orbis are known, not "none"', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  await page.route(`**/api/bots/${bot.id}/routines`, route => route.fulfill({ json: [coffee(bot.id, { grant: active, pendingGrant: null })] }));
  // The page is kept over a reload (settings.js LANGUAGE_RETURN); the first server state comes late.
  await page.evaluate(() => sessionStorage.setItem('orbit.settings.language-return', JSON.stringify({ page: 'security', scroll: 0, at: Date.now() })));
  let held = 0;
  await page.route('**/api/state', async route => {
    if (held++ === 0) await new Promise(resolve => setTimeout(resolve, 1500));
    return route.continue();
  });
  await page.reload();
  const limits = page.locator('#settingsWindow [data-anchor="limits"]');
  await expect(limits).toContainText('Kaffee');
  await expect(limits).toContainText('Darf kaufen: bis 15,00 € pro Kauf');
  await expect(limits).not.toContainText('Keine Kauflimits');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await shot(page, 'settings-limits-after-reload');
});

test('Wissen restored right after a reload lists the Orbis once they are known', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  await page.evaluate(() => sessionStorage.setItem('orbit.settings.language-return', JSON.stringify({ page: 'knowledge', scroll: 0, at: Date.now() })));
  let held = 0;
  await page.route('**/api/state', async route => {
    if (held++ === 0) await new Promise(resolve => setTimeout(resolve, 1500));
    return route.continue();
  });
  await page.reload();
  await expect(page.locator(`#settingsWindow [data-memory-bot="${bot.id}"]`)).toBeVisible();
});
