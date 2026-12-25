import { expect, test } from '@playwright/test';
import { chooseOption, openPanel } from './helpers.js';

// The routine form (new and change): one dialog, plain schedule choices, inline errors. Runs in Chromium and WebKit.
test.describe.configure({ mode: 'serial' });

let botId;
const routinesOf = request => request.get(`/api/bots/${botId}/routines`).then(response => response.json());

async function plan(page, message) {
  await page.locator('#rtView [data-new]').click();
  await page.locator('#rtMessage').fill(message);
  await page.locator('#rtPreview').click();
  await expect(page.locator('#rtWhat')).toHaveValue(message);
}

test.beforeEach(async ({ request, page }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  botId = (await (await request.get('/api/bots')).json())[0].id;
  for (const routine of await routinesOf(request)) await request.delete(`/api/routines/${routine.id}`);
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openPanel(page);
});

// A reload of the list may still be on its way through a test's own route when the test ends.
test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));

test('create a daily routine, then change it to werktags', async ({ page, request }) => {
  await expect(page.locator('#rtView .rt-empty')).toHaveText(/Mit \+ legst du eine an/);
  await page.locator('#rtView [data-new]').click();
  await expect(page.getByRole('dialog', { name: 'Neue Routine' })).toBeVisible();
  await expect(page.locator('#rtPreview')).toBeDisabled();
  await expect(page.locator('#rtSave')).toHaveCount(0);
  // The example works without a connected mailbox.
  await expect(page.locator('#rtMessage')).toHaveAttribute('placeholder', /wie das Wetter wird/);
  await page.locator('#rtMessage').fill('Fasse mir jeden Morgen meine neuen Mails zusammen.');
  await page.locator('.rt-planner').screenshot({ path: test.info().outputPath('routine-chat.png') });
  await page.locator('#rtPreview').click();
  await expect(page.getByRole('dialog', { name: 'Routine prüfen' })).toBeVisible();
  await expect(page.locator('#rtTime')).toHaveValue('');
  await expect(page.locator('#rtTargetField')).toContainText('Ziel');
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhenError')).toHaveText('Wähle eine Uhrzeit.');
  expect(await routinesOf(request)).toEqual([]);
  await page.locator('#rtTime').fill('08:00');
  await expect(page.locator('#rtSentence')).toHaveText('Läuft jeden Tag um 8 Uhr.');
  await page.locator('#rtSave').click();
  const row = page.locator('#rtView .rt-row').first();
  await expect(row).toContainText('Täglich um 8 Uhr');
  await expect(row).toContainText('Fasse mir jeden Morgen'); // the name came from the first words
  expect((await routinesOf(request)).map(routine => routine.cron)).toEqual(['0 8 * * *']);

  await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Ändern' }).click();
  await expect(page.getByRole('dialog', { name: 'Routine ändern' })).toBeVisible();
  await expect(page.locator('#rtBot')).toHaveCount(0); // the Orbi cannot be moved: plain text
  await chooseOption(page, '#rtFreq', 'weekdays');
  await expect(page.locator('#rtSentence')).toHaveText('Läuft werktags um 8 Uhr.');
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtView .rt-row').first()).toContainText('Werktags um 8 Uhr');
  expect((await routinesOf(request)).map(routine => routine.cron)).toEqual(['0 8 * * 1-5']);
});

