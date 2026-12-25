import { expect, test } from '@playwright/test';
import { chooseOption, glided, motionDone, sampleMotion } from './helpers.js';

// Controls and layout, run in Chromium AND WebKit (the engine of the Mac app):
// no native <select> anywhere, ONE custom dropdown, and every moving part glides although its screen is rebuilt.

test.describe.configure({ mode: 'serial' });

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  // three Orbis: the main Orbi is a tile, the sidebar test needs two rows below it
  for (const name of ['Orbi', 'Nova', 'Romy']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);
/** Opens a settings page and waits until it is really the one shown: its menu entry is current and its content has loaded. */
async function openSettingsPage(page, name) {
  await settings(page, name);
  await expect(page.locator(`.st-nav [data-page="${name}"]`)).toHaveAttribute('aria-current', 'page');
  await expect(page.locator('#settingsContent')).toBeVisible();
  await expect(page.locator('#settingsContent .st-load')).toHaveCount(0); // not "wird geladen" any more
  await expect(page.locator('#settingsContent > *').first()).toBeAttached();
  await motionDone(page); // the page fades in
}

test('no native select anywhere: settings pages, vault dialog, Orbi editor, emoji picker', async ({ page }) => {
  const errors = await start(page);
  for (const name of ['general', 'appearance', 'profile', 'knowledge', 'usage', 'workspace', 'security', 'vault']) {
    await openSettingsPage(page, name);
    expect(await page.locator('select').count(), name).toBe(0);
  }
  await page.locator('[data-action="open-vault"]').click();
  await page.locator('#vaultKind [data-key="address"]').click(); // an address has the "Land" choice (the kind was once a fully native select)
  await expect(page.locator('#vaultCountry')).toHaveJSProperty('tagName', 'ORBIT-CELL-SELECT');
  expect(await page.locator('select').count()).toBe(0);
  await chooseOption(page, '#vaultCountry', await page.locator('#vaultCountry').evaluate(element => element.options[1].value)); // opens above the dialog (z-index)
  await expect(page.locator('#vaultCountry')).not.toHaveJSProperty('value', 'DE');
  await page.keyboard.press('Escape');
  await expect(page.locator('#vaultCountry')).toHaveCount(0);
  await page.goto('/'); // leaves the settings
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor')));
  await expect(page.locator('#orbiName')).toBeVisible(); // the editor opens on "Name und Aufgabe"; the model is chosen in the chat, not here
  expect(await page.locator('select').count()).toBe(0);
  await expect(page.locator('#orbiModel, #orbiEffort')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('the dropdown opens the one menu look and is fully keyboard-operable', async ({ page }) => {
  const errors = await start(page);
  await settings(page, 'vault');
  await page.locator('[data-action="open-vault"]').click();
  await page.locator('#vaultKind [data-key="address"]').click();
  const trigger = page.locator('#vaultCountry .select__trigger');
  await expect(trigger).toBeVisible();
  expect(await trigger.evaluate(element => element.offsetHeight)).toBe(40); // as high as every field; the layout height, not the one while the dialog still scales in
  await trigger.focus();
  await page.keyboard.press('Enter');
  const list = page.locator('.cell-select__popover:not([data-exiting])');
  await expect(list).toBeVisible();
  await expect(list.locator('[role="listbox"]')).toBeAttached();
  await expect(trigger).toHaveAttribute('aria-expanded', 'true');
  await expect(list.locator('[role="option"][aria-selected="true"]')).toBeFocused(); // focus starts on the chosen row
  const radius = await list.evaluate(element => getComputedStyle(element).borderRadius);
  expect(radius).toBe('19px'); // same corner as the sidebar profile menu
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('End');
  await page.keyboard.press('Home');
  await page.keyboard.press('Escape');
  await expect(list).toHaveCount(0);
  await expect(page.locator('#vaultCountry')).toHaveCount(1); // Escape closed the list, not the dialog
  await expect(trigger).toBeFocused(); // focus returns to the button
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  await trigger.press('ArrowDown');
  await page.keyboard.type('S'); // type-ahead (any row starting with it: Schweiz)
  await page.keyboard.press('Enter');
  await expect(list).toHaveCount(0);
  await expect(trigger).toBeFocused();
  await chooseOption(page, '#vaultCountry', 'DE');
  await expect(page.locator('#vaultCountry')).toHaveJSProperty('value', 'DE');
  expect(errors).toEqual([]);
});

test('a dropdown choice in settings is saved and survives the page rebuild (focus stays on it)', async ({ page, request }) => {
  const errors = await start(page);
  await settings(page, 'workspace');
  const dropdown = page.locator('#settingsDefaultProgram');
  if (!await dropdown.count()) { test.skip(true, 'no program installed on this machine'); return; }
  const options = await dropdown.evaluate(element => element.options.map(option => option.value));
  const original = await dropdown.evaluate(element => element.value);
  const other = options.find(value => value !== original) ?? original;
  await chooseOption(page, '#settingsDefaultProgram', other);
  await expect(page.locator('#settingsDefaultProgram')).toHaveJSProperty('value', other);
  expect((await (await request.get('/api/settings')).json()).defaultHarness).toBe(other);
  await expect(page.locator('#settingsDefaultProgram .select__trigger')).toBeFocused(); // the rebuild keeps focus on the dropdown
  await chooseOption(page, '#settingsDefaultProgram', original); // put the setting back
  await expect(page.locator('#settingsDefaultProgram')).toHaveJSProperty('value', original);
  expect(errors).toEqual([]);
});

test('the HeroUI settings switch thumb slides and keeps its saved state', async ({ page }) => {
  const errors = await start(page);
  await settings(page, 'general');
  const toggle = '#settingsContent input[data-toggle="sound"]';
  const thumb = '#settingsContent .st-switch:has(input[data-toggle="sound"]) .switch__thumb';
  await expect(page.locator(toggle)).toBeAttached();
  await motionDone(page);
  const samples = await sampleMotion(page, { click: toggle, watch: thumb });
  const { distinct, animated } = glided(samples);
  expect(animated, JSON.stringify(samples.slice(0, 8))).toBe(true);
  expect(distinct, JSON.stringify(samples.slice(0, 8))).toBeGreaterThan(2);
  await page.locator(toggle).evaluate(element => element.click()); // back to the saved state
  expect(errors).toEqual([]);
});

test('a HeroUI settings segment glides after its page is rebuilt', async ({ page }) => {
  const errors = await start(page);
  await settings(page, 'appearance');
  const group = '#settingsContent .segment.st-pills';
  await expect(page.locator(`${group} .segment__indicator`).first()).toBeAttached();
  await motionDone(page);
  const current = await page.locator(`${group} button[data-selected="true"]`).first().textContent();
  const other = page.locator(`${group} button:not([data-selected="true"])`).first();
  const value = await other.getAttribute('data-value');
  const samples = await sampleMotion(page, { click: `${group} button:not([data-selected="true"])`, watch: group, slider: true });
  const { distinct, animated } = glided(samples);
  expect(animated, JSON.stringify(samples.slice(0, 8))).toBe(true);
  expect(distinct).toBeGreaterThan(2);
  // put the setting back
  await page.locator(`${group} button`, { hasText: current.trim() }).first().click();
  expect(value).toBeTruthy();
  expect(errors).toEqual([]);
});

/**
 * Clicks a settings pill (`setting` = `value`) and records its indicator every frame into sessionStorage, so a reload
 * keeps the record: when (ms after the click), where (left edge), how many animations run on it, and whether the
 * segment has been rebuilt (the server's answer repaints the page) or the page is going away.
 */
const recordPill = (page, setting, value) => page.evaluate(({ setting, value }) => {
  const find = () => document.querySelector(`#settingsContent .segment:has([data-setting="${setting}"])`);
  const first = find();
  const start = performance.now();
  const samples = [];
  let leaving = false;
  window.addEventListener('orbit:language-reload', () => { leaving = true; });
  const read = () => {
    const seg = find(), indicator = seg?.querySelector('.segment__indicator');
    if (!indicator) return;
    samples.push({ at: performance.now() - start, left: indicator.getBoundingClientRect().left, animations: indicator.getAnimations().length, rebuilt: seg !== first, leaving });
    sessionStorage.setItem('pill-record', JSON.stringify(samples));
  };
  read();
  first.querySelector(`[data-value="${value}"]`).click();
  const loop = () => { read(); if (performance.now() - start < 1500) requestAnimationFrame(loop); };
  requestAnimationFrame(loop);
  const target = first.querySelector(`[data-value="${value}"]`).getBoundingClientRect().left;
  return { target, from: samples[0].left };
}, { setting, value });

/** One glide: it starts at `from`, moves only toward `target` (never back), and ends on it (within `near` px: the last
 *  frame before a reload can fall into the glide's slow tail). */
function expectOneGlide(samples, { from, target }, label, near = 1) {
  const lefts = samples.map(sample => sample.left);
  const direction = Math.sign(target - from);
  for (let index = 1; index < lefts.length; index++) expect((lefts[index] - lefts[index - 1]) * direction, `${label}: no step back ${JSON.stringify(lefts)}`).toBeGreaterThan(-0.5);
  expect(new Set(lefts.map(Math.round)).size, `${label}: in between places ${JSON.stringify(lefts)}`).toBeGreaterThan(2);
  expect(Math.abs(lefts.at(-1) - target), `${label}: ends on the choice`).toBeLessThan(near);
}

test('a settings pill glides on the click, before the server answers, and on through the rebuild without a jump back', async ({ page, request }) => {
  const errors = await start(page);
  let delay = 0;
  await page.route(url => url.pathname === '/api/settings', async route => {
    if (route.request().method() === 'PUT') await new Promise(resolve => setTimeout(resolve, delay));
    return route.continue();
  });
  await openSettingsPage(page, 'profile');
  for (const [wait, value] of [[0, 'long'], [200, 'short'], [700, 'long']]) {
    delay = wait;
    await motionDone(page);
    const ends = await recordPill(page, 'replyLength', value);
    await expect(page.locator(`#settingsContent [data-setting="replyLength"][data-value="${value}"]`)).toHaveAttribute('data-selected', 'true');
    await expect.poll(() => page.evaluate(() => JSON.parse(sessionStorage.getItem('pill-record')).at(-1).at), { timeout: 5000 }).toBeGreaterThan(Math.max(900, wait + 400));
    const samples = await page.evaluate(() => JSON.parse(sessionStorage.getItem('pill-record')));
    const label = `server answer after ${wait} ms`;
    expect(samples.some(sample => sample.rebuilt), label).toBe(true); // the answer repainted the page
    if (wait) expect(samples.filter(sample => !sample.rebuilt).some(sample => Math.abs(sample.left - ends.from) > 1), `${label}: moves before the answer`).toBe(true);
    expectOneGlide(samples, ends, label);
  }
  await request.put('/api/settings', { data: { replyLength: 'medium' } });
  expect(errors).toEqual([]);
});

test('the language menu filters both names, restores focus and changes the language by keyboard', async ({ page, request }) => {
  await request.put('/api/settings', { data: { language: 'de' } });
  try {
    await start(page);
    await openSettingsPage(page, 'general');
    const trigger = page.locator('#settingsLanguage .select__trigger');
    await trigger.press('Enter');
    const menu = page.locator('.select__popover--search:not([data-exiting])');
    const search = menu.getByRole('searchbox');
    await expect(search).toBeFocused();
    await expect(menu.getByRole('option')).toHaveText(['System befolgen', 'Deutsch', 'Englisch']);
    const system = menu.getByRole('option', { name: 'System befolgen' });
    const divider = () => system.evaluate(row => getComputedStyle(row, '::after').height);
    expect(await divider()).toBe('1px');
    await search.fill('sys');
    await expect(menu.getByRole('option')).toHaveCount(1);
    expect(await divider()).not.toBe('1px');
    await search.fill('xyz');
    await expect(menu.getByRole('status')).toHaveText('Keine Treffer');
    await menu.getByRole('button', { name: 'Suche leeren' }).click();
    await expect(menu.getByRole('option')).toHaveCount(3);
    await search.press('Escape');
    await expect(trigger).toBeFocused();
    await trigger.press('ArrowDown');
    await search.fill('english');
    await expect(menu.getByRole('option')).toHaveText(['Englisch']);
    await search.press('ArrowDown');
    await expect(menu.getByRole('option')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(trigger).toHaveText('English');
  } finally {
    await page.goto('about:blank');
    await request.put('/api/settings', { data: { language: 'de' } });
  }
});

test('follow system survives reload and ignores another device language until explicitly changed', async ({ page, request }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await request.put('/api/settings', { data: { language: 'de' } });
  try {
    await start(page);
    await openSettingsPage(page, 'general');
    const trigger = page.locator('#settingsLanguage .select__trigger');
    await trigger.click();
    const menu = page.locator('.select__popover--search');
    await expect(menu.getByRole('searchbox')).toBeFocused();
    expect(await menu.evaluate(element => element.getAnimations().length)).toBe(0);
    await menu.getByRole('option', { name: 'System befolgen' }).click();
    await expect.poll(() => page.evaluate(() => localStorage.getItem('orbit.lang'))).toBe('system');
    await request.put('/api/settings', { data: { language: 'en' } });
    await page.reload();
    await expect(trigger).toHaveText('System befolgen');
    await expect(page.locator('html')).toHaveAttribute('lang', 'de');
    await chooseOption(page, '#settingsLanguage', 'en');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(trigger).toHaveText('English');
  } finally {
    await page.goto('about:blank');
    await request.put('/api/settings', { data: { language: 'de' } });
  }
});

test('with reduced motion the HeroUI switch jumps without an animation', async ({ browser }) => {
  const context = await browser.newContext({ reducedMotion: 'reduce', viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  const errors = await start(page);
  await settings(page, 'general');
  const toggle = '#settingsContent input[data-toggle="sound"]';
  const thumb = '#settingsContent .st-switch:has(input[data-toggle="sound"]) .switch__thumb';
  await expect(page.locator(toggle)).toBeAttached();
  await motionDone(page);
  const samples = await sampleMotion(page, { click: toggle, watch: thumb, ms: 450 });
  expect(glided(samples).animated).toBe(false);
  await page.locator(toggle).evaluate(element => element.click());
  expect(errors).toEqual([]);
  await context.close();
});

test('a tall dialog in a small window keeps its title and buttons in view while the middle scrolls', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 640 });
  const errors = await start(page);
  await settings(page, 'vault');
  await page.locator('[data-action="open-vault"]').click();
  await page.locator('#vaultKind [data-key="address"]').click(); // the longest form
  const card = page.locator('.dialog');
  await expect(card).toBeVisible();
  await motionDone(page); // the card scales in: measure when it has settled
  expect(await card.evaluate(element => element.scrollHeight > element.clientHeight)).toBe(true); // it really is taller than the window
  await card.evaluate(element => { element.scrollTop = element.scrollHeight; });
  const box = await card.boundingBox();
  for (const selector of ['.dialog-header h2', '.dialog-footer .btn.primary']) {
    const inner = await card.locator(selector).boundingBox();
    expect(inner.y, selector).toBeGreaterThanOrEqual(box.y - 1);
    expect(inner.y + inner.height, selector).toBeLessThanOrEqual(box.y + box.height + 1);
  }
  await card.evaluate(element => { element.scrollTop = 0; });
  const head = await card.locator('.dialog-header h2').boundingBox();
  expect(head.y).toBeGreaterThanOrEqual(box.y - 1);
  expect(errors).toEqual([]);
});

test('a dialog with nothing to focus puts focus on its card, and Escape closes the sign-in style dialog', async ({ page }) => {
  const errors = await start(page);
  await page.evaluate(async () => {
    const { modal } = await import('/assets/core/ui.js');
    modal({ title: 'Nur Text', body: '<form hidden><input></form><div>Bild</div>' });
  });
  await expect(page.locator('.dialog')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('.dialog')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('every delete button in settings has the one danger style, and an exception goes without a question', async ({ page, request }) => {
  const rule = await (await request.post('/api/approval-rules', { data: { reason: 'geld', mode: 'ask' } })).json();
  const errors = await start(page);
  await settings(page, 'security');
  const remove = page.locator(`[data-rule-delete="${rule.id}"]`);
  await expect(remove).toHaveClass(/\bdanger\b/);
  await remove.click(); // no question (ADR 33): the exception stays one click away below the list
  await expect(page.locator('[role="alertdialog"]')).toHaveCount(0);
  await expect(remove).toHaveCount(0);
  for (const name of ['general', 'workspace', 'security', 'vault']) {
    await openSettingsPage(page, name);
    const plain = await page.locator('#settingsContent button').evaluateAll(buttons => buttons.filter(button => /^(Löschen|Entfernen|Trennen|Zurücksetzen|Leeren)$/.test(button.textContent.trim()) && !button.classList.contains('danger')).map(button => button.textContent.trim()));
    expect(plain, name).toEqual([]);
  }
  expect(errors).toEqual([]);
});

test('onboarding buttons are all the one large primary button', async ({ page }) => {
  const errors = await start(page);
  const sizes = await page.evaluate(async () => {
    const css = await (await fetch('/assets/onboarding.css')).text();
    const js = await (await fetch('/assets/onboarding.js')).text();
    return { fill: /ob-text-fill/.test(css + js), small: /setup-knopf/.test(css), large: (js.match(/btn primary large ob-large/g) || []).length };
  });
  expect(sizes.fill).toBe(false);
  expect(sizes.small).toBe(false);
  expect(sizes.large).toBeGreaterThan(5); // "Los geht's", "Weiter" (every step) and "Zum Chat"
  expect(errors).toEqual([]);
});

test('the header pill opens the right panel for an Orbi AND for a group; the menu is behind "…"', async ({ page, request }) => {
  const bots = await (await request.get('/api/bots')).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Panelgruppe', members: [bots[0].id, bots[1].id] } })).json();
  const errors = await start(page);
  await expect(page.locator('#chatMore')).toHaveAttribute('aria-haspopup', 'menu');
  await page.locator('#pill').click();
  await expect(page.locator('body.panel')).toHaveCount(1);
  await expect(page.locator('.right .oo-tabs')).toBeVisible(); // an Orbi: tabs
  await page.locator('#chatMore').click();
  await expect(page.locator('#orbisMenu')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.goto(`/#group=${group.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await motionDone(page);
  await page.locator('#pill').click();
  await expect(page.locator('body.panel')).toHaveCount(1);
  await expect(page.locator('.right .oo-group-row')).toHaveCount(2); // the group's members
  await expect(page.locator('.right .oo-tabs')).toBeHidden();
  await expect(page.locator('.right #orbisPanelAvatar .stack')).toHaveCount(1); // the one group avatar: stacked members
  await page.locator('#chatMore').click();
  await expect(page.locator('#orbisMenu')).toBeVisible();
  await page.keyboard.press('Escape');
  await request.delete(`/api/groups/${group.id}`);
  expect(errors).toEqual([]);
});

test('ONE selection highlight in the sidebar: it sits exactly on the chosen tile or row and glides between them', async ({ page }) => {
  const errors = await start(page);
  await motionDone(page);
  const state = () => page.evaluate(() => {
    const box = element => { const r = element.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)]; };
    const current = document.querySelector('.sb-tile[aria-current="true"], .sb-row[aria-current="true"]');
    return { highlights: document.querySelectorAll('.sb-select').length, on: document.querySelector('#sbSelect').classList.contains('on'), highlight: box(document.querySelector('#sbSelect')), current: current && box(current), tileBackground: document.querySelector('.sb-tile') && getComputedStyle(document.querySelector('.sb-tile[aria-current="true"]') || document.body).backgroundColor };
  });
  const rows = page.locator('#sidebar .sb-row'), tile = page.locator('#sidebar .sb-tile').first();
  await expect(rows.nth(1)).toBeVisible();
  await rows.nth(1).click();
  await expect(page.locator('#sidebar .sb-row[aria-current="true"]')).toHaveCount(1);
  await expect.poll(async () => { const s = await state(); return JSON.stringify(s.highlight) === JSON.stringify(s.current); }).toBe(true);
  const onRow = await state();
  expect(onRow.highlights).toBe(1);
  expect(onRow.on).toBe(true);
  // tile -> row and back: the one highlight plays a transform animation (it is not two elements fading)
  await page.evaluate(() => { window.__sel = []; const slider = document.querySelector('#sbSelect'); const sample = () => window.__sel.push(slider.getAnimations().length); const loop = () => { sample(); requestAnimationFrame(loop); }; loop(); setInterval(sample, 4); slider.addEventListener('transitionrun', sample); });
  await tile.click();
  await expect.poll(async () => { const s = await state(); return JSON.stringify(s.highlight) === JSON.stringify(s.current); }).toBe(true);
  await page.mouse.move(800, 500); // off the tile: no hover fill
  await motionDone(page);
  const onTile = await state();
  expect(onTile.highlight).not.toEqual(onRow.highlight);
  expect(onTile.tileBackground).toBe('rgba(0, 0, 0, 0)'); // the tile has no fill of its own
  expect(await page.evaluate(() => Math.max(...window.__sel))).toBeGreaterThan(0);
  expect(errors).toEqual([]);
});

test('the model is chosen only in the chat; Nutzung is statistics only; Programme is one card on its own page', async ({ page }) => {
  const errors = await start(page);
  await openSettingsPage(page, 'usage');
  await expect(page.locator('#settingsModelBot, #settingsDefaultModel')).toHaveCount(0); // no model setting on the statistics page
  await settings(page, 'workspace');
  await expect(page.locator('#settingsModelBot, #settingsDefaultModel')).toHaveCount(0); // ADR 15: no second model picker
  await settings(page, 'programs');
  await expect(page.locator('#settingsContent .st-programs.card')).toHaveCount(1); // Programme: one grouped card
  await expect(page.locator('#settingsContent .st-program').first()).toBeVisible();
  expect(await page.locator('#settingsContent .st-arrow').count()).toBe(0);
  expect(errors).toEqual([]);
});
