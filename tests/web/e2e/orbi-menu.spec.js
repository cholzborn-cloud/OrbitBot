import { expect, test } from '@playwright/test';
import { motionDone, pasteText } from './helpers.js';

// The Orbi menu, its confirmations and the editors. Screenshots land in test-results/screens.
test.describe.configure({ mode: 'serial' });

const SHOTS = 'test-results/screens'; // not in Git
let bots = [], group;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'dark' } });
  bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova', 'Romy']) {
    if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
    bots = await (await request.get('/api/bots')).json();
  }
  const groups = await (await request.get('/api/groups')).json();
  group = groups.find(item => item.name === 'Team') || await (await request.post('/api/groups', { data: { name: 'Team', members: bots.slice(0, 2).map(bot => bot.id) } })).json();
});

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}
const botMenu = async (page, name) => {
  const menu = page.locator('#orbisMenu');
  await expect(async () => {
    await page.locator(`#sidebar [aria-label^="${name}"]`).first().click({ button: 'right', timeout: 3000 });
    await expect(menu).toBeVisible({ timeout: 3000 });
  }).toPass({ timeout: 15000 });
  await motionDone(page);
  return menu;
};

test('Orbi menu: "Chat leeren" is its own red row, one more red row opens a submenu with the three other destructive items', async ({ page }) => {
  const errors = await start(page);
  const nova = bots.find(bot => bot.name === 'Nova');
  const menu = await botMenu(page, nova.name);
  const actions = await menu.locator('.menu-item[data-key]').evaluateAll(list => list.map(row => row.dataset.key));
  expect(actions).toEqual(['pin', 'archive', 'category', 'edit', 'groups', 'pause', 'clear', 'destroy']); // files, routines and computer live in Details
  await expect(menu.locator('.menu-item--danger')).toHaveCount(2);
  await expect(menu.locator('[data-key="clear"]')).toHaveAttribute('title', 'Nachrichten weg, der Orbi bleibt');
  await expect(menu.locator('[data-key="pause"]')).toHaveAttribute('title', 'Nimmt keine neuen Aufgaben an');
  const row = menu.locator('[data-key="destroy"]');
  await expect(row).toHaveText('Löschen oder zurücksetzen'); // the chevron marks the submenu, no "…"
  await expect(row).toHaveAttribute('title', 'Seinen Arbeitsrechner oder den ganzen Orbi');
  await expect(row.locator('[data-slot="submenu-indicator"]')).toHaveCount(1); // the HeroUI submenu chevron
  await expect(row).toHaveAttribute('aria-haspopup', 'menu');
  expect(await row.evaluate(button => getComputedStyle(button).color)).toBe(await menu.locator('.menu-item--danger').first().evaluate(button => getComputedStyle(button).color));
  // by mouse: hover opens it beside the menu
  const submenu = page.locator('#orbisSubmenu');
  await row.hover();
  await expect(submenu).toBeVisible();
  const [m, s] = await Promise.all([menu.boundingBox(), submenu.boundingBox()]);
  expect(s.x).toBeGreaterThanOrEqual(m.x + m.width);
  const danger = submenu.locator('.menu-item--danger');
  await expect(danger).toHaveCount(3);
  expect(await submenu.locator('.menu-item[data-key]').evaluateAll(list => list.map(row => row.dataset.key))).toEqual(['reset', 'wipe', 'delete']);
  await expect(danger.nth(0)).toContainText('Arbeitsrechner zurücksetzen');
  await expect(danger.nth(1)).toContainText('Arbeitsrechner löschen');
  const subs = ['Installierte Programme weg, Dateien bleiben', 'Alle Dateien auf seinem Arbeitsrechner weg', 'Orbi, Chat, Routinen und Dateien weg'];
  for (const [index, sub] of subs.entries()) await expect(danger.nth(index)).toHaveAttribute('title', sub);
  await expect(danger.nth(2)).toContainText('Nova löschen');
  const red = await danger.evaluateAll(list => list.map(button => getComputedStyle(button).color));
  expect(new Set(red).size).toBe(1);
  await expect(menu.locator('[data-key="pin"]')).toHaveAttribute('title', 'Oben in der Seitenleiste festhalten');
  expect(errors).toEqual([]);
});