test('weekday chips show only for Wöchentlich; an empty name becomes the whole first sentence', async ({ page, request }) => {
  await plan(page, 'Jeden Tag um 21 Uhr lesen.');
  const chips = page.locator('.rt-form .rt-days');
  await expect(chips).toBeHidden(); // Täglich
  await chooseOption(page, '#rtFreq', 'weekly');
  await expect(chips).toBeVisible();
  await chips.getByRole('checkbox', { name: 'Montag' }).click();
  // The name stands in the middle of its button.
  const off = await chips.locator('> button').first().evaluate(button => {
    const range = document.createRange(), box = button.getBoundingClientRect();
    range.selectNodeContents(button);
    const text = range.getBoundingClientRect();
    return [text.left + text.width / 2 - box.left - box.width / 2, text.top + text.height / 2 - box.top - box.height / 2].map(Math.abs);
  });
  expect(Math.max(...off)).toBeLessThan(2);
  await chooseOption(page, '#rtFreq', 'monthly');
  await expect(chips).toBeHidden();
  await chooseOption(page, '#rtFreq', 'daily');
  // "8. Mai" and "z. B." do not end the first sentence; ". Danach" does.
  await page.locator('#rtWhat').fill('Erinnere mich am 8. Mai, z. B. abends 10 Minuten zu lesen. Danach Licht aus.');
  await page.locator('#rtTime').fill('21:00');
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtView .rt-row').first()).toContainText('Erinnere mich am 8. Mai, z. B. abends 10 Minuten zu lesen');
  expect((await routinesOf(request)).map(routine => [routine.name, routine.cron])).toEqual([['Erinnere mich am 8. Mai, z. B. abends 10 Minuten zu lesen', '0 21 * * *']]);
});

