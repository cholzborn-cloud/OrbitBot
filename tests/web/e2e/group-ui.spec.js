import { expect, test } from '@playwright/test';

// Group chat edge cases found by clicking through it like a careless user (ADR 20): long names, short replies with a quote,
// the fixed German lines of the server in the English UI.
test('group: long name stays on screen, a short reply keeps its quote readable, English shows no German server line', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'en' } });
  const bots = [];
  for (const name of ['Gruga', 'Grugb']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
  const name = 'Trip planning with a really long name for the menu test ok';
  const group = await (await request.post('/api/groups', { data: { name, members: bots.map(bot => bot.id) } })).json();
  const line = 'Ich kann gerade nicht antworten. Den Grund findest du in meinem Einzelchat.';
  const at = '2026-12-02T10:10:00Z';
  const messages = [
    { id: 1, groupId: group.id, sender: bots[0].id, text: line, replyTo: null, reactions: [], attachments: [], at },
    { id: 2, groupId: group.id, sender: null, text: 'Short.', replyTo: 1, reactions: [], attachments: [], at },
  ];
  await page.addInitScript(() => localStorage.setItem('orbit.lang', 'en'));
  await page.route(new RegExp(`/api/groups/${group.id}/messages(\\?.*)?$`), route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatName')).toHaveText(name);
    // The quote inside the short answer is not squeezed into a few letters per line, and it is in English.
    const quote = page.locator('.chat-quote');
    await expect(quote).toContainText('I cannot answer right now');
    await expect.poll(async () => (await quote.boundingBox())?.width ?? 0).toBeGreaterThan(180); // a redraw may replace it
    expect((await quote.boundingBox()).height).toBeLessThan(30); // one line
    await expect(page.locator('body')).not.toContainText('Einzelchat');
    // The menu behind "…" carries the long name and still lies fully inside the window.
    await page.locator('#chatMore').click();
    const menu = page.locator('.context-menu__popover');
    await expect(menu).toBeVisible();
    await page.waitForTimeout(400);
    const box = await menu.boundingBox();
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize().width);
    // Edit group from that menu: closing the editor gives the focus back to "…" (WebKit does not focus a clicked button).
    await menu.getByRole('menuitem', { name: 'Edit group' }).click();
    await expect(page.locator('#orbisGroupName')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('#orbisGroupEditor')).toHaveCount(0);
    await expect(page.locator('#chatMore')).toBeFocused();
    // The name field takes what the server keeps: 60 characters.
    await page.evaluate(id => window.dispatchEvent(new CustomEvent('orbit:open-group-editor', { detail: { groupId: id } })), group.id);
    await expect(page.locator('#orbisGroupName')).toHaveAttribute('maxlength', '60');
    await expect(page.locator('#orbisGroupHint')).toContainText('Selected: 2');
    await expect(page.locator('#orbisGroupMembers')).toHaveAccessibleDescription('Pick two to six Orbis. Selected: 2');
    await expect(page.locator('#orbisGroupPreview > span')).toHaveCount(2);
    expect(await page.locator('#orbisGroupEditor .dialog').evaluate(dialog => dialog.scrollWidth <= dialog.clientWidth)).toBe(true);
    expect(errors).toEqual([]);
  } finally {
    // First the language, with the English page gone: a failing clean-up must not leave the next spec in English.
    await page.close();
    await request.put('/api/settings', { data: { language: 'de' } });
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});

test('the picture above a group chat follows its members: a new colour, and an Orbi that was deleted', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  const bots = [];
  for (const name of ['Kopfa', 'Kopfb', 'Kopfc']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude', figure: 'rundi', color: '#33aa66' } })).json());
  const group = await (await request.post('/api/groups', { data: { name: 'Kopfbild', members: bots.map(bot => bot.id) } })).json();
  try {
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    const figure = bot => page.locator(`#pill .orbi[data-chat="${bot.id}"]`);
    await expect(page.locator('#pill .orbi')).toHaveCount(3);
    const before = await figure(bots[0]).getAttribute('data-color');
    await request.patch(`/api/bots/${bots[0].id}`, { data: { color: '#e74897' } });
    await expect(figure(bots[0])).not.toHaveAttribute('data-color', before);
    await request.delete(`/api/bots/${bots[2].id}`);
    await expect(page.locator('#pill .orbi')).toHaveCount(2);
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});

test('handing over the coordinator reads as a sentence, whatever stands in the job of the one before', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  const main = (await (await request.get('/api/bots')).json()).find(bot => bot.primary);
  await request.patch(`/api/bots/${main.id}`, { data: { job: 'Hilft mir bei Mails und Terminen' } }); // the example of the job field itself
  try {
    await page.goto('/');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor')));
    await page.locator('#orbiName').fill('Kopfneu');
    await page.locator('#orbiPrimary').focus();
    await page.keyboard.press('Space');
    await page.locator('#orbiSave').click();
    await expect(page.getByRole('alertdialog')).toContainText(`${main.name} bleibt in deinem Team und kann jederzeit wieder Koordinator werden.`);
  } finally {
    await request.patch(`/api/bots/${main.id}`, { data: { job: main.job || '' } });
  }
});
