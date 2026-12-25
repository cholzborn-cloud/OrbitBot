import { expect, test } from '@playwright/test';
import { chooseOption, motionDone, openPanel } from './helpers.js';

// What a routine may do besides writing (ADR 39): look first with a script, a model of its own, hand its result on.
test.describe.configure({ mode: 'serial' });

let botId, otherId;
const routinesOf = request => request.get(`/api/bots/${botId}/routines`).then(response => response.json());
const make = async (request, data) => {
  const made = await request.post(`/api/bots/${botId}/routines`, { data: { name: 'Preis der Kamera', instruction: 'Sag mir, was die Kamera jetzt kostet.', cron: '0 8 * * *', ...data } });
  expect(made.status(), await made.text()).toBe(201);
  return made.json();
};
const open = async page => {
  const row = page.locator('#rtView .rt-row').first();
  if (!await row.locator('.rt-details').isVisible()) await row.locator('.rt-row-text').click();
  return row;
};
/** Opens the form; the parts of ADR 39 stand under "Mehr", which only opens by itself when one of them is used. */
const change = async (page, more = true) => {
  await (await open(page)).getByRole('button', { name: 'Ändern' }).click();
  await expect(page.locator('#rtWhat')).toBeVisible();
  const part = page.locator('#rtMore');
  if (more && await part.getAttribute('open') === null) await part.locator('summary').first().click();
};
const shots = async (page, target, name) => {
  for (const theme of ['light', 'dark']) {
    await page.request.put('/api/settings', { data: { theme } });
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await motionDone(page);
    await target.screenshot({ path: test.info().outputPath(`${name}-${theme}.png`) });
  }
};

const born = async (request, name) => (await (await request.post('/api/bots', { data: { name } })).json()).id;