test('a routine that only a webhook starts shows its address and key, not a made-up schedule', async ({ page, request }) => {
  const created = await (await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Knopf gedrückt', instruction: 'Sag, dass der Knopf gedrückt wurde.', webhook: true } })).json();
  expect(created.cron).toBe('');
  await page.reload();
  await openPanel(page);
  const row = page.locator('#rtView .rt-row').first();
  await expect(row.locator('.rt-row-text small')).toHaveText('Startet per Webhook');
  await row.locator('.rt-row-text').click();
  // The page comes through 127.0.0.1 (like the Mac app's tunnel): no outside caller can reach that, so only the path and a hint.
  const address = row.locator('.rt-hook-row code').first();
  await expect(address).toHaveText(`/hooks/routines/${created.id}`);
  await expect(address).not.toContainText(/127\.0\.0\.1|localhost/);
  await expect(row.locator('.rt-hook-local')).toContainText('Internetadresse deines Servers');
  await expect(row.getByRole('button', { name: 'Pfad kopieren' })).toBeVisible();
  await expect(row.locator('.rt-hook-row code').nth(1)).toHaveText(`${created.webhookKey.slice(0, 4)}…${created.webhookKey.slice(-4)}`);
  await row.getByRole('button', { name: 'Schlüssel kopieren' }).click();
  await expect(row.locator('[data-copy-hook="key"]')).toContainText('Kopiert');
  await row.screenshot({ path: test.info().outputPath('routine-webhook.png') });
  // The change form keeps "no schedule" in plain words (the key itself is checked in crates/server/tests/end_to_end.rs).
  await row.getByRole('button', { name: 'Ändern' }).click();
  await expect(page.locator('#rtSentence')).toHaveText('Läuft nur, wenn der Webhook aufgerufen wird.');
  await page.locator('#rtSave').click();
  const [saved] = await routinesOf(request);
  expect([saved.cron, saved.webhookKey]).toEqual(['', created.webhookKey]); // saving kept the key
});

// A one-time routine that already ran shows "Erledigt". The list answer is staged as "ran, now off" while the
// routine still has its first moment (the clock cannot be fast-forwarded here); every PATCH reaches the real server.
async function finishedOnce(page, request) {
  const at = new Date(Date.now() + 2 * 86_400_000);
  const date = `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, '0')}-${String(at.getDate()).padStart(2, '0')}`;
  const created = await (await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Einmal', instruction: 'Sag einmal hallo.', at: `${date} 09:00` } })).json();
  await page.route(`**/api/bots/${botId}/routines`, async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const list = (await response.json()).map(item => item.id === created.id && item.onceAt === created.onceAt ? { ...item, enabled: false, lastRunAt: item.onceAt - 3_600_000, nextRunAt: null } : item);
    await route.fulfill({ response, json: list });
  });
  await page.reload();
  await openPanel(page);
  const row = page.locator('#rtView .rt-row').first();
  await expect(row.locator('.rt-pause')).toHaveText('Erledigt');
  return { created, row };
}

test('"Ändern" on a finished one-time routine only renames it; it is not switched back on', async ({ page, request }) => {
  const { created, row } = await finishedOnce(page, request);
  await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Ändern' }).click();
  await expect(page.locator('#rtSentence')).toContainText('Ist schon gelaufen');
  await page.locator('#rtName').fill('Einmal, umbenannt');
  const patch = page.waitForRequest(req => req.method() === 'PATCH' && req.url().includes(`/api/routines/${created.id}`));
  await page.locator('#rtSave').click();
  const body = (await patch).postDataJSON();
  expect(body.name).toBe('Einmal, umbenannt');
  expect(body).not.toHaveProperty('at');
  expect(body).not.toHaveProperty('enabled'); // the server keeps it off (the row's "Erledigt" after saving comes from the staged list, so the body is the proof)
  const [saved] = await routinesOf(request);
  expect([saved.name, saved.onceAt]).toEqual(['Einmal, umbenannt', created.onceAt]);
});

test('the switch of a finished one-time routine asks for a new time and turns it back on', async ({ page, request }) => {
  const { created, row } = await finishedOnce(page, request);
  await row.getByRole('switch', { name: 'Einmal mit neuem Zeitpunkt wieder einschalten' }).click();
  await expect(page.locator('.rt-form')).toBeVisible();
  await expect(page.locator('#rtSentence')).toContainText('Der alte Zeitpunkt ist vorbei. Läuft einmal');
  await page.locator('#rtTime').fill('10:30');
  const patch = page.waitForRequest(req => req.method() === 'PATCH' && req.url().includes(`/api/routines/${created.id}`));
  await page.locator('#rtSave').click();
  const body = (await patch).postDataJSON();
  expect(body.enabled).toBe(true);
  expect(body.at).toMatch(/ 10:30$/);
  await expect(row.locator('.rt-switch input')).toBeChecked();
  const [saved] = await routinesOf(request);
  expect(saved.enabled).toBe(true);
  expect(saved.nextRunAt).toBeGreaterThan(Date.now());
});

test('an empty "Was" shows the error inline and creates nothing', async ({ page, request }) => {
  await plan(page, 'Zähne putzen um 8 Uhr.');
  await page.locator('#rtWhat').clear();
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhatField small')).toHaveText('Schreib auf, was passieren soll.');
  await expect(page.locator('#rtWhat')).toBeFocused();
  expect(await routinesOf(request)).toEqual([]);
});

test('a one-time routine in the past is refused; Escape closes without saving', async ({ page, request }) => {
  await plan(page, 'Erinnere mich an den Zahnarzt.');
  await page.getByRole('tab', { name: 'Einmal' }).click();
  await page.locator('#rtTime').fill('09:30');
  await page.locator('#rtDate').fill('2020-01-01');
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhenError')).toHaveText('Der Zeitpunkt muss in der Zukunft liegen.');
  await page.keyboard.press('Escape');
  await expect(page.locator('.rt-form')).toHaveCount(0);
  expect(await routinesOf(request)).toEqual([]);
});

test('"Jetzt ausführen" starts one run and a second one is refused in plain words', async ({ page, request }) => {
  const created = await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Jetzt', instruction: 'Sag kurz hallo.', cron: '0 8 * * *' } });
  const routine = await created.json();
  await page.reload();
  await openPanel(page);
  const row = page.locator('#rtView .rt-row').first();
  await row.locator('.rt-row-text').click();
  await row.screenshot({ path: test.info().outputPath('routine-card.png') });
  const button = row.getByRole('button', { name: 'Jetzt ausführen' });
  await button.click();
  await expect(row.getByRole('button', { name: 'Gestartet' })).toBeDisabled();
  const runs = await (await request.get(`/api/routines/${routine.id}/runs`)).json();
  expect(runs.map(run => run.trigger)).toEqual(['manual']);
  expect((await routinesOf(request))[0].lastRunAt).toBeNull();
  await expect(row.locator('.rt-details > small').first()).toContainText('Zuletzt heute', { timeout: 5000 }); // the run counts, though lastRunAt stays
  await expect(page.locator('#chatFeed .chat-system').first()).toContainText('Routine gestartet · Jetzt'); // a run, not "Erstellt"
  // A run that is still going is refused with the plain reason (the server answer is staged here).
  await page.route('**/api/routines/*/run', route => route.fulfill({ status: 409, contentType: 'application/json', body: JSON.stringify({ error: 'x', code: 'routine_running' }) }));
  await expect(button).toBeEnabled({ timeout: 5000 });
  await button.click();
  await expect(page.locator('#toast')).toContainText('läuft gerade schon');
});

// ADR 21: "Ziel" is only there for an Orbi in a group; the card names the group and the group shows the routine, not "Du".
test('a routine can be aimed at a group of its Orbi', async ({ page, request }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'Zielorbi', harness: 'claude' } })).json();
  let group;
  try {
    for (const old of await (await request.get('/api/groups')).json()) await request.delete(`/api/groups/${old.id}`); // left by other specs
    await page.reload();
    await openPanel(page);
    await page.evaluate(async () => { (await import('/assets/routines.js')).openRoutineEditor(); });
    await expect(page.locator('#rtTargetField')).toBeHidden();
    await page.keyboard.press('Escape');
    group = await (await request.post('/api/groups', { data: { name: 'Zielteam', members: [botId, other.id] } })).json();
    await page.reload();
    await openPanel(page);
    await plan(page, 'Besprecht den Tag um 9 Uhr.');
    await page.locator('#rtWhat').fill('Besprecht den Tag.');
    await expect(page.locator('#rtTargetField')).toContainText('Ziel');
    await chooseOption(page, '#rtTarget', group.id);
    // Another Orbi brings its own choices.
    await chooseOption(page, '#rtBot', other.id);
    await expect(page.locator('#rtTarget')).toContainText('Chat mit Zielorbi');
    await chooseOption(page, '#rtBot', botId);
    await chooseOption(page, '#rtTarget', group.id);
    await page.waitForTimeout(400); // the list has faded out
    await page.screenshot({ path: test.info().outputPath('routine-target.png') });
    await page.locator('#rtSave').click();
    const row = page.locator('#rtView .rt-row').first();
    await expect(row).toContainText('Gruppe Zielteam');
    await row.screenshot({ path: test.info().outputPath('routine-group-card.png') });
    const [routine] = await routinesOf(request);
    expect(routine.groupId).toBe(group.id);

    // No program runs here: paused Orbis keep the discussion open, so a second run is refused.
    for (const id of [botId, other.id]) await request.post(`/api/bots/${id}/pause`, { data: { paused: true } });
    expect((await request.post(`/api/routines/${routine.id}/run`)).status()).toBe(200);
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatName')).toHaveText('Zielteam');
    await expect(page.locator('#chatFeed .chat-system')).toContainText('Routine · Besprecht den Tag');
    await expect(page.locator('#chatFeed .chat-run.from-bot .chat-bubble')).toHaveText('Besprecht den Tag.');
    await expect(page.locator('#chatFeed .from-user')).toHaveCount(0);
    await page.waitForTimeout(400); // the message has faded in
    await page.screenshot({ path: test.info().outputPath('routine-group.png') });
    await request.post(`/api/groups/${group.id}/stop`);
    const [run] = await (await request.get(`/api/routines/${routine.id}/runs`)).json();
    expect(run.status).toBe('stopped');

    // Back to its own chat.
    await page.goto(`/#bot=${botId}`);
    await openPanel(page);
    await row.locator('.rt-row-text').click();
    await row.getByRole('button', { name: 'Ändern' }).click();
    await chooseOption(page, '#rtTarget', '');
    await page.locator('#rtSave').click();
    await expect(row).not.toContainText('Zielteam');
    expect((await routinesOf(request))[0].groupId).toBeNull();
  } finally {
    if (group) await request.delete(`/api/groups/${group.id}`);
    await request.post(`/api/bots/${botId}/pause`, { data: { paused: false } });
    await request.delete(`/api/bots/${other.id}`);
  }
});