test('delete submenu by keyboard: ArrowRight opens it, Escape closes step by step', async ({ page }) => {
  await start(page);
  const menu = await botMenu(page, 'Nova');
  const submenu = page.locator('#orbisSubmenu');
  await menu.locator('[data-key="destroy"]').focus();
  await page.keyboard.press('ArrowRight');
  await expect(submenu).toBeVisible();
  await expect(submenu.locator('.menu-item').first()).toBeFocused();
  await page.keyboard.press('Escape'); // first the submenu ...
  await expect(submenu).toBeHidden();
  await expect(menu).toBeVisible();
  await expect(menu.locator('[data-key="destroy"]')).toBeFocused();
  await page.keyboard.press('Escape'); // ... then the menu
  await expect(menu).toBeHidden();
  // by click as well
  const again = await botMenu(page, 'Nova');
  await again.locator('[data-key="clear"]').click();
  await expect(page.getByRole('alertdialog')).toContainText('Alle Nachrichten in diesem Chat werden gelöscht');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Abbrechen' }).click();
});

test('"Chat leeren" asks and names what is lost; Abbrechen keeps everything', async ({ page }) => {
  await start(page);
  const menu = await botMenu(page, 'Nova');
  await menu.locator('[data-key="clear"]').click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('Alle Nachrichten in diesem Chat werden gelöscht');
  // The test server works right on this computer: the files of the programs stay there (the other sentence: settings-and-errors.spec.js).
  await expect(dialog).toContainText('Auch weg: das Arbeitsprotokoll dazu und erledigte Freigaben. Was die Programme der Orbis auf dem verbundenen Computer zu diesem Gespräch gespeichert haben, bleibt dort.');
  await expect(dialog).toContainText('Offene Freigaben und Bestellungen bleiben');
  await expect(dialog).toContainText('Nova selbst, die Routinen und der Arbeitsrechner bleiben');
  await expect(dialog.locator('.btn.danger')).toBeVisible(); // the confirm button is red
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(dialog).toHaveCount(0);
});

test('deleting an Orbi names its group and the group left with one member', async ({ page, request }) => {
  await start(page);
  const grouped = bots.find(bot => group.members.includes(bot.id));
  const menu = await botMenu(page, grouped.name);
  await menu.locator('[data-key="destroy"]').click();
  await page.locator('#orbisSubmenu [data-key="delete"]').click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText(`${grouped.name} verlässt die Gruppe „Team“`);
  await expect(dialog).toContainText('nur noch ein Mitglied');
  await expect(dialog).toContainText('Routinen');
  await expect(dialog).toContainText('Dateien');
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
  expect((await (await request.get('/api/bots')).json()).length).toBe(bots.length);
});

test('deleting an Orbi warns only of an order that is still open or unclear', async ({ page, request }) => {
  const nova = bots.find(bot => bot.name === 'Nova');
  let status = 'delivered';
  await page.route(`**/api/bots/${nova.id}/orders`, route => route.fulfill({ json: [{ id: 'o1', shop: 'Kaffeeshop', status }] }));
  await start(page);
  const dialog = page.getByRole('alertdialog');
  const ask = async key => {
    const menu = await botMenu(page, 'Nova');
    await menu.locator('[data-key="destroy"]').click();
    await page.locator(`#orbisSubmenu [data-key="${key}"]`).click();
    await expect(dialog).toBeVisible();
    await motionDone(page);
  };
  const cancel = async () => {
    await dialog.getByRole('button', { name: 'Abbrechen' }).click();
    await expect(dialog).toHaveCount(0);
  };
  await ask('delete');
  await expect(dialog).not.toContainText('Bestellung');
  await cancel();
  for (status of ['approved', 'paying', 'waiting_3ds', 'unknown']) {
    await ask('delete');
    await expect(dialog).toContainText('Die Bestellung bei „Kaffeeshop“ ist noch offen oder unklar');
    if (status === 'unknown') await page.screenshot({ path: `${SHOTS}/orbi-loeschen-bestellung-dunkel.png` });
    await cancel();
  }
  await request.put('/api/settings', { data: { theme: 'light' } });
  try {
    await start(page);
    await ask('delete');
    await expect(dialog).toContainText('Prüf danach Bank oder Bestellmail');
    await page.screenshot({ path: `${SHOTS}/orbi-loeschen-bestellung-hell.png` });
    await cancel();
    await ask('wipe');
    await expect(dialog).toContainText('Dateien aus euren Chats bleiben');
    await page.screenshot({ path: `${SHOTS}/orbi-rechner-loeschen-hell.png` });
    await cancel();
  } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
});

