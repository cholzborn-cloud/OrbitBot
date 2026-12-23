import { expect, test } from '@playwright/test';
import { chooseOption, openPanel } from './helpers.js';

test.use({ timezoneId: 'America/New_York' });

let botId;
const list = () => `/api/bots/${botId}/routines`;
const row = (page, id) => page.locator(`#rtView [data-routine="${id}"]`);
const routine = (id, fields = {}) => ({ botId, id, name: id, instruction: 'Berichte kurz.', enabled: true, cron: '0 9 * * *', ...fields });

test.beforeEach(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de' } });
  botId = (await (await request.get('/api/bots')).json())[0].id;
});

async function open(page) {
  await page.goto(`/#bot=${botId}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openPanel(page);
}

async function edit(page, id) {
  const card = row(page, id);
  if (!await card.locator('.rt-details').count()) await card.locator('.rt-row-text').click();
  await card.locator('[data-change]').click();
}

// A new routine starts in the planner (the Orbi asks what and when), then the editable summary.
async function startNew(page, text) {
  await page.locator('#rtView [data-new]').click();
  await page.locator('#rtMessage').fill(text);
  await page.locator('#rtPreview').click();
  await expect(page.locator('.rt-form')).toBeVisible();
  await expect(page.locator('#rtWhat')).toHaveValue(text);
}

async function save(page, id) {
  const answer = page.waitForResponse(response => response.url().endsWith(id ? `/api/routines/${id}` : list()) && response.request().method() === (id ? 'PATCH' : 'POST'));
  await page.locator('#rtSave').click();
  const response = await answer;
  expect(response.ok(), await response.text()).toBeTruthy();
  await expect(page.locator('.rt-form')).toHaveCount(0);
  return { body: response.request().postDataJSON(), saved: await response.json() };
}

test('device schedule survives a reload and a one-time spring gap is rejected', async ({ page, request }) => {
  await open(page);
  await startNew(page, 'Nachrichten lesen');
  await page.locator('#rtTime').fill('08:35');
  await expect(page.locator('#rtWhenLabel')).toContainText('America/New_York');
  const { saved } = await save(page);
  try {
    expect(saved.cron).toBe('CRON_TZ=America/New_York 35 8 * * *');
    expect(new Intl.DateTimeFormat('en-GB', { timeZone: 'America/New_York', hour: '2-digit', minute: '2-digit' }).format(saved.nextRunAt)).toBe('08:35');
    await page.reload();
    await openPanel(page);
    await expect(row(page, saved.id)).toContainText('Täglich um 8:35 Uhr');
    await edit(page, saved.id);
    await expect(page.locator('#rtTime')).toHaveValue('08:35');
    await page.getByRole('tab', { name: 'Einmal' }).click();
    await page.locator('#rtDate').fill('2037-03-08'); // second Sunday in March
    await page.locator('#rtTime').fill('02:30');
    await page.locator('#rtSave').click();
    await expect(page.locator('#rtWhenError')).toContainText('gibt es an diesem Tag nicht');
    await page.locator('#rtTime').fill('03:30');
    const once = await save(page, saved.id);
    expect(once.saved.onceAt).toBe(Date.parse('2037-03-08T07:30:00Z'));
    await edit(page, saved.id);
    await expect(page.locator('#rtTime')).toHaveValue('03:30');
  } finally { await request.delete(`/api/routines/${saved.id}`); }
});

test('a server Monday becomes device Sunday, renaming keeps the original rule, changing time uses device time', async ({ page, request }) => {
  const stored = await (await request.post(list(), { data: { name: 'Wochenstart', instruction: 'Plane die Woche.', cron: '05 01 * * 1' } })).json();
  try {
    await open(page);
    const time = new Intl.DateTimeFormat('en-GB', { timeZone: 'America/New_York', hour: '2-digit', minute: '2-digit' }).format(stored.nextRunAt);
    await expect(row(page, stored.id)).toContainText(`Jeden Sonntag um ${time} Uhr`);
    await edit(page, stored.id);
    await expect(page.locator('#rtTime')).toHaveValue(time);
    await expect(page.locator('#rtDays [data-day="0"]')).toHaveAttribute('aria-checked', 'true');
    await expect(page.locator('#rtSentence')).toContainText('Jeden Montag um 1:05 Uhr');
    await page.locator('.rt-form').screenshot({ path: test.info().outputPath('device-editor.png') });
    await page.locator('#rtTime').fill('17:45');
    await page.locator('#rtTime').fill(time);
    const name = 'A'.repeat(100);
    await page.locator('#rtName').fill(`${name}X`);
    const renamed = await save(page, stored.id);
    expect(renamed.body).toEqual({ name });
    expect(renamed.saved.cron).toBe(stored.cron);
    await edit(page, stored.id);
    await page.locator('#rtTime').fill('17:45');
    expect((await save(page, stored.id)).body).toEqual({ cron: 'CRON_TZ=America/New_York 45 17 * * 0' });
  } finally { await request.delete(`/api/routines/${stored.id}`); }
});

test('unrepresentable zones and partial intervals keep their precise original schedule and local next run', async ({ page }) => {
  const nextRunAt = Date.parse('2037-01-05T05:05:00Z');
  await page.route(`**${list()}`, route => route.fulfill({ json: [
    routine('odd', { cron: 'CRON_TZ=Unknown/Zone 5-35/10 0,12 1 1,3 1', nextRunAt }),
    routine('midnight', { cron: 'CRON_TZ=UTC 0-50/10 0 * * *' }),
    routine('first', { cron: 'CRON_TZ=UTC 5 0 1 * *', nextRunAt: Date.parse('2037-02-01T00:05Z') }),
  ] }));
  await open(page);
  await expect(row(page, 'midnight')).toContainText('00, alle 10 Minuten');
  await expect(row(page, 'first')).toContainText('31.1. 2037 um 19:05 Uhr');
  await edit(page, 'odd');
  await expect(page.locator('#rtTime')).toBeHidden();
  await expect(page.locator('#rtSentence')).toHaveText(/0:05 Uhr .*Januar und März .*1\. des Monats oder montags .*00 und 12.*alle 10 Minuten von Minute 05 bis 35 \(Unknown\/Zone\)/);
  // Changing a routine has no chat detour that could drop what was typed.
  await expect(page.locator('#rtChat')).toHaveCount(0);
  await page.keyboard.press('Escape');
});

for (const language of ['de', 'en']) {
  test(`chat draft keeps task, time and group and closes the overlay (${language})`, async ({ page, request }) => {
    const en = language === 'en';
    await request.put('/api/settings', { data: { language } });
    await page.addInitScript(value => localStorage.setItem('orbit.lang', value), language);
    await page.setViewportSize({ width: 820, height: 900 });
    await page.route('**/api/groups', route => route.fulfill({ json: [{ id: 'team', name: 'Studio', members: [botId] }] }));
    await page.route(`**${list()}`, route => route.fulfill({ json: [routine('Morning', { groupId: 'team', cron: 'CRON_TZ=America/New_York 15 9 * * *' })] }));
    try {
      await open(page);
      await expect(page.locator('body')).toHaveClass(/panel-over/);
      await page.locator('#rtView [data-new]').click();
      await page.locator('#rtMessage').fill('Briefing');
      await page.locator('#rtPreview').click();
      await page.locator('#rtTime').fill('08:45');
      await chooseOption(page, '#rtTarget', 'team');
      // Back to the planner keeps task, time and target; from there the Orbi's real chat gets all of it.
      await page.locator('#rtChat').click();
      await expect(page.locator('#rtMessage')).toHaveValue('Briefing');
      await page.locator('[data-in-chat]').click();
      await expect(page.locator('body')).not.toHaveClass(/panel-over/);
      const target = en ? 'Target: Group Studio' : 'Ziel: Gruppe Studio';
      await expect(page.locator('#chatInput')).toHaveValue(`${en ? 'Create a routine: Briefing\nWhen: every day at 8:45' : 'Erstelle eine Routine: Briefing\nWann: jeden Tag um 8:45 Uhr'} (America/New_York)\n${target}`);
      // Changing a routine saves in the form: the new time is written, the target stays.
      await openPanel(page);
      await edit(page, 'Morning');
      await expect(page.locator('#rtChat')).toHaveCount(0);
      await page.locator('#rtTime').fill('10:20');
      const changed = page.waitForRequest(request => request.method() === 'PATCH' && request.url().endsWith('/api/routines/Morning'));
      await page.locator('#rtSave').click();
      expect((await changed).postDataJSON()).toEqual({ cron: 'CRON_TZ=America/New_York 20 10 * * *' });
    } finally { await request.put('/api/settings', { data: { language: 'de' } }); }
  });
}

test('history reaches every card, including skipped one-offs, mailbox and price watches', async ({ page }) => {
  const at = Date.now() - 120_000;
  const items = Array.from({ length: 11 }, (_, i) => routine(`clock-${i}`, { lastRunAt: at }));
  items.push(routine('once', { enabled: false, onceAt: at - 60000, lastRunAt: at, cron: '' }),
    routine('mail', { cron: '', trigger: { kind: 'mail', toolkit: 'gmail' } }), routine('price', { cron: '', trigger: { kind: 'watch' } }));
  await page.route(`**${list()}`, route => route.fulfill({ json: items }));
  await page.route('**/api/routines/*/runs', route => route.fulfill({ json: [{ at, status: route.request().url().includes('/once/') ? 'skipped' : 'stopped' }] }));
  await open(page);
  await expect(row(page, 'once').locator('.rt-pause')).toHaveText('Ausgelassen');
  await edit(page, 'once');
  await expect(page.locator('#rtSentence')).toContainText('Ausgelassen');
  await page.keyboard.press('Escape');
  await expect(page.locator('.rt-form')).toHaveCount(0); // the closed form fades out as an inert copy first (fadeOut, 150 ms)
  for (const [id, trigger] of [['mail', 'Bei neuer Mail'], ['price', 'Beobachtet alle 6 Stunden']]) {
    const card = row(page, id);
    await card.locator('.rt-row-text').click();
    await expect(card.locator('.rt-details')).toContainText('Angehalten');
    await card.screenshot({ path: test.info().outputPath(`${id}.png`) });
    // "Ändern" opens the form: task and name stay editable, the trigger is shown and kept.
    await card.locator('[data-change]').click();
    await expect(page.locator('.rt-form')).toContainText(trigger);
    await expect(page.locator('#rtWhat')).toHaveValue('Berichte kurz.');
    await expect(page.locator('.rt-when')).toBeHidden();
    if (id !== 'mail') { await page.keyboard.press('Escape'); continue; }
    // A changed task is saved alone: the mail trigger is neither sent nor lost.
    const patches = [];
    await page.route('**/api/routines/mail', route => {
      if (route.request().method() !== 'PATCH') return route.continue();
      patches.push(route.request().postDataJSON());
      return route.fulfill({ json: { ...items.find(item => item.id === 'mail'), ...patches.at(-1) } });
    });
    await page.locator('#rtWhat').fill('Berichte ausführlich.');
    await page.locator('#rtSave').click();
    await expect(page.locator('.rt-form')).toHaveCount(0);
    expect(patches).toEqual([{ instruction: 'Berichte ausführlich.' }]);
  }
});

test('a late list cannot replace newer data, failed refresh hides stale actions and retry recovers', async ({ page }) => {
  let respond, name = 'Initial';
  const refresh = () => page.evaluate(() => window.dispatchEvent(new Event('orbit:routines-changed')));
  await page.route(`**${list()}`, route => {
    if (name === 'Late') return new Promise(resolve => { respond = async () => { await route.fulfill({ json: [routine('Late')] }); resolve(); }; });
    if (!name) return route.fulfill({ status: 503, json: { error: 'offline' } });
    return route.fulfill({ json: [routine(name)] });
  });
  await open(page);
  await expect(row(page, 'Initial')).toBeVisible();
  name = 'Late';
  await refresh();
  await expect.poll(() => !!respond).toBe(true);
  name = 'Newest';
  await refresh();
  await expect(row(page, 'Newest')).toBeVisible();
  const late = page.waitForResponse(response => response.url().endsWith(list()));
  await respond();
  await (await late).finished();
  await row(page, 'Newest').locator('.rt-row-text').click();
  await expect(row(page, 'Newest').locator('.rt-details')).toBeVisible();
  name = '';
  await refresh();
  await expect(page.locator('#rtView [data-retry]')).toBeVisible();
  await expect(page.locator('#rtView .rt-row')).toHaveCount(0);
  name = 'Recovered';
  await page.locator('#rtView [data-retry]').click();
  await expect(row(page, 'Recovered')).toBeVisible();
});

test('a rename preserves the second autumn occurrence, seconds and multiline instructions', async ({ page, request }) => {
  const at = '2037-11-01T01:30:45-05:00'; // second 01:30, after New York switched to standard time
  const stored = await (await request.post(list(), { data: { name: 'Fold', instruction: 'First\r\nSecond', at } })).json();
  try {
    await open(page);
    await edit(page, stored.id);
    await expect(page.locator('#rtTime')).toHaveValue('01:30');
    await page.locator('#rtName').fill('Autumn');
    const { body, saved } = await save(page, stored.id);
    expect(body).toEqual({ name: 'Autumn' });
    expect(saved.onceAt).toBe(Date.parse(at));
    expect(saved.instruction).toBe(stored.instruction);
  } finally { await request.delete(`/api/routines/${stored.id}`); }
});

test('local time uses the offset on the run date during different US and European DST weeks', async ({ page }) => {
  await page.route('**/api/state', async route => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), tz: 'Europe/Berlin' } });
  });
  await page.route(`**${list()}`, route => route.fulfill({ json: [
    routine('march', { nextRunAt: Date.parse('2037-03-15T08:00:00Z') }),
    routine('april', { nextRunAt: Date.parse('2037-04-15T07:00:00Z') }),
  ] }));
  await open(page);
  await expect(row(page, 'march')).toContainText('Täglich um 4 Uhr');
  await expect(row(page, 'april')).toContainText('Täglich um 3 Uhr');
});

test('the scheduler rejects impossible dates and previews the next leap day in device time', async ({ request }) => {
  const create = day => request.post(list(), { data: { name: 'February', instruction: 'Report', cron: `CRON_TZ=America/New_York 15 8 ${day} 2 *` } });
  const invalid = await create(30);
  expect(invalid.status()).toBe(400);
  expect((await invalid.json()).code).toBe('schedule_invalid');
  const response = await create(29);
  expect(response.ok()).toBeTruthy();
  const saved = await response.json();
  try {
    let year = new Date().getUTCFullYear();
    while (new Date(Date.UTC(year, 1, 29)).getUTCDate() !== 29 || Date.UTC(year, 1, 29, 13, 15) <= Date.now()) year++;
    expect(saved.nextRunAt).toBe(Date.UTC(year, 1, 29, 13, 15));
  } finally { await request.delete(`/api/routines/${saved.id}`); }
});

test('a delayed run history cannot overwrite the latest run after a refresh', async ({ page }) => {
  let finishOld;
  const at = Date.now();
  await page.route(`**${list()}`, route => route.fulfill({ json: [routine('latest')] }));
  await page.route('**/api/routines/latest/runs', route => {
    if (finishOld) return route.fulfill({ json: [{ at, status: 'done' }] });
    return new Promise(resolve => {
      finishOld = async () => { await route.fulfill({ json: [{ at, status: 'queued' }] }); resolve(); };
    });
  });
  await open(page);
  await expect.poll(() => !!finishOld).toBe(true);
  await row(page, 'latest').locator('.rt-row-text').click();
  await page.evaluate(() => window.dispatchEvent(new Event('orbit:routines-changed')));
  await expect(row(page, 'latest')).toContainText('Fertig');
  const old = page.waitForResponse('**/api/routines/latest/runs');
  await finishOld();
  await (await old).finished();
  await expect(row(page, 'latest')).toContainText('Fertig');
});