// Nutzertest step 8 (w5): "Neue Routine" from a group chat lets a member of the group ask and aims the draft at the group.
test('a new routine opened in a group chat is aimed at that group', async ({ page, request }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'Gruppenorbi', harness: 'claude' } })).json();
  const third = await (await request.post('/api/bots', { data: { name: 'Drittorbi', harness: 'claude' } })).json();
  let group;
  try {
    for (const old of await (await request.get('/api/groups')).json()) await request.delete(`/api/groups/${old.id}`); // left by other specs
    // The main Orbi is not a member: a member asks instead.
    const made = await request.post('/api/groups', { data: { name: 'Rückblickteam', members: [other.id, third.id] } });
    expect(made.ok(), await made.text()).toBeTruthy();
    group = await made.json();
    await page.goto(`/#group=${group.id}`);
    await page.reload(); // the group came after the page loaded
    await expect(page.locator('#chatName')).toHaveText('Rückblickteam');
    await page.locator('#sbNew').click();
    await page.locator('#sbNewMenu [data-key="routine"]').click();
    await expect(page.locator('.rt-question b')).toHaveText('Gruppenorbi');
    await page.locator('#rtMessage').fill('Jeden Freitag um 17 Uhr schreibt ihr einen kurzen Wochenrückblick.');
    await page.locator('#rtPreview').click();
    await expect(page.getByRole('dialog', { name: 'Routine prüfen' })).toBeVisible();
    await expect.poll(() => page.locator('#rtBot').evaluate(el => el.value)).toBe(other.id);
    await expect.poll(() => page.locator('#rtTarget').evaluate(el => el.value)).toBe(group.id);
    await page.waitForTimeout(400); // the dialog has faded in
    await page.screenshot({ path: test.info().outputPath('routine-from-group.png') });
    // "Zurück" keeps the user's own choice of the direct chat.
    await chooseOption(page, '#rtTarget', '');
    await page.locator('#rtChat').click();
    await page.locator('#rtPreview').click();
    await expect.poll(() => page.locator('#rtTarget').evaluate(el => el.value)).toBe('');
    await page.keyboard.press('Escape');
    await expect(page.locator('.rt-planner')).toHaveCount(0);
    // The overview "Alle Routinen" is global: its "Neue Routine" stays with the main Orbi, even with a group chat behind it.
    const main = (await (await request.get('/api/bots')).json()).find(bot => bot.primary);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines')));
    await page.locator('.rt-overview [data-new]').click();
    await expect(page.locator('.rt-question b')).toHaveText(main.name);
    await page.locator('#rtMessage').fill('Jeden Freitag um 17 Uhr ein kurzer Wochenrückblick.');
    await page.locator('#rtPreview').click();
    await expect(page.getByRole('dialog', { name: 'Routine prüfen' })).toBeVisible();
    await expect(page.locator('#rtTargetField')).toContainText(`Chat mit ${main.name}`); // the main Orbi is no member: no group to aim at
    await expect(page.locator('#rtTargetField')).not.toContainText('Rückblickteam');
    await expect.poll(() => page.locator('#rtBot').evaluate(el => el.value)).toBe(main.id);
    await page.keyboard.press('Escape');
  } finally {
    if (group) await request.delete(`/api/groups/${group.id}`);
    for (const id of [other.id, third.id]) await request.delete(`/api/bots/${id}`);
  }
});

