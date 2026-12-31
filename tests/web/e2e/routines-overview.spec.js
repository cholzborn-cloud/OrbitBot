import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';
import { shot } from './helpers/shots.js';

test.beforeEach(async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

test('all routines from search: inspect, pause and edit across Orbis without switching chat', async ({ page, request }) => {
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
    await expect(page.locator('#chatInput')).toHaveValue('Später senden');
    await expect(page.locator('#chatName')).toHaveText(first.name);
  } finally {
    await request.delete(`/api/routines/${own.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});

test('the open overview follows a renamed Orbi, a deleted group and a deleted Orbi', async ({ page, request }) => {
  const bots = [];
  for (const name of ['Folgea', 'Folgeb']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
  const group = await (await request.post('/api/groups', { data: { name: 'Folgegruppe', members: bots.map(bot => bot.id) } })).json();
  try {
    const made = await (await request.post(`/api/bots/${bots[0].id}/routines`, { data: { name: 'Folgelauf', instruction: 'Hallo', cron: '15 9 * * *', groupId: group.id } })).json();
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines', { detail: {}, cancelable: true })));
    const row = page.locator(`#rtAll [data-routine="${made.id}"]`);
    await expect(row).toContainText('Folgea');
    await expect(row).toContainText('Gruppe Folgegruppe');
    await expect.poll(async () => (await (await request.get('/api/bots')).json()).some(bot => bot.working)).toBe(false); // a run that ends reads the list anyway
    await request.patch(`/api/bots/${bots[0].id}`, { data: { name: 'Folgeneu' } });
    await expect(row).toContainText('Folgeneu');
    await request.delete(`/api/groups/${group.id}`);
    await expect(row).not.toContainText('Folgegruppe');
    await request.delete(`/api/bots/${bots[0].id}`);
    await expect(row).toHaveCount(0);
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});

test('a change of an Orbi while the list still loads does not say "no routines"', async ({ page, request }) => {
  const [first] = await (await request.get('/api/bots')).json();
  const other = await (await request.post('/api/bots', { data: { name: 'Ladea', harness: 'claude' } })).json();
  let release;
  const held = new Promise(resolve => { release = resolve; });
  try {
    await expect(page.locator('.sb-row', { hasText: 'Ladea' })).toBeVisible();
    await page.route(`**/api/bots/${first.id}/routines`, async route => { await held; await route.fallback(); });
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines', { detail: {}, cancelable: true })));
    await expect(page.locator('#rtAll')).toContainText('Routinen werden geladen');
    await request.patch(`/api/bots/${other.id}`, { data: { name: 'Ladeneu' } });
    await expect(page.locator('.sb-row', { hasText: 'Ladeneu' })).toBeVisible();
    await expect(page.locator('#rtAll')).toContainText('Routinen werden geladen');
    release();
    await expect(page.locator('#rtAll')).not.toContainText('Routinen werden geladen');
  } finally {
    release();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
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
    // The end of the new Orbi's greeting reads the list too: it would take the button away before the press.
    await expect.poll(async () => (await (await request.get('/api/bots')).json()).some(bot => bot.working)).toBe(false);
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
  await page.evaluate(() => sessionStorage.setItem('orbit.settings.language-return', JSON.stringify({ page: 'security', scroll: 0, open: ['limits'], at: Date.now() })));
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

// The chat keeps a routine's start as "name: order" (cron.rs). A name with a time in it must not end at its colon.
test('the start line of a routine names it whole, also with a time such as 7:45 in the name', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const message = { id: 900301, botId: bot.id, role: 'routine', text: 'Montags um 7:45 Termine: Fasse meine Termine zusammen.', at: Date.now(), status: 'done', attachments: [], reactions: [] };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: [message] }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await page.reload();
  await expect(page.locator('.chat-system b')).toHaveText('Montags um 7:45 Termine');
});

// The day chip stands before the first row of its day, also a quiet system line: "Heute" under a line of today read as if
// that line were older. A day with only quiet lines has its chip too, and older messages loaded later add no second one.
test('the day chip stands before the quiet lines of its day, once per day, also after loading older messages', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const noon = new Date(); noon.setHours(12, 0, 0, 0);
  const at = (daysAgo, minutes) => noon.getTime() - daysAgo * 86_400_000 + minutes * 60_000;
  const message = (id, role, text, when) => ({ id, botId: bot.id, role, text, at: when, status: 'done', attachments: [], reactions: [] });
  // A full page (200) says there may be older ones: yesterday one quiet line, today a quiet line first, then bubbles.
  const newest = [
    message(1000, 'routine', 'Gestern Abend: Aufräumen.', at(1, 0)),
    message(1001, 'routine', 'Heute früh: Termine.', at(0, -60)),
    ...Array.from({ length: 198 }, (_, i) => message(1002 + i, i % 2 ? 'bot' : 'user', `Nachricht ${i}`, at(0, i / 10))),
  ];
  const older = [message(998, 'routine', 'Vorgestern: Blumen.', at(2, 0)), message(999, 'routine', 'Gestern früh: Post.', at(1, -60))];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() !== 'GET') return route.continue();
    return route.fulfill({ json: new URL(route.request().url()).searchParams.has('before') ? older : newest });
  });
  await page.goto(`/#bot=${bot.id}`);
  await page.reload();
  const rows = () => page.locator('#chatColumn').locator('.chat-time, .chat-system b').allTextContents();
  await expect.poll(rows).toEqual(['Gestern', 'Gestern Abend', 'Heute', 'Heute früh']);
  // Not click(): it scrolls to the button, and the chat then loads the older messages by itself. A list that comes in at
  // that moment (the live stream just opened) starts over, with the button: press it again, as a user does.
  const more = page.locator('#chatColumn [data-load-more]');
  await expect(async () => {
    if (await more.count()) await more.dispatchEvent('click', undefined, { timeout: 500 });
    await expect.poll(rows, { timeout: 1500 }).toEqual([expect.not.stringMatching(/^(Heute|Gestern)/), 'Vorgestern', 'Gestern', 'Gestern früh', 'Gestern Abend', 'Heute', 'Heute früh']);
  }).toPass({ timeout: 15_000 });
});