test.beforeEach(async ({ request, page }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  botId ||= await born(request, 'Preisjäger');
  otherId ||= await born(request, 'Texterin');
  for (const routine of await routinesOf(request)) await request.delete(`/api/routines/${routine.id}`);
  await page.goto(`/#bot=${botId}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openPanel(page);
});

test.afterAll(async ({ request }) => {
  for (const id of [botId, otherId]) if (id) await request.delete(`/api/bots/${id}`);
});

test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));

test('a routine that looks first shows its script and last result, and the look can be switched off', async ({ page, request }) => {
  const made = await make(request, { check: 'echo "Neuer Preis: 399 €"' });
  await request.post(`/api/routines/${made.id}/run`);
  await expect.poll(async () => (await routinesOf(request))[0].check.last?.result).toBe('news');
  await page.reload();
  await openPanel(page);
  const row = await open(page);
  await expect(row).toContainText('Schaut vorher nach');
  await expect(row).toContainText('Neues gefunden');
  await shots(page, page.locator('#rtView'), 'routine-row');
  await change(page, false);
  await expect(page.locator('#rtMore')).toHaveAttribute('open', '');
  const field = page.locator('#rtCheckField');
  await expect(page.locator('#rtReportField')).toBeHidden(); // only news starts it: nothing to choose
  await expect(field.getByRole('switch', { name: 'Schaut vorher nach, ob es Neues gibt' })).toBeChecked();
  await field.locator('summary').click();
  await expect(field.locator('pre')).toHaveText('echo "Neuer Preis: 399 €"');
  await expect(field).toContainText('Neuer Preis: 399 €');
  await field.scrollIntoViewIfNeeded();
  await shots(page, page.getByRole('dialog'), 'routine-check');
  await field.locator('.switch__content').click();
  await expect(field).toContainText('läuft jedes Mal');
  await expect(page.locator('#rtReportField')).toBeVisible();
  await page.locator('#rtSave').click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect((await routinesOf(request))[0].check).toBeNull();
});

test('a routine without a script says nothing about one', async ({ page, request }) => {
  await make(request, {});
  await page.reload();
  await openPanel(page);
  await change(page);
  await expect(page.locator('#rtModelField')).toBeVisible();
  await expect(page.locator('#rtCheckField')).toBeHidden();
});

test('a simple routine shows a short form, the rest stands under "Mehr"', async ({ page, request }) => {
  await make(request, {});
  await page.reload();
  await openPanel(page);
  await change(page, false);
  for (const id of ['#rtReport', '#rtNextField', '#rtModelField']) await expect(page.locator(id)).toBeHidden();
  await shots(page, page.getByRole('dialog'), 'routine-simple');
  await page.locator('#rtMore > summary').click();
  for (const id of ['#rtReport', '#rtNextField', '#rtModelField']) await expect(page.locator(id)).toBeVisible();
  await page.locator('#rtModelField').scrollIntoViewIfNeeded();
  await shots(page, page.getByRole('dialog'), 'routine-more');
});

test('when it writes is stored as chosen, and a routine from before stays as it is', async ({ page, request }) => {
  const made = await make(request, { instruction: 'Schreib mir jeden Morgen meinen Schlafwert, Tipps nur wenn er unter 70 liegt.' });
  await request.patch(`/api/routines/${made.id}`, { data: { report: null } });
  await page.reload();
  await openPanel(page);
  await change(page);
  await expect(page.locator('#rtReport')).toContainText('Wie bisher');
  await page.locator('#rtName').fill('Schlaf');
  await page.locator('#rtSave').click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect((await routinesOf(request))[0]).toMatchObject({ name: 'Schlaf', report: null, reports: null });
  for (const [choice, label, shut] of [['open', 'Der Orbi entscheidet', true], ['always', 'Immer, auch ohne Neuigkeiten', false], ['news', 'Nur wenn es etwas Neues gibt', false], ['open', 'Der Orbi entscheidet', true]]) {
    await change(page);
    await chooseOption(page, '#rtReport', choice);
    await page.locator('#rtSave').click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect((await routinesOf(request))[0]).toMatchObject({ report: choice, reports: choice });
    await change(page, false);
    // Whoever wonders why it is silent sees the choice at once.
    await expect(page.locator('#rtReport')).toBeVisible({ visible: !shut });
    if (choice === 'always') await shots(page, page.getByRole('dialog'), 'routine-always');
    await expect(page.locator('#rtReport')).toContainText(label);
    await page.getByRole('dialog').getByRole('button', { name: 'Abbrechen' }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
  }
});

test('what the server refuses is in sight above the buttons', async ({ page, request }) => {
  await make(request, {});
  await page.reload();
  await openPanel(page);
  await page.setViewportSize({ width: 900, height: 560 });
  await change(page);
  await page.locator('#rtName').fill('Anders');
  await page.locator('#rtWhat').scrollIntoViewIfNeeded();
  await page.route('**/api/routines/*', route => (route.request().method() === 'PATCH' ? route.fulfill({ status: 400, json: { error: 'Der Auftrag für Texterin ist zu lang.', code: 'routine_next_invalid' } }) : route.fallback()));
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtSaveError')).toContainText('So kann die Routine nicht weitergeben');
  await expect(page.locator('#rtSaveError')).toBeInViewport();
  await shots(page, page.getByRole('dialog'), 'routine-error');
  await page.setViewportSize({ width: 1280, height: 900 });
});

test('the result can go on to another Orbi, each with a job', async ({ page, request }) => {
  await make(request, {});
  await page.reload();
  await openPanel(page);
  await change(page);
  const field = page.locator('#rtNextField');
  await field.getByRole('button', { name: 'Ergebnis an einen Orbi weitergeben' }).click();
  await chooseOption(page, '#rtNext0', otherId);
  await page.locator('#rtSave').click();
  await expect(field.getByRole('alert')).toHaveText('Schreib auf, was dieser Orbi tun soll.');
  await expect(field.locator('textarea')).toBeFocused();
  await field.locator('textarea').fill('Schreib daraus einen kurzen Post.');
  await expect(field.getByRole('alert')).toHaveCount(0);
  await expect(field).toContainText('Chat von Texterin');
  await field.scrollIntoViewIfNeeded();
  await shots(page, page.getByRole('dialog'), 'routine-next');
  await page.locator('#rtSave').click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect((await routinesOf(request))[0].next).toEqual([{ botId: otherId, brief: 'Schreib daraus einen kurzen Post.' }]);
  const row = await open(page);
  await expect(row).toContainText('Danach macht weiter: Texterin');
  await change(page, false);
  await field.getByRole('button', { name: 'Texterin entfernen' }).click();
  await page.locator('#rtSave').click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect((await routinesOf(request))[0].next).toEqual([]);
});

test('a routine may have a model of its own', async ({ page, request }) => {
  await make(request, {});
  await page.reload();
  await openPanel(page);
  await change(page);
  const field = page.locator('#rtModelField');
  await expect(field).toContainText('Welches Modell?');
  await field.scrollIntoViewIfNeeded();
  await field.locator('.select__trigger').click();
  const options = page.getByRole('option');
  await expect.poll(() => options.count()).toBeGreaterThan(1);
  await options.nth(1).click();
  await shots(page, page.getByRole('dialog'), 'routine-model');
  await page.locator('#rtSave').click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect((await routinesOf(request))[0].model?.model).toBeTruthy();
  await expect(await open(page)).toContainText('Modell:');
});

test('a draft keeps what was chosen under "Mehr" on the way back, and says when it cannot repeat like that', async ({ page, request }) => {
  const draft = async text => {
    await page.locator('#rtView [data-new]').click();
    await page.locator('#rtMessage').fill(text);
    await page.locator('#rtPreview').click();
    await expect(page.locator('#rtWhat')).toBeVisible();
    await page.locator('#rtMore summary').first().click();
    await chooseOption(page, '#rtReport', 'news');
    await page.locator('#rtNextField [data-add]').click();
    await chooseOption(page, '#rtNext0', otherId);
    await page.locator('#rtNextField textarea').fill('Schreib daraus einen Text.');
    await page.locator('#rtChat').click();
    await expect(page.locator('#rtMessage')).toHaveValue(text);
    await page.locator('#rtPreview').click();
    await expect(page.locator('#rtMore')).toHaveAttribute('open', '');
    await expect(page.locator('#rtNextField textarea')).toHaveValue('Schreib daraus einen Text.');
    await expect.poll(() => page.locator('#rtReport').evaluate(el => el.value)).toBe('news');
  };
  await draft('Jeden Freitagabend um 8 Uhr ein Rückblick');
  await expect(page.locator('#rtUnfit')).toHaveCount(0);
  await expect(page.locator('#rtSentence')).toHaveText('Läuft jeden Freitag um 20 Uhr.');
  await page.locator('#rtSave').click();
  await expect.poll(async () => (await routinesOf(request)).length).toBe(1);
  const [saved] = await routinesOf(request);
  expect([saved.cron, saved.report]).toEqual(['0 20 * * 5', 'news']);
  expect(saved.next).toEqual([{ botId: otherId, brief: 'Schreib daraus einen Text.' }]);

  await draft('Prüf stündlich meine Mails');
  await expect(page.locator('#rtUnfit')).toBeVisible();
  await shots(page, page.locator('.rt-form'), 'routine-unfit');
  await page.locator('#rtUnfit').click();
  await expect(page.locator('#chatInput')).toHaveValue(/^Erstelle eine Routine: Prüf stündlich meine Mails/);
  await expect(page.locator('#chatInput')).toHaveValue(/Nur wenn es etwas Neues gibt[\s\S]*Danach macht weiter: Texterin: Schreib daraus einen Text\./);
});
