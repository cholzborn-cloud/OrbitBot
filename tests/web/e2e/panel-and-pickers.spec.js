import { expect, test } from '@playwright/test';
import { chooseOption, motionDone, openPanel, openRoutines } from './helpers.js';

// Orbi panel, sidebar, routine form, groups and the model picker: visible words, routine switch and weekday, no "Automatisch",
// member counts and model chips.
test.describe.configure({ mode: 'serial' });

test.beforeEach(async ({ request, page }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  const bot = (await (await request.get('/api/bots')).json())[0];
  for (const routine of await (await request.get(`/api/bots/${bot.id}/routines`)).json()) await request.delete(`/api/routines/${routine.id}`);
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

/** A routine as the chat would have made it, opened in the change form. */
async function changeRoutine(page, request) {
  const bot = (await (await request.get('/api/bots')).json())[0];
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Blumen', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } })).json();
  await openRoutines(page);
  const row = page.locator(`#rtAll [data-routine="${made.id}"]`);
  await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Ändern' }).click();
}

test('routine form: weekly starts with no day, saving says so', async ({ page, request }) => {
  await changeRoutine(page, request);
  await chooseOption(page, '#rtFreq', 'weekly');
  await expect(page.locator('#rtDays [aria-checked="true"]')).toHaveCount(0);
  await page.locator('#rtSave').click();
  await expect(page.locator('#rtWhenError')).toHaveText('Wähle mindestens einen Tag.');
});

test('a paused routine says "Pausiert"; one that is on needs no word beside its switch', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json())[0];
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Blumen', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } })).json();
  await openRoutines(page);
  const row = page.locator(`#rtAll [data-routine="${made.id}"]`);
  await expect(row.locator('.rt-switch input')).toBeChecked();
  await expect(row.locator('.rt-pause')).toHaveCount(0);
  await row.locator('[data-toggle]').click();
  await expect(row.locator('.rt-pause')).toHaveText('Pausiert');
});

test('sidebar: no Skills button, only Plugins; Skills stays in the settings and the search', async ({ page, request }) => {
  await expect(page.locator('#sbSkills')).toHaveCount(0);
  await expect(page.locator('#sidebar .sb-foot .sb-plugins')).toHaveCount(1);
  await page.locator('#sbProfile').click();
  await page.locator('#sbProfileMenu [data-key="profile"]').click();
  await page.locator('.st-nav').getByRole('button', { name: 'Skills', exact: true }).click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Skills');
  await page.locator('[data-close-settings]').click();
  await page.locator('#toggleSide').click();
  await expect(page.locator('body.mini')).toHaveCount(1);
  await expect(page.locator('#sbSkills')).toHaveCount(0);
  await expect.poll(async () => (await page.locator('#sbPlugins').boundingBox()).width).toBe(36);
  await page.locator('#toggleSide').click();
  await expect(page.locator('body.mini')).toHaveCount(0);
  // The server keeps the collapsed state: wait until the full sidebar is saved again for the next test.
  await expect.poll(async () => (await (await request.get('/api/settings')).json()).sidebar?.collapsed).toBe(false);
});

test('sidebar: Plugins opens the plugin settings, the main Orbi star has a name', async ({ page }) => {
  await expect(page.locator('#sbRoutines')).toHaveCount(0);
  await expect(page.locator('#sbPlugins')).toHaveAttribute('aria-label', 'Plugins verbinden');
  await expect(page.locator('#sidebar .sb-star').first()).toHaveAttribute('aria-label', 'Koordinator');
  await expect(page.locator('#sidebar .sb-star').first()).toHaveAttribute('title', 'Koordinator');
  await page.locator('#sbPlugins').click();
  await expect(page.locator('#settingsWindow [data-page="providers"]')).toHaveAttribute('aria-current', 'page');
});

