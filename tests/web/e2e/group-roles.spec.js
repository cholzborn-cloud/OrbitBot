import { expect, test } from '@playwright/test';

// ADR 20: the group's instruction is edited in the group editor; one live line shows the working members' figures and their steps (D30).
test('group: instruction is saved in the editor, one live line shows who works', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = [];
  for (const name of ['Rolla', 'Rollb', 'Rollc']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
  const [a, b, c] = bots.map(bot => bot.id);
  const group = await (await request.post('/api/groups', { data: { name: 'Rollentest', members: [a, b, c] } })).json();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatName')).toHaveText('Rollentest');
    const open = () => page.evaluate(groupId => window.dispatchEvent(new CustomEvent('orbit:open-group-editor', { detail: { groupId } })), group.id);
    const field = page.locator('#orbisGroupInstruction'); // by id: the closing dialog's ghost keeps the label
    await open();
    await expect(field).toHaveAccessibleName('Auftrag der Gruppe (optional)');
    await field.fill('Ihr plant unsere Reisen.\nAntwortet immer mit Preisen.');
    await page.waitForTimeout(500); // the dialog has faded in
    await page.screenshot({ path: 'test-results/group-editor.png' });
    await page.locator('#orbisGroupSave').click();
    await expect(page.locator('#orbisGroupEditor')).toHaveCount(0);
    const saved = (await (await request.get('/api/groups')).json()).find(item => item.id === group.id);
    expect(saved.instruction).toBe('Ihr plant unsere Reisen.\nAntwortet immer mit Preisen.');
    await open();
    await expect(field).toHaveValue(saved.instruction);
    await page.keyboard.press('Escape');

    // No program runs here: a paused Orbi's turn stays queued for real, the working one is put into the store.
    for (const id of [a, b, c]) await request.post(`/api/bots/${id}/pause`, { data: { paused: true } });
    await request.post(`/api/groups/${group.id}/messages`, { data: { text: 'Plant ein Wochenende' } });
    // One live line for the group (D30): only figures, no names, one sentence; nothing to click.
    const line = page.locator('.chat-live-group');
    await expect(line).toHaveCount(1);
    await expect(line).toHaveClass(/waiting/);
    await expect(line.locator('.chat-live-figures .orbi')).toHaveCount(3);
    await expect(line).toContainText('Pausiert');
    await page.evaluate(async ([lead, waits, other, groupId]) => {
      const { putBot } = await import('/assets/core/app.js');
      putBot({ id: lead, paused: false, working: true, groupId, status: 'Sucht im Web' });
      putBot({ id: other, paused: false, working: true, groupId, status: 'Vergleicht Preise' });
      putBot({ id: waits, paused: false });
    }, [a, b, c, group.id]);
    await expect(line).not.toHaveClass(/waiting/);
    await expect(line.locator('.chat-live-figures .orbi')).toHaveCount(2);
    await expect(line).toHaveAttribute('aria-label', /Rolla/);
    await expect(line.locator('b, button')).toHaveCount(0);
    const text = line.locator('.text-shimmer__text').first();
    await expect(text).toHaveText(/Sucht im Web|Vergleicht Preise/);
    const first = await text.textContent();
    await expect(text).not.toHaveText(first, { timeout: 6000 }); // the sentence goes on to the other Orbi's step
    await page.waitForTimeout(500); // the line has faded in
    const top = selector => line.locator(selector).first().evaluate(el => el.getBoundingClientRect());
    const figures = await top('.chat-live-figures'), sentence = await top('.text-shimmer__text');
    expect(Math.abs((figures.top + figures.bottom) / 2 - (sentence.top + sentence.bottom) / 2)).toBeLessThan(3);
    await page.screenshot({ path: 'test-results/group-roles.png' });
    await page.evaluate(async ids => {
      const { putBot } = await import('/assets/core/app.js');
      for (const id of ids) putBot({ id, working: false });
    }, [a, c]);
    await request.post(`/api/groups/${group.id}/stop`);
    await expect(page.locator('.chat-live')).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    await request.post(`/api/groups/${group.id}/stop`);
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});