for (const [language, words] of Object.entries({
  de: { all: 'Alle Routinen', run: 'Jetzt ausführen', told: 'Die Orbis dieser Gruppe sind pausiert', history: 'Verlauf: Runde', skipped: 'Übersprungen', why: 'Alle Orbis der Gruppe waren pausiert.' },
  en: { all: 'All routines', run: 'Run now', told: 'the Orbis of this group are paused', history: 'History: Runde', skipped: 'Skipped', why: 'All Orbis of the group were paused.' },
})) {
  test(`a group routine whose Orbis are all paused says so (${language})`, async ({ page, request }) => {
    const [first] = await (await request.get('/api/bots')).json();
    const other = await (await request.post('/api/bots', { data: { name: `Pause ${language}`, harness: 'claude' } })).json();
    const group = await (await request.post('/api/groups', { data: { name: 'Pausengruppe', members: [first.id, other.id] } })).json();
    const pause = paused => Promise.all([first, other].map(bot => request.post(`/api/bots/${bot.id}/pause`, { data: { paused } })));
    try {
      await request.put('/api/settings', { data: { language } });
      await pause(true);
      const routine = await (await request.post(`/api/bots/${other.id}/routines`, { data: { name: 'Runde', instruction: 'Los', cron: '15 9 * * 1-5', groupId: group.id } })).json();
      // The page loads itself again when the language changes, and WebKit ends the reload that comes in its way.
      await expect(() => page.reload()).toPass();
      await expect(page.locator('#connection')).toHaveText(/Live/);
      await page.keyboard.press('ControlOrMeta+k');
      await page.locator('#globalSearchInput').fill(words.all);
      await page.locator('.search-hit', { hasText: words.all }).click();
      const row = page.getByRole('dialog', { name: words.all }).locator(`[data-routine="${routine.id}"]`);
      await row.locator('.rt-row-text').click();
      await row.getByRole('button', { name: words.run }).click();
      await expect(page.getByText(words.told)).toBeVisible();
      await shot(page, `routine-pausiert-meldung-${language}`);
      await row.locator('[data-history]').click();
      const history = page.getByRole('dialog', { name: words.history });
      await expect(history.locator('.rt-run-row')).toHaveCount(1);
      await expect(history).toContainText(words.skipped);
      await expect(history).toContainText(words.why);
      await shot(page, `routine-pausiert-verlauf-${language}`);
    } finally {
      await request.put('/api/settings', { data: { language: 'de' } });
      await pause(false);
      await request.delete(`/api/groups/${group.id}`);
      await request.delete(`/api/bots/${other.id}`);
    }
  });
}