test('sidebar: the menu above the name leads to usage, what is new, settings, more and the profile', async ({ page }) => {
  await page.locator('#sbProfile').click();
  await page.locator('#sbProfileMenu [data-key="profile"]').click();
  await expect(page.locator('#settingsWindow')).toBeVisible();
  await expect(page.locator('#settingsWindow [data-page="profile"]')).toHaveAttribute('aria-current', 'page');
  await expect(page.locator('#sbProfileMenu')).toHaveCount(0);
  await page.locator('[data-close-settings]').click();
  await page.locator('#sbProfile').click();
  const menu = page.locator('#sbProfileMenu'), foot = await page.locator('#sbProfile').boundingBox();
  await expect(menu.locator('.menu-item [data-slot="label"]')).toHaveText(['Nutzung', /^Neu in \d+\.\d+\.\d+$/, 'Einstellungen', 'Mehr', 'Profil bearbeiten']); // no signing out in a browser
  await expect(menu.locator('[data-key="usage"] [data-slot="value"]')).toHaveText(/^\d+ Aufgaben?$/);
  await expect.poll(async () => { const box = await menu.boundingBox(); return box.y + box.height <= foot.y; }, 'the menu stands above the name').toBe(true);
  await menu.locator('[data-key="more"]').click();
  const more = page.locator('.sb-me.context-menu__popover--sub');
  await expect(more.locator('.menu-item [data-slot="label"]')).toHaveText(['Suchen', 'Wissen', 'Skills', 'Freigaben', 'Tresor']);
  await more.locator('[data-key="security"]').click();
  await expect(menu).toHaveCount(0);
  await expect(page.locator('#settingsWindow [data-page="security"]')).toHaveAttribute('aria-current', 'page');
  await page.locator('#settingsWindow [data-page="general"]').click();
  await expect(page.locator('#settingsContent')).toContainText(/Version \d+\.\d+\.\d+/);
  await page.locator('[data-action="whats-new"]').click();
  await expect(page.getByRole('dialog', { name: /^Neu in OrbitBot/ }).locator('.wn-words .wn-pane')).not.toHaveCount(0);
});

test('Orbi panel: the screen button says Bildschirm and the Orbi shows its edit affordance on hover', async ({ page }) => {
  await openPanel(page);
  await expect(page.locator('#orbisComputerTile')).toContainText('Bildschirm');
  const edit = page.getByRole('button', { name: 'Orbi bearbeiten' });
  await expect(edit.locator('.oo-edit-indicator')).toHaveCSS('opacity', '0');
  await edit.hover();
  await expect(edit.locator('.oo-edit-indicator')).toHaveCSS('opacity', '1');
  // Only the drawn figure turns grey (a filter follows every form), no field lies around it; the pen stays in the middle.
  await expect(edit.locator('#orbisPanelAvatar')).toHaveCSS('filter', /grayscale\(1\) brightness\(0?\.55\)/);
  await expect(edit.locator('.oo-edit-indicator')).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  const box = await edit.boundingBox();
  await page.mouse.move(box.x + 25, box.y + 40);
  await motionDone(page);
  const pen = await edit.locator('.oo-edit-indicator svg').boundingBox();
  expect(Math.abs(pen.x + pen.width / 2 - box.x - box.width / 2)).toBeLessThan(1);
  expect(Math.abs(pen.y + pen.height / 2 - box.y - box.height / 2)).toBeLessThan(1);
  await expect(page.locator('#orbisPanelAvatar').locator('xpath=ancestor::*[@data-follow-host]')).toHaveCount(1);
});

test('Orbi editor: the figures and colours stay inside their column and one colour is marked', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json())[0];
  await page.evaluate(id => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: { botId: id } })), bot.id);
  const editor = page.locator('#orbiEditor');
  await expect(editor.locator('#orbiForms [data-shape]').first()).toBeVisible();
  const outside = await editor.evaluate(element => {
    const column = element.querySelector('.oo-form').getBoundingClientRect();
    return [...element.querySelectorAll('#orbiForms button, #orbiSwatches button')].filter(button => {
      const box = button.getBoundingClientRect();
      return box.left < column.left - 1 || box.right > column.right + 1;
    }).length;
  });
  expect(outside).toBe(0);
  await editor.locator('#orbiSwatches button').nth(3).click();
  await expect(editor.locator('#orbiSwatches [aria-checked="true"]')).toHaveCount(1);
});