test('a named date becomes one run on that day, what cannot be read stays open', async ({ page, request }) => {
  await page.clock.setFixedTime(new Date(2030, 11, 24, 12));
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openPanel(page);
  const cases = [
    ['Erinnere mich am 31. Dezember um 23 Uhr an das Feuerwerk', 'once', '2030-12-31'],
    ['Erinnere mich am Montag um 9 Uhr', 'once', '2030-12-30'],
    ['Remind me on January 2 at 9 am', 'once', '2031-01-02'],
    ['Erinnere mich nächste Woche um 9 Uhr', 'once', ''],
    ['Jeden Freitag um 9 Uhr', 'repeat', null],
  ];
  for (const [message, kind, date] of cases) {
    await plan(page, message);
    await expect(page.locator('.rt-form [data-part="once"]')).toBeVisible({ visible: kind === 'once' });
    if (date !== null) await expect(page.locator('#rtDate')).toHaveValue(date);
    await expect(page.locator('#rtSentence')).toContainText(date === '' ? 'Wähle Datum und Uhrzeit.' : kind === 'once' ? 'Läuft einmal' : 'Läuft jeden Freitag');
    await page.keyboard.press('Escape');
    await expect(page.locator('.rt-form')).toHaveCount(0);
  }
  expect(await routinesOf(request)).toEqual([]);
});