test('"Chat leeren" shows what the server keeps: the card of an unclear order', async ({ page }) => {
  const nova = bots.find(bot => bot.name === 'Nova');
  const card = { kind: 'block', v: 1, rev: 1, type: 'order', shop: 'Kaffeeshop', domain: 'shop.example', color: '#43a561', status: 'Unklar', state: 'unknown', items: 'Kaffeebohnen 1 kg', problem: true, orderId: 'o1', total: '12,90 €' };
  const message = { id: 900001, botId: nova.id, role: 'bot', text: '', card, createdAt: Date.now() };
  await page.route(`**/api/bots/${nova.id}/messages`, route => route.request().method() === 'DELETE' ? route.fulfill({ json: { ok: true, kept: [message] } }) : route.continue());
  await start(page);
  await page.locator('#sidebar [aria-label^="Nova"]').first().click();
  const menu = await botMenu(page, 'Nova');
  await menu.locator('[data-key="clear"]').click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Leeren' }).click();
  await expect(page.getByRole('button', { name: 'Ja, wurde bezahlt' })).toBeVisible();
});

test('group menu: "Chat leeren" and "Gruppe löschen" are direct red rows, no submenu', async ({ page }) => {
  await start(page);
  await page.locator('#sidebar [aria-label^="Team"]').first().click({ button: 'right' });
  const menu = page.locator('#orbisMenu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('[data-key="destroy"]')).toHaveCount(0);
  await expect(menu.locator('.menu-item--danger')).toHaveCount(2);
  expect(await menu.locator('.menu-item--danger').evaluateAll(rows => rows.map(row => row.title))).toEqual(['Nachrichten weg, die Gruppe bleibt', 'Gruppe und Chat weg, die Orbis bleiben']);
});

test('Orbi editor: opens on "Name und Aufgabe", has no model, labels shapes and colours in German, edits send no model', async ({ page }) => {
  const errors = await start(page);
  const nova = bots.find(bot => bot.name === 'Nova');
  const patches = [];
  page.on('request', req => {
    if (req.method() !== 'PATCH' || !req.url().includes(`/api/bots/${nova.id}`)) return;
    const body = req.postDataJSON();
    // Ignore the chat bar's background settleModel() migration when opening Nova's chat for the first time.
    if (body && 'job' in body) patches.push(body);
  });
  const menu = await botMenu(page, 'Nova');
  await menu.locator('[data-key="edit"]').click();
  const editor = page.locator('#orbiEditor');
  await expect(editor).toBeVisible();
  await expect(editor.locator('[role="tab"]')).toHaveCount(0); // look and name side by side, no tabs
  await expect(editor.locator('.oo-columns > .oo-form + .oo-customize')).toHaveCount(1); // look left, name and job right
  await expect(page.locator('#orbiName')).toBeVisible();
  await expect(editor.locator('#orbiModel, #orbiEffort, #orbiFast')).toHaveCount(0);
  await expect(editor.locator('.oo-columns')).not.toContainText('Modell'); // the model is chosen in the chat only
  await expect(editor.locator('#orbiDelete')).toHaveCount(0); // destructive actions live only in the menu
  await expect(editor.locator('.oo-advanced, #orbiManage')).toHaveCount(0); // every Orbi may manage the team, no switch
  await page.screenshot({ path: `${SHOTS}/orbi-editor-name-dunkel.png` });
  await expect(editor.locator('.oo-form')).toHaveText(''); // figures and colours without words; the names are for screen readers
  await expect(editor.getByRole('radiogroup', { name: 'Form' })).toHaveCount(1);
  await expect(editor.getByRole('radiogroup', { name: 'Farbe' })).toHaveCount(1);
  await expect(editor.locator('#orbiForms [role="radio"]')).toHaveCount(15);
  await expect(editor.locator('#orbiSwatches [role="radio"]')).toHaveCount(14);
  await expect(editor.locator('[data-color="#43a561"]')).toHaveAttribute('aria-label', 'Grün');
  await expect(editor.locator('[data-color="#199ecd"]')).toHaveAttribute('aria-label', 'Himmelblau');
  await expect(editor.locator('[data-shape="rundi"]')).toHaveAttribute('aria-label', 'Rundi');
  await page.waitForTimeout(300);
  await page.screenshot({ path: `${SHOTS}/orbi-editor-aussehen-dunkel.png` });
  const job = nova.job || '';
  await editor.locator('#orbiJob').fill('Prüft den Editor');
  await editor.locator('#orbiSave').click();
  await expect(editor).toHaveCount(0);
  expect(patches).toHaveLength(1);
  expect(patches[0].job).toBe('Prüft den Editor');
  for (const key of ['harness', 'model', 'effort', 'fast', 'name', 'figure', 'color']) expect(patches[0], key).not.toHaveProperty(key); // only what was changed
  await page.request.patch(`/api/bots/${nova.id}`, { data: { job } });
  expect(errors).toEqual([]);
});

test('new Orbi: the suggested name is selected on focus', async ({ page }) => {
  await start(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor')));
  const name = page.locator('#orbiName');
  await expect(name).toBeFocused();
  const selected = await name.evaluate(input => input.value.length > 0 && input.selectionStart === 0 && input.selectionEnd === input.value.length);
  expect(selected).toBe(true);
});

test('group editor: the member error goes away once 2 to 6 are chosen, no double hint, no gap above Name', async ({ page }) => {
  await start(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor')));
  const editor = page.locator('#orbisGroupEditor');
  await expect(editor.locator('#orbisGroupName')).toBeVisible();
  const top = await editor.locator('.dialog-header').evaluate(node => node.getBoundingClientRect().bottom);
  expect((await editor.locator('.fld').first().boundingBox()).y - top).toBeLessThan(32);
  await editor.locator('#orbisGroupName').fill('Test');
  const hint = editor.locator('#orbisGroupHint');
  await expect(hint).toHaveText('Wähle zwei bis sechs Orbis. Gewählt: 0'); // one text, always there
  await expect(hint).not.toHaveClass(/is-error/);
  await editor.locator('#orbisGroupSave').click();
  await expect(hint).toHaveClass(/is-error/); // red only after saving with a wrong count
  await expect(editor.locator('#orbisGroupMembers')).toHaveAttribute('aria-invalid', 'true');
  await expect(editor.locator('.oo-member').first()).toBeFocused();
  await expect(editor.locator('#orbisGroupError')).toHaveText('');
  await expect(editor.locator('#orbisGroupSave')).toBeEnabled();
  await expect(editor.locator('#orbisGroupMembers .oo-member').first()).toHaveAttribute('role', 'checkbox');
  await editor.locator('#orbisGroupMembers .oo-member').nth(0).click();
  await expect(hint).toHaveText('Wähle zwei bis sechs Orbis. Gewählt: 1');
  await expect(hint).toHaveClass(/is-error/);
  await editor.locator('#orbisGroupMembers .oo-member').nth(1).click();
  await expect(hint).toHaveText('Wähle zwei bis sechs Orbis. Gewählt: 2');
  await expect(hint).not.toHaveClass(/is-error/);
  await expect(editor.locator('#orbisGroupPreview > span')).toHaveCount(2);
  await expect(editor.locator('#orbisGroupMembers')).toHaveAttribute('aria-invalid', 'false');
});

test('group editor: saving with no name and no members marks both, the focus goes to the name (Nutzertest step 8)', async ({ page }) => {
  await start(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor')));
  const editor = page.locator('#orbisGroupEditor');
  const name = editor.locator('#orbisGroupName');
  await expect(name).toBeVisible();
  await expect(editor.locator('#orbisGroupNameError')).toBeHidden(); // no empty line before an error
  await editor.locator('#orbisGroupSave').click();
  await expect(name).toHaveAttribute('aria-invalid', 'true');
  await expect(editor.locator('#orbisGroupNameField')).toHaveClass(/\berror\b/);
  await expect(name).toHaveAccessibleDescription('Gib der Gruppe einen Namen.');
  await expect(editor.locator('#orbisGroupHint')).toHaveClass(/is-error/);
  await expect(editor.locator('#orbisGroupMembers')).toHaveAttribute('aria-invalid', 'true');
  await expect(name).toBeFocused(); // the first thing to fix
  await page.waitForTimeout(400);
  await page.screenshot({ path: `${SHOTS}/gruppe-neu-leer-gespeichert.png` });
  await page.keyboard.type('Reise');
  await expect(name).toHaveAttribute('aria-invalid', 'false');
  await expect(editor.locator('#orbisGroupNameField')).not.toHaveClass(/\berror\b/);
  await editor.locator('#orbisGroupSave').click(); // a name now, still no members: the focus goes to them
  await expect(editor.locator('.oo-member').first()).toBeFocused();
  await expect(name).toHaveAttribute('aria-invalid', 'false');
  await page.keyboard.press('Escape');
});

test('a name past the field limit is not cut silently: a note under the field says so (Nutzertest step 8)', async ({ page }) => {
  await start(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor')));
  const editor = page.locator('#orbisGroupEditor');
  const name = editor.locator('#orbisGroupName');
  await name.focus();
  await pasteText(page, 'Gruppe'.padEnd(73, 'x')); // a paste of 73 characters
  await expect(name).toHaveValue('Gruppe'.padEnd(60, 'x'));
  const note = editor.locator('#orbisGroupNameField > small.fld-limit');
  await expect(note).toHaveText('Höchstens 60 Zeichen, der Rest wurde nicht übernommen.');
  await page.screenshot({ path: `${SHOTS}/gruppe-name-zu-lang.png` });
  await page.keyboard.press('Backspace');
  await expect(note).toHaveCount(0);
  await page.keyboard.type('yz'); // typing past the limit drops the second key: the note comes back
  await expect(name).toHaveValue(`${'Gruppe'.padEnd(59, 'x')}y`);
  await expect(note).toHaveCount(1);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
});

test('every row of the Orbi menu, its submenu and the group menu fits: no fixed label ends in "…" (Nutzertest step 8)', async ({ page }) => {
  await start(page);
  const cut = locator => locator.locator('.menu-item [data-slot="label"]').evaluateAll(labels => labels.filter(label => label.scrollWidth > label.clientWidth).map(label => `${label.textContent} ${label.scrollWidth}/${label.clientWidth} menu ${label.closest('.popover').offsetWidth}`));
  const menu = await botMenu(page, 'Nova');
  expect(await cut(menu)).toEqual([]);
  await menu.locator('[data-key="destroy"]').click();
  const submenu = page.locator('#orbisSubmenu');
  await expect(submenu).toBeVisible();
  expect(await cut(submenu)).toEqual([]);
  for (const layer of [submenu, page.locator('#orbisMenu')]) {
    await page.keyboard.press('Escape');
    await expect(layer).toBeHidden();
  }
  await page.locator('#sidebar [aria-label^="Team"]').first().click({ button: 'right' });
  await expect(page.locator('#orbisMenu')).toBeVisible();
  expect(await cut(page.locator('#orbisMenu'))).toEqual([]);
  await page.keyboard.press('Escape');
});

test('a long one-word group name breaks inside the delete dialog instead of running past the card (Nutzertest step 8)', async ({ page, request }) => {
  const long = 'Langername'.repeat(6); // 60 characters, the field limit, no space
  const created = await (await request.post('/api/groups', { data: { name: long, members: bots.slice(0, 2).map(bot => bot.id) } })).json();
  try {
    await start(page);
    await page.locator(`#sidebar [aria-label^="${long}"]`).first().click({ button: 'right' });
    const menu = page.locator('#orbisMenu');
    await expect(menu).toBeVisible();
    await menu.locator('[data-key="delete"]').click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText(`Die Gruppe ${long} und ihr Chat werden entfernt`);
    const text = dialog.locator(':scope > p');
    expect(await text.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
    expect(await dialog.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
    await page.waitForTimeout(400);
    await page.screenshot({ path: `${SHOTS}/gruppe-loeschen-langer-name.png` });
    await dialog.getByRole('button', { name: 'Abbrechen' }).click();
  } finally { await request.delete(`/api/groups/${created.id}`); }
});

for (const theme of ['dunkel', 'hell']) {
  test(`screenshots ${theme}`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme: theme === 'hell' ? 'light' : 'dark' } });
    try {
      await start(page);
      const out = name => `${SHOTS}/${name}-${theme}.png`;
      let menu = await botMenu(page, 'Nova');
      await menu.locator('[data-key="destroy"]').click();
      await expect(page.locator('#orbisSubmenu')).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({ path: out('orbi-menue') });
      await page.screenshot({ path: `${SHOTS}/orbi-menue-loeschen-${theme}.png` });
      await page.keyboard.press('Escape'); await page.keyboard.press('Escape');
      await page.locator('#sidebar [aria-label^="Team"]').first().click({ button: 'right' });
      await expect(page.locator('#orbisMenu')).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({ path: out('gruppe-menue') });
      await page.keyboard.press('Escape');
      const grouped = bots.find(bot => group.members.includes(bot.id));
      menu = await botMenu(page, grouped.name);
      await menu.locator('[data-key="destroy"]').click();
      await page.locator('#orbisSubmenu [data-key="delete"]').click();
      await expect(page.getByRole('alertdialog')).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({ path: out('orbi-loeschen') });
      await page.getByRole('alertdialog').getByRole('button', { name: 'Abbrechen' }).click();
      if (theme === 'hell') { // the dark editor shots come from the editor test
        await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: { botId: document.querySelector('[data-chat]')?.dataset.chat } })));
        await expect(page.locator('#orbiEditor')).toBeVisible();
        await page.waitForTimeout(400);
        await page.screenshot({ path: out('orbi-editor-name') });
      }
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });
}