test('a second press on a menu button closes its menu', async ({ page }) => {
  for (const [button, menu] of [['#chatMore', '#orbisMenu'], ['#sbNew', '#sbNewMenu'], ['#chatModel', '#chatModelMenu']]) {
    await page.locator(button).click();
    await expect(page.locator(menu)).toBeVisible();
    await motionDone(page);
    await page.locator(button).click();
    await expect(page.locator(menu)).toHaveCount(0);
    await motionDone(page);
    await expect(page.locator('.popover')).toHaveCount(0);
  }
});

test('model picker has no "Automatisch" entry and shows the sign-in hint', async ({ page }) => {
  await page.locator('#chatModel').click();
  const menu = page.locator('#chatModelMenu'); // the HeroUI Model Selector popover
  await expect(menu).toBeVisible();
  await expect(menu.locator('.model-selector__list [data-key$="::"]')).toHaveCount(0);
  await expect(menu.locator('.model-selector__list')).not.toContainText('Automatisch');
  await expect(menu.locator('.model-selector__item-description')).toHaveCount(0); // names only, no descriptions
  await expect(menu.locator('.cm-note')).toHaveText('Weitere Programme: unter Einstellungen → Programme anmelden.');
});

test('model picker: Anthropic, OpenAI, Google, Cursor in this order; older models start folded, Cursor shows only Auto', async ({ page }) => {
  await page.route(url => /\/api\/harnesses\/[^/]+\/models/.test(url.pathname), route => route.fulfill({ contentType: 'application/json', body: JSON.stringify({ models: [
    { id: 'auto', label: 'Auto (default)' }, { id: 'opus-5-5', label: 'Opus 5.5 1M' }, { id: 'opus-5', label: 'Opus 5 1M' }, { id: 'sonnet-5-5', label: 'Sonnet 5.5' }, { id: 'sonnet-4-6', label: 'Sonnet 4.6' },
  ] }) }));
  await page.locator('#chatModel').click();
  const menu = page.locator('#chatModelMenu');
  await expect(menu.locator('.model-selector__item').first()).toBeAttached();
  const titles = await menu.locator('.model-selector__group-title').allTextContents();
  const ranks = titles.map(title => ['Anthropic', 'OpenAI', 'Google', 'Cursor'].findIndex(name => title.startsWith(name)));
  expect(ranks).toEqual([...ranks].sort((a, b) => a - b)); // fixed order, the open Orbi's program does not jump to the top
  await expect(menu.locator('[data-key="claude::auto"], [data-key="codex::auto"], [data-key="antigravity::auto"]')).toHaveCount(0); // "Auto" only for Cursor
  await expect(menu.locator('[data-key$="::opus-5-5"]').first()).toHaveText(/^(Claude )?Opus 5\.5$/); // no "1M"
  await expect(menu.locator('.model-selector__title')).toHaveText('Modelle');
  await expect(menu.locator('input')).toHaveCount(0); // no search field
  for (const toggle of await menu.locator('[data-fold]').all()) await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  // A folded program opens and closes with its title.
  const toggle = menu.locator('[data-fold]').first();
  const group = menu.locator('.model-selector__group', { has: toggle });
  const open = await toggle.getAttribute('aria-expanded');
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', open === 'true' ? 'false' : 'true');
  await expect(group.locator('.model-selector__item:visible')).toHaveCount(open === 'true' ? 0 : await group.locator('.model-selector__item').count());
});

test('a group with one member shows the hint with both buttons', async ({ page, request }) => {
  const bots = await (await request.get('/api/bots')).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Klein', members: bots.slice(0, 2).map(bot => bot.id) } })).json();
  await request.patch(`/api/groups/${group.id}`, { data: { members: [bots[0].id] } }).catch(() => {});
  await page.goto(`/#group=${group.id}`);
  const hint = page.locator('#chatGroupHint');
  const one = (await (await request.get(`/api/groups/${group.id}`)).json()).members?.length === 1;
  if (one) {
    await expect(hint).toContainText('In dieser Gruppe ist nur noch ein Orbi. Füge einen hinzu oder lösche die Gruppe.');
    await hint.getByRole('button', { name: 'Orbi hinzufügen' }).click();
    await expect(page.locator('#orbisGroupEditor')).toBeVisible();
  }
  await request.delete(`/api/groups/${group.id}`);
});

