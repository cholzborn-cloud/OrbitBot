import { expect, test } from '@playwright/test';
import { chooseOption, openRoutines } from './helpers.js';

// The routine form ("Routine ändern", reached from "Alle Routinen"): one dialog, plain schedule choices, inline errors. Runs in Chromium and WebKit.
test.describe.configure({ mode: 'serial' });

let botId;
const routinesOf = request => request.get(`/api/bots/${botId}/routines`).then(response => response.json());

const rowOf = (page, id) => page.locator(`#rtAll [data-routine="${id}"]`);
/** A routine as the chat would have made it. */
const make = async (request, data = {}) => (await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Probe', instruction: 'Sag kurz hallo.', cron: '0 8 * * *', ...data } })).json();
/** "Alle Routinen" → open the card → "Ändern". */
async function change(page, id) {
  await openRoutines(page);
  const row = rowOf(page, id);
  if (!await row.locator('.rt-details').count()) await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Ändern' }).click();
  await expect(page.locator('#rtWhat')).toBeVisible();
}

test.beforeEach(async ({ request, page }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  botId = (await (await request.get('/api/bots')).json())[0].id;
  for (const routine of await routinesOf(request)) await request.delete(`/api/routines/${routine.id}`);
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

// A reload of the list may still be on its way through a test's own route when the test ends.
test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));

test('change a daily routine to werktags; a missing time is said inline', async ({ page, request }) => {
  const made = await make(request, { name: 'Mails', instruction: 'Fasse mir jeden Morgen meine neuen Mails zusammen.' });
  await openRoutines(page);
  const row = rowOf(page, made.id);
  await expect(row).toContainText('Täglich um 8 Uhr');
  await change(page, made.id);
  await expect(page.getByRole('dialog', { name: 'Routine ändern' })).toBeVisible();
  await expect(page.locator('#rtBot')).toHaveCount(0); // the Orbi cannot be moved: plain text
  await page.locator('#rtTime').fill('');
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhenError')).toHaveText('Wähle eine Uhrzeit.');
  await page.locator('#rtTime').fill('08:00');
  await chooseOption(page, '#rtFreq', 'weekdays');
  await expect(page.locator('#rtSentence')).toHaveText('Läuft werktags um 8 Uhr.');
  await page.locator('#rtSave').click();
  await expect(row).toContainText('Werktags um 8 Uhr');
  expect((await routinesOf(request)).map(routine => routine.cron)).toEqual(['0 8 * * 1-5']);
});

test('a look at Einmal does not replace a schedule the form cannot show', async ({ page, request }) => {
  const made = await make(request, { cron: '15 8,17 * * 1,3' });
  await change(page, made.id);
  const kind = name => page.locator('#rtKindHolder').getByText(name, { exact: true });
  const kept = 'Montags und mittwochs um 8:15 Uhr und 17:15 Uhr';
  await expect(page.locator('#rtSentence')).toHaveText(kept);
  await kind('Einmal').click();
  await expect(page.locator('#rtDate')).toBeVisible();
  await kind('Regelmäßig').click();
  await expect(page.locator('#rtSentence')).toHaveText(kept);
  await page.locator('#rtName').fill('Wetter');
  await page.locator('#rtSave').click();
  await expect(rowOf(page, made.id)).toContainText('Wetter');
  expect((await routinesOf(request)).map(routine => routine.cron)).toEqual(['15 8,17 * * 1,3']);
  // "Zeitplan ändern" is the way to a new one, and that choice stays through the same look.
  await rowOf(page, made.id).getByRole('button', { name: 'Ändern' }).click();
  await page.getByRole('button', { name: 'Zeitplan ändern' }).click();
  await kind('Einmal').click();
  await kind('Regelmäßig').click();
  await expect(page.locator('#rtSentence')).toHaveText('Läuft jeden Tag um 8 Uhr.');
});

test('weekday chips show only for Wöchentlich; an empty name becomes the whole first sentence', async ({ page, request }) => {
  const made = await make(request);
  await change(page, made.id);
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
  await page.locator('#rtName').fill('');
  await page.locator('#rtTime').fill('21:00');
  await page.locator('#rtSave').click();
  await expect(rowOf(page, made.id)).toContainText('Erinnere mich am 8. Mai, z. B. abends 10 Minuten zu lesen');
  expect((await routinesOf(request)).map(routine => [routine.name, routine.cron])).toEqual([['Erinnere mich am 8. Mai, z. B. abends 10 Minuten zu lesen', '0 21 * * *']]);
});

test('a routine that only a webhook starts shows its address and key, not a made-up schedule', async ({ page, request }) => {
  const created = await (await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Knopf gedrückt', instruction: 'Sag, dass der Knopf gedrückt wurde.', webhook: true } })).json();
  expect(created.cron).toBe('');
  await openRoutines(page);
  const row = rowOf(page, created.id);
  await expect(row.locator('.rt-next')).toHaveText('Startet per Webhook');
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
  await openRoutines(page);
  const row = rowOf(page, created.id);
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

test('an empty "Was" shows the error inline and changes nothing', async ({ page, request }) => {
  const made = await make(request);
  await change(page, made.id);
  await page.locator('#rtWhat').clear();
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhatField small')).toHaveText('Schreib auf, was passieren soll.');
  await expect(page.locator('#rtWhat')).toBeFocused();
  expect((await routinesOf(request))[0].instruction).toBe('Sag kurz hallo.');
});

test('a one-time routine in the past is refused; Escape closes without saving', async ({ page, request }) => {
  const made = await make(request);
  await change(page, made.id);
  await page.getByRole('tab', { name: 'Einmal' }).click();
  await page.locator('#rtTime').fill('09:30');
  await page.locator('#rtDate').fill('2020-01-01');
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhenError')).toHaveText('Der Zeitpunkt muss in der Zukunft liegen.');
  await page.keyboard.press('Escape');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Verwerfen' }).click(); // something was typed
  await expect(page.locator('.rt-form')).toHaveCount(0);
  expect((await routinesOf(request))[0].cron).toBe('0 8 * * *');
});

test('"Jetzt ausführen" starts one run and a second one is refused in plain words', async ({ page, request }) => {
  const created = await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Jetzt', instruction: 'Sag kurz hallo.', cron: '0 8 * * *' } });
  const routine = await created.json();
  await openRoutines(page);
  const row = rowOf(page, routine.id);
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
    const made = await make(request, { name: 'Besprecht den Tag', instruction: 'Besprecht den Tag.' });
    await page.reload();
    await change(page, made.id);
    await expect(page.locator('#rtTargetField')).toBeHidden();
    await page.keyboard.press('Escape');
    group = await (await request.post('/api/groups', { data: { name: 'Zielteam', members: [botId, other.id] } })).json();
    await page.reload();
    await change(page, made.id);
    await expect(page.locator('#rtTargetField')).toContainText('Ziel');
    await chooseOption(page, '#rtTarget', group.id);
    await page.waitForTimeout(400); // the list has faded out
    await page.screenshot({ path: test.info().outputPath('routine-target.png') });
    await page.locator('#rtSave').click();
    const row = rowOf(page, made.id);
    await expect(row).toContainText('Gruppe Zielteam');
    await row.screenshot({ path: test.info().outputPath('routine-group-card.png') });
    const [routine] = await routinesOf(request);
    expect(routine.groupId).toBe(group.id);

    // A group whose Orbis are all paused is told so; one that pauses right after the start still shows the routine in its chat.
    const pause = paused => Promise.all([botId, other.id].map(id => request.post(`/api/bots/${id}/pause`, { data: { paused } })));
    await pause(true);
    expect((await request.post(`/api/routines/${routine.id}/run`)).status()).toBe(409);
    await pause(false);
    expect((await request.post(`/api/routines/${routine.id}/run`)).status()).toBe(200);
    await pause(true);
    await page.goto(`/#group=${group.id}`);
    await page.reload();
    await expect(page.locator('#chatName')).toHaveText('Zielteam');
    await expect(page.locator('#chatFeed .chat-system')).toContainText('Routine · Besprecht den Tag');
    await expect(page.locator('#chatFeed .chat-run.from-bot .chat-bubble')).toHaveText('Besprecht den Tag.');
    await expect(page.locator('#chatFeed .from-user')).toHaveCount(0);
    await page.waitForTimeout(400); // the message has faded in
    await page.screenshot({ path: test.info().outputPath('routine-group.png') });
    await request.post(`/api/groups/${group.id}/stop`);
    const [run, refused] = await (await request.get(`/api/routines/${routine.id}/runs`)).json();
    expect(['skipped', 'stopped', 'error']).toContain(run.status); // how far a turn came before the pause is up to the computer
    expect(refused).toMatchObject({ status: 'skipped', messageId: null, note: 'Alle Orbis der Gruppe waren pausiert.' });

    // Back to its own chat.
    await page.goto(`/#bot=${botId}`);
    await change(page, made.id);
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
