import { expect, test } from '@playwright/test';
import { onMac } from './helpers/on-mac.js';

// Settings and editors when something else happens at the same time: a second window, a slow or failing server, a reload.
const openSettings = (page, name, anchor) => page.evaluate(detail => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail, cancelable: true })), { page: name, anchor });
const start = async (page, settings = {}) => {
  await page.request.put('/api/settings', { data: { setupDone: true, language: 'de', theme: 'dark', ...settings } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
};
const saved = async page => (await page.request.get('/api/settings')).json();
const newBot = async (request, name, more = {}) => {
  const bot = await (await request.post('/api/bots', { data: { name, harness: 'codex', ...more } })).json();
  await request.post(`/api/bots/${bot.id}/stop`, { data: {} });
  return bot;
};
const edit = (page, id) => page.evaluate(async bot => {
  const [{ openEditor }, { botById }] = await Promise.all([import('/assets/orbis.js'), import('/assets/core/app.js')]);
  openEditor(botById(bot));
}, id);

test.afterEach(async ({ request }) => {
  await request.put('/api/settings', { data: { maxConcurrentRuns: null, theme: 'dark', language: 'de', replyLength: 'medium' } });
});

test('the second window follows Proactive, exceptions, the vault and skills', async ({ page, context, request }) => {
  await start(page);
  const other = await context.newPage();
  await start(other);
  const cleanup = [];
  try {
    await openSettings(other, 'general');
    const proactive = other.locator('[data-toggle="checkin.enabled"]');
    await expect(proactive).toBeVisible();
    await other.waitForTimeout(1000); // what the page loads by itself is over
    const before = await proactive.isChecked();
    await request.put('/api/checkin', { data: { enabled: !before } });
    cleanup.push(() => request.put('/api/checkin', { data: { enabled: before } }));
    await expect(proactive).toBeChecked({ checked: !before });

    await openSettings(other, 'security');
    await expect(other.locator('#sec-apps')).toBeVisible();
    const rule = await (await request.post('/api/approval-rules', { data: { reason: 'dauerhaft', mode: 'ask', contains: 'Zweitfenster-App' } })).json();
    await expect(other.locator('#sec-apps')).toContainText('Zweitfenster-App');
    await request.delete(`/api/approval-rules/${rule.id}`);
    await expect(other.locator('#sec-apps')).not.toContainText('Zweitfenster-App');

    await openSettings(other, 'vault');
    await expect(other.locator('[data-action="open-vault"]')).toBeVisible();
    const entry = await (await request.post('/api/secrets', { data: { name: 'Zweitfenster-Notiz', kind: 'note', values: { note: 'erfunden' } } })).json();
    await expect(other.locator('.vt-row', { hasText: 'Zweitfenster-Notiz' })).toBeVisible();
    await request.delete(`/api/secrets/${entry.id}`);
    await expect(other.locator('.vt-row', { hasText: 'Zweitfenster-Notiz' })).toHaveCount(0);

    await openSettings(other, 'skills');
    await expect(other.locator('#settingsContent h1')).toHaveText('Skills');
    await request.post('/api/skills', { data: { name: 'zweitfenster', title: 'Zweitfenster-Skill', description: 'Probe', body: 'Nichts tun.' } });
    cleanup.push(() => request.delete('/api/skills/zweitfenster'));
    await expect(other.locator('#settingsContent')).toContainText('Zweitfenster-Skill');
  } finally { for (const undo of cleanup) await undo(); }
});

test('the event of a changed list names the area and nothing else', async ({ page, request }) => {
  await start(page);
  await page.evaluate(async () => { window.seen = []; (await import('/assets/core/app.js')).onServerEvent(value => { if (value.type === 'changed') window.seen.push(value); }); });
  const entry = await (await request.post('/api/secrets', { data: { name: 'Stille Notiz', kind: 'note', values: { note: 'erfunden-geheim' } } })).json();
  await expect.poll(() => page.evaluate(() => window.seen)).toEqual([{ type: 'changed', area: 'vault' }]);
  await request.delete(`/api/secrets/${entry.id}`);
});

test('an own MCP server added in another window shows in the open list', async ({ page, request }) => {
  await start(page);
  await openSettings(page, 'providers', 'connected');
  await expect(page.locator('.pv-tabs')).toBeVisible();
  const server = await (await request.post('/api/mcp', { data: { name: 'zweitfenster', url: 'https://mcp.example.com' } })).json();
  await expect(page.locator('.pv-own')).toContainText('zweitfenster');
  await request.delete(`/api/mcp/${server.id}`);
  await expect(page.locator('.pv-own')).toBeHidden();
});

test('the Orbi editor saves only what was changed in it', async ({ page, request }) => {
  const bot = await newBot(request, 'Teilbar');
  try {
    await start(page);
    await edit(page, bot.id);
    await page.locator('#orbiName').fill('Teilbar neu');
    const version = (await (await request.get('/api/bots')).json()).find(item => item.id === bot.id).version;
    await request.patch(`/api/bots/${bot.id}`, { data: { job: 'Neue Aufgabe von nebenan', version } });
    await expect.poll(() => page.evaluate(async id => (await import('/assets/core/app.js')).botById(id).job, bot.id)).toBe('Neue Aufgabe von nebenan');
    await page.locator('#orbiSave').click();
    await expect(page.locator('#orbiEditor')).toHaveCount(0);
    expect((await (await request.get('/api/bots')).json()).find(item => item.id === bot.id)).toMatchObject({ name: 'Teilbar neu', job: 'Neue Aufgabe von nebenan' });
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('an Orbi deleted meanwhile is not created again by saving its editor', async ({ page, request }) => {
  const bot = await newBot(request, 'Verschwunden');
  await start(page);
  await edit(page, bot.id);
  await page.locator('#orbiJob').fill('Kommt nicht wieder');
  await request.delete(`/api/bots/${bot.id}`);
  await expect.poll(() => page.evaluate(async id => !!(await import('/assets/core/app.js')).botById(id), bot.id)).toBe(false);
  await page.locator('#orbiSave').click();
  await expect(page.locator('#orbiEditorError')).toContainText('gibt es nicht mehr');
  expect((await (await request.get('/api/bots')).json()).filter(item => item.name === 'Verschwunden')).toEqual([]);
});

test('the group editor saves only what was changed in it', async ({ page, request }) => {
  const bots = [await newBot(request, 'Gruppe Eins'), await newBot(request, 'Gruppe Zwei')];
  const group = await (await request.post('/api/groups', { data: { name: 'Teilgruppe', members: bots.map(bot => bot.id), instruction: 'alt' } })).json();
  try {
    await start(page);
    await page.evaluate(async id => { const [{ openGroupEditor }, { groupById }] = await Promise.all([import('/assets/orbis.js'), import('/assets/core/app.js')]); openGroupEditor(groupById(id)); }, group.id);
    await page.locator('#orbisGroupName').fill('Teilgruppe neu');
    await request.patch(`/api/groups/${group.id}`, { data: { instruction: 'neu von nebenan' } });
    await page.locator('#orbisGroupSave').click();
    await expect(page.locator('#orbisGroupEditor')).toHaveCount(0);
    expect((await (await request.get('/api/groups')).json()).find(item => item.id === group.id)).toMatchObject({ name: 'Teilgruppe neu', instruction: 'neu von nebenan' });
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});

test('the number of Orbis at once is kept when the page is reloaded right after the choice', async ({ page }) => {
  await start(page, { maxConcurrentRuns: 3 });
  await openSettings(page, 'general');
  await page.locator('[data-anchor="runs"]').getByRole('button', { name: /^Erhöhen/ }).click();
  await page.reload();
  await expect.poll(async () => (await saved(page)).maxConcurrentRuns).toBe(4);
});

test('typed shared instructions survive the reload of a language change', async ({ page }) => {
  await start(page);
  await openSettings(page, 'profile');
  await page.locator('[data-instructions]').fill('Noch nicht gespeichert');
  await openSettings(page, 'general');
  const reloaded = page.waitForEvent('load');
  await page.evaluate(async () => { (await import('/assets/core/app.js')).saveSettings({ language: 'en' }); });
  await reloaded;
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await openSettings(page, 'profile');
  await expect(page.locator('[data-instructions]')).toHaveValue('Noch nicht gespeichert');
  await expect(page.locator('[data-action="save-instructions"]')).toBeEnabled();
});

test('two quick choices: the last one stays shown and is what is saved', async ({ page }) => {
  await start(page, { replyLength: 'medium' });
  await openSettings(page, 'profile');
  const field = page.locator('#setting-replyLength');
  await expect.poll(() => field.evaluate(host => host.value)).toBe('medium');
  let waiting = 0;
  await page.route('**/api/settings', async route => {
    if (route.request().method() !== 'PUT') return route.fallback();
    waiting += 1;
    await new Promise(resolve => setTimeout(resolve, waiting === 1 ? 900 : 300)); // the first answer comes last
    return route.continue();
  });
  const shown = [];
  await page.exposeFunction('noteChoice', value => { shown.push(value); });
  await page.evaluate(() => { setInterval(() => window.noteChoice(document.querySelector('#setting-replyLength')?.value), 30); });
  const pick = value => field.evaluate((input, next) => { input.value = next; input.dispatchEvent(new Event('change', { bubbles: true })); }, value);
  await pick('short'); await pick('long');
  await expect.poll(async () => (await saved(page)).replyLength).toBe('long');
  await page.waitForTimeout(1200);
  expect((await saved(page)).replyLength).toBe('long');
  const order = shown.filter((value, index) => value && value !== shown[index - 1]);
  expect(order.slice(order.lastIndexOf('long'))).toEqual(['long']);
  expect(order.filter(value => value === 'long')).toHaveLength(1); // never back and forth
});

test('an exception switched on right after an app rule stays on when the older list answers last', async ({ page, request }) => {
  await start(page);
  await openSettings(page, 'security');
  await page.locator('#sec-rules').click();
  await page.locator('#sec-apps').click();
  let reads = 0;
  await page.route('**/api/approval-rules', async route => {
    if (route.request().method() !== 'GET') return route.fallback();
    const slow = ++reads === 1, response = await route.fetch();
    if (slow) await new Promise(resolve => setTimeout(resolve, 1200));
    return route.fulfill({ response });
  });
  const toggle = page.locator('#settingsContent input[data-toggle="except.loeschen"]');
  try {
    await page.locator('#settingsRuleContains').fill('Spätantwort');
    await page.locator('#settingsRuleContains').press('Enter');
    await expect.poll(() => reads).toBe(1);
    await page.waitForTimeout(200);
    await toggle.evaluate(input => input.click());
    await expect.poll(() => reads).toBeGreaterThan(1);
    await page.waitForTimeout(1800);
    await expect(toggle).toBeChecked();
  } finally { for (const rule of await (await request.get('/api/approval-rules')).json()) await request.delete(`/api/approval-rules/${rule.id}`); }
});

test('a choice refused after its page was left says so', async ({ page }) => {
  await start(page, { replyLength: 'medium' });
  await openSettings(page, 'profile');
  await page.route('**/api/settings', async route => {
    if (route.request().method() !== 'PUT') return route.fallback();
    await new Promise(resolve => setTimeout(resolve, 500));
    return route.fulfill({ status: 500, json: { error: 'x' } });
  });
  await page.locator('#setting-replyLength').evaluate(input => { input.value = 'short'; input.dispatchEvent(new Event('change', { bubbles: true })); });
  await openSettings(page, 'general');
  await expect(page.getByText('Nicht gespeichert.')).toBeVisible();
});

test('Escape asks before typed input is thrown away, like a click outside', async ({ page }) => {
  await start(page);
  await openSettings(page, 'vault');
  await page.locator('[data-action="open-vault"]').click();
  await page.keyboard.press('Escape'); // nothing typed: closes at once
  await expect(page.locator('#vault')).toHaveCount(0);
  await page.locator('[data-action="open-vault"]').click();
  await page.locator('#vaultName').fill('Lange getippt');
  await page.keyboard.press('Escape');
  const ask = page.getByRole('alertdialog');
  await expect(ask).toContainText('Eingaben verwerfen?');
  await page.keyboard.press('Escape'); // the question itself: goes on editing
  await expect(ask).toHaveCount(0);
  await expect(page.locator('#vaultName')).toHaveValue('Lange getippt');
  await page.keyboard.press('Escape');
  await ask.getByRole('button', { name: 'Verwerfen' }).click();
  await expect(page.locator('#vault')).toHaveCount(0);
});

test('on the Mac: the vault offers no payment card, which it could not keep', async ({ page }) => {
  await onMac(page);
  await page.route('**/api/secrets', route => route.request().method() === 'GET' ? route.fulfill({ json: [] }) : route.fallback());
  await start(page);
  await openSettings(page, 'vault');
  await expect(page.locator('[data-vault-new]')).toHaveCount(4);
  await expect(page.locator('#settingsContent')).not.toContainText(/Zahlungskarte|Karten/);
});

test('on the Mac: usage names only the programs of the Mac', async ({ page }) => {
  await onMac(page, { state: { harnesses: ['claude', 'codex'] } });
  await page.route('**/api/provider-limits', route => route.fulfill({ json: { providers: ['claude', 'codex', 'antigravity', 'cursor'].map(harness => ({ harness, windows: [], limitedUntil: null })) } }));
  await start(page);
  await openSettings(page, 'usage');
  await expect(page.locator('[data-anchor="left"]')).toContainText('Claude Code');
  await expect(page.locator('[data-anchor="left"]')).not.toContainText(/Cursor|Antigravity/);
});

for (const [typed, title] of [['gleichzeitig', 'Gleichzeitig arbeiten'], ['zurücksetzen', 'Einstellungen zurücksetzen'], ['aussortiert', 'Aussortiert']]) {
  test(`the search finds the setting "${title}"`, async ({ page }) => {
    await start(page);
    await page.locator('#openSearch').click();
    await page.locator('#globalSearchInput').fill(typed);
    await expect(page.locator('.search-hit').filter({ hasText: title })).toBeVisible();
  });
}

test('on the Mac: the search does not lead to purchase limits, which are not there', async ({ page }) => {
  await onMac(page);
  await start(page);
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('kauflimits');
  await page.waitForTimeout(500);
  await expect(page.locator('.search-hit').filter({ hasText: 'Kauflimits für Routinen' })).toHaveCount(0);
});

test('a group deleted meanwhile is said to be gone when its editor is saved', async ({ page, request }) => {
  const bots = [await newBot(request, 'Weg Eins'), await newBot(request, 'Weg Zwei')];
  const group = await (await request.post('/api/groups', { data: { name: 'Weggruppe', members: bots.map(bot => bot.id) } })).json();
  try {
    await start(page);
    await page.evaluate(async id => { const [{ openGroupEditor }, { groupById }] = await Promise.all([import('/assets/orbis.js'), import('/assets/core/app.js')]); openGroupEditor(groupById(id)); }, group.id);
    await page.locator('#orbisGroupName').fill('Weggruppe neu');
    await request.delete(`/api/groups/${group.id}`);
    await expect.poll(() => page.evaluate(async id => !!(await import('/assets/core/app.js')).groupById(id), group.id)).toBe(false);
    await page.locator('#orbisGroupSave').click();
    await expect(page.locator('#orbisGroupError')).toContainText('Diese Gruppe gibt es nicht mehr');
  } finally { for (const bot of bots) await request.delete(`/api/bots/${bot.id}`); }
});

test('a renamed skill whose old one could not be removed is finished by saving again', async ({ page, request }) => {
  await request.post('/api/skills', { data: { name: 'altname', title: 'Altname', description: 'Probe', body: 'Nichts tun.' } });
  await start(page);
  await openSettings(page, 'skills');
  await page.evaluate(async () => { const { openSkillEditor } = await import('/assets/skills.js'); openSkillEditor('altname'); });
  await page.locator('#skillName').fill('Neuname');
  let refused = false;
  await page.route('**/api/skills/altname', route => {
    if (route.request().method() !== 'DELETE' || refused) return route.fallback();
    refused = true;
    return route.fulfill({ status: 500, json: { error: 'x' } });
  });
  await page.locator('#skillSave').click();
  await expect(page.locator('#skillError')).not.toBeEmpty();
  await page.locator('#skillSave').click();
  await expect(page.locator('#skillName')).toHaveCount(0);
  const names = (await (await request.get('/api/skills')).json()).map(skill => skill.name);
  expect(names).toContain('neuname');
  expect(names).not.toContain('altname');
  await request.delete('/api/skills/neuname');
});

test('narrow window: the sentence of "Working at once" keeps a readable width', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await start(page);
  await openSettings(page, 'general');
  const text = page.locator('.st-run .st-text');
  await expect(text).toBeVisible();
  await expect.poll(async () => (await text.boundingBox())?.width ?? 0).toBeGreaterThan(200);
});

test('a button that waits for the server keeps its ring while another window changes the same page', async ({ page, request }) => {
  const make = async contains => (await request.post('/api/approval-rules', { data: { reason: 'dauerhaft', mode: 'ask', contains } })).json();
  const first = await make('Alpha-App');
  let release, second;
  const free = new Promise(resolve => { release = resolve; });
  try {
    await start(page);
    await page.route(`**/api/approval-rules/${first.id}`, async route => { await free; await route.continue(); });
    await openSettings(page, 'security', 'apps');
    const remove = page.locator(`[data-rule-delete="${first.id}"]`);
    await remove.click();
    await expect(remove).toHaveAttribute('aria-busy', 'true');
    second = await make('Beta-App');
    await page.waitForTimeout(1000); // the time in which the page would follow
    await expect(remove).toHaveAttribute('aria-busy', 'true');
    release();
    await expect(page.locator('#sec-apps')).not.toContainText('Alpha-App');
    await expect(page.locator('#sec-apps')).toContainText('Beta-App'); // what was put off comes afterwards
  } finally {
    release();
    await request.delete(`/api/approval-rules/${first.id}`);
    if (second) await request.delete(`/api/approval-rules/${second.id}`);
  }
});

test('an Orbi or a group deleted elsewhere does not come back when the change to it fails', async ({ page, request }) => {
  const gone = await newBot(request, 'Verschwindet'), stays = await newBot(request, 'Bleibt'), third = await newBot(request, 'Dritter');
  const group = await (await request.post('/api/groups', { data: { name: 'Kurzlebig', members: [stays.id, third.id] } })).json();
  const listed = () => page.evaluate(async () => { const { bots, groups } = (await import('/assets/core/app.js')).store.get(); return [...bots, ...groups].map(item => item.id); });
  /** Holds one change, deletes its target meanwhile, then lets the change fail. */
  const failAfter = async (pattern, method, act, path, id) => {
    let release;
    const free = new Promise(resolve => { release = resolve; });
    await page.route(pattern, async route => {
      if (route.request().method() !== method) return route.fallback();
      await free;
      await route.fulfill({ status: 500, json: { error: 'Probe' } });
    });
    const sent = page.waitForRequest(value => value.method() === method && value.url().includes(id));
    await act();
    await sent;
    await request.delete(path);
    await expect.poll(listed).not.toContain(id);
    const answered = page.waitForResponse(value => value.request().method() === method && value.url().includes(id));
    release();
    await answered;
    await page.waitForTimeout(300);
    expect(await listed()).not.toContain(id);
  };
  const menu = async (name, item) => {
    await page.locator('.sb-row', { hasText: name }).first().click({ button: 'right' });
    await page.getByRole('menuitem', { name: item }).click();
  };
  try {
    await start(page);
    await failAfter(`**/api/groups/${group.id}`, 'PATCH', async () => {
      await menu('Verschwindet', 'Zur Gruppe hinzufügen');
      await page.locator(`#orbisSubmenu [data-key="group:${group.id}"]`).click();
    }, `/api/groups/${group.id}`, group.id);
    await failAfter(`**/api/bots/${gone.id}/pause`, 'POST', () => menu('Verschwindet', /Pausieren/), `/api/bots/${gone.id}`, gone.id);
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of [gone, stays, third]) await request.delete(`/api/bots/${bot.id}`);
  }
});