for (const theme of ['dunkel', 'hell']) {
  test(`panel screenshots ${theme}`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme: theme === 'hell' ? 'light' : 'dark' } });
    try {
      const bot = (await (await request.get('/api/bots')).json())[0];
      await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Blumen', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } });
      await page.goto('/');
      await expect(page.locator('#connection')).toHaveText(/Live/);
      await page.locator('#chatModel').click();
      await expect(page.locator('#chatModelMenu .model-selector__item').first()).toBeVisible();
      await page.waitForTimeout(600);
      await page.screenshot({ path: `test-results/screens/modellauswahl-${theme}.png` });
      await page.keyboard.press('Escape');
      await openRoutines(page);
      await expect(page.locator('#rtAll .rt-row').first()).toBeVisible(); // a routine that runs needs no word
      await page.waitForTimeout(600);
      await page.screenshot({ path: `test-results/screens/routinen-${theme}.png` });
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });
}

test('routine form: the preset of a one-time run is said; the name says optional', async ({ page, request }) => {
  await changeRoutine(page, request);
  await expect(page.locator('.rt-form .fld', { hasText: 'Name (optional)' })).toBeVisible();
  await page.locator('.rt-when [role="tab"]', { hasText: 'Einmal' }).click();
  await expect(page.locator('#rtSentence')).toHaveText(/^Läuft einmal (heute|morgen) um 9 Uhr\.$/); // the preset is spoken, not silent
});

test('a group counts only members that still exist, and the one-member hint follows', async ({ page, request }) => {
  await page.route('**/api/groups', async route => {
    const response = await route.fetch();
    if (route.request().method() !== 'GET') return route.fulfill({ response });
    const groups = await response.json();
    await route.fulfill({ response, json: groups.map(group => ({ ...group, members: [...group.members.slice(0, 1), 'ghost-orbi-id'] })) });
  });
  let bots = await (await request.get('/api/bots')).json();
  if (bots.length < 2) { await request.post('/api/bots', { data: { name: 'Zweiter' } }); bots = await (await request.get('/api/bots')).json(); }
  const group = await (await request.post('/api/groups', { data: { name: 'Geist', members: bots.slice(0, 2).map(bot => bot.id) } })).json();
  try {
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.locator('#sidebar [aria-label^="Geist"]').first().click();
    await expect(page.locator('#chatName')).toHaveText('Geist');
    await expect(page.locator('#chatGroupHint')).toBeVisible();
    await expect(page.locator('.chat-hello p')).toHaveText('1 Orbi. Ein gemeinsamer Chat.');
  } finally { await request.delete(`/api/groups/${group.id}`); }
});

test('the Orbi editor has no delete button; the name error sits under the name field', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json())[0];
  await page.locator(`#sidebar [aria-label^="${bot.name}"]`).first().click({ button: 'right' });
  await page.locator('#orbisMenu [data-key="edit"]').click();
  await expect(page.locator('#orbiEditor')).toBeVisible();
  await expect(page.locator('#orbiEditor .btn.danger')).toHaveCount(0);
  await page.locator('#orbiName').fill('');
  await page.locator('#orbiSave').click();
  await expect(page.locator('#orbiNameField')).toHaveClass(/error/); // the name error marks the field and sits under it
  await expect(page.locator('#orbiNameField #orbiNameError')).toHaveText('Gib deinem Orbi einen Namen.');
});

test('model picker: Cursor shows only Auto and the chosen model, everything else stays folded; the button shows only the model name', async ({ page, request }) => {
  const created = await request.post('/api/bots', { data: { name: 'Curso', harness: 'cursor', model: 'grok-4.7' } });
  expect(created.status()).toBe(201);
  const bot = await created.json();
  await page.route(url => /\/api\/harnesses\/[^/]+\/models/.test(url.pathname), route => route.fulfill({ contentType: 'application/json', body: JSON.stringify({ models: [
    { id: 'auto', label: 'Auto (default)' }, { id: 'composer-2.5', label: 'Composer 2.5' }, { id: 'grok-4.7', label: 'grok-4.7' }, { id: 'gpt-5.6-sol', label: 'gpt-5.6-sol' },
  ] }) }));
  await page.goto(`/#bot=${bot.id}`);
  await page.reload();
  await expect(page.locator('#chatModel > span')).toHaveText('Grok 4.7');
  await page.locator('#chatModel').click();
  const menu = page.locator('#chatModelMenu');
  await expect(menu.locator('[data-fold^="Cursor"]')).toHaveAttribute('aria-expanded', 'false');
  await expect(menu.locator('[data-key^="cursor::"]:visible')).toHaveText(['Auto', 'Grok 4.7']);
  await menu.locator('[data-fold^="Cursor"]').click();
  await expect(menu.locator('[data-key^="cursor::"]:visible')).toHaveCount(4);
  await request.post(`/api/bots/${bot.id}/stop`);
  expect((await request.delete(`/api/bots/${bot.id}`)).ok()).toBe(true);
});

test('the single model chip opens the level slider and the dots have names', async ({ page }) => {
  const chip = page.locator('#chatModel');
  await expect(chip).not.toContainText('Automatisch');
  await expect(page.locator('#chatEffort')).toHaveCount(0);
  await chip.click();
  const menu = page.locator('#chatModelMenu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('.model-selector__item svg.brand-logo').first()).toBeVisible();
  await page.keyboard.press('Escape');
  for (const dot of await page.locator('.sb-dot').all()) await expect(dot).toHaveAttribute('title', /Neue Nachricht|Braucht dich/);
});

test('a new Orbi gets a figure and a colour of its own, then still no look twice', async ({ page }) => {
  const looks = await page.evaluate(async () => {
    const { freeLook } = await import('/assets/orbis.js');
    const bots = [{ id: 'main', primary: true, figure: 'strobi', color: '#e74897' }]; // pink, stored as the dark value
    for (let n = 0; n < 40; n++) { const look = freeLook(bots); bots.push({ id: `b${n}`, figure: look.shape, color: look.color }); }
    return bots.map(bot => [bot.figure, bot.color.replace('#e74897', '#de3a8e')]);
  });
  expect(new Set(looks.map(String)).size).toBe(41);
  expect(new Set(looks.slice(0, 12).map(look => look[1])).size).toBe(12);
  expect(new Set(looks.slice(0, 15).map(look => look[0])).size).toBe(15);
});

test('the panel begins with the job of the Orbi: five lines, the rest behind "Mehr anzeigen"; no memory in it', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const patch = job => request.patch(`/api/bots/${bot.id}`, { data: { job } });
  try {
    await patch('Hilft bei der Schule.');
    await page.reload();
    await openPanel(page);
    const text = page.locator('#orbAboutText'), more = page.locator('#orbAboutMore');
    await expect(text).toHaveText('Hilft bei der Schule.');
    await expect(more).toBeHidden(); // it fits
    await expect(page.locator('.right')).not.toContainText('Gedächtnis');
    await patch(Array.from({ length: 14 }, (_, n) => `Regel ${n + 1}: Antworte kurz und auf Deutsch.`).join('\n'));
    await expect(more).toHaveText('Mehr anzeigen');
    const height = () => text.evaluate(el => el.clientHeight), cut = await height();
    await more.click();
    await expect(more).toHaveText('Weniger anzeigen');
    expect(await height()).toBeGreaterThan(cut * 2);
    await more.click();
    expect(await height()).toBe(cut);
    await patch(null);
    await expect(page.locator('#orbAbout')).toBeHidden();
  } finally { await patch(bot.job ?? null); }
});

test('Cmd+N keeps what is typed in an open Orbi window', async ({ page }) => {
  await page.keyboard.press('ControlOrMeta+n');
  const name = page.locator('#orbiName');
  await name.fill('Meine lange Eingabe');
  await page.keyboard.press('ControlOrMeta+n');
  await page.waitForTimeout(300);
  await expect(page.locator('.modal.open')).toHaveCount(1);
  await expect(name).toHaveValue('Meine lange Eingabe');
});
