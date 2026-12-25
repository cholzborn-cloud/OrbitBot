import { expect, test } from '@playwright/test';

// One voice per group request (D15): the user sees one bubble of the voice, one routing line and the other members' texts as rows to
// open. A handoff that started in a group turn is a line in the group. The group's messages are mocked. With SHOTS_DIR set the spec
// also saves screenshots (light and dark).
const SHOTS = process.env.SHOTS_DIR;

for (const theme of ['light', 'dark']) {
  test(`a group request shows one voice, a routing line with opened member rows and a handoff line (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { setupDone: true, language: 'de', theme } });
    await page.emulateMedia({ colorScheme: theme });
    const bots = [];
    for (const name of ['Gva', 'Gvb', 'Gvc']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
    const [ava, bea, cy] = bots;
    const group = await (await request.post('/api/groups', { data: { name: 'Stimme', members: bots.map(bot => bot.id) } })).json();
    const now = Date.now(), at = n => now - n * 60000;
    const base = { groupId: group.id, replyTo: null, reactions: [], attachments: [] };
    const messages = [
      { ...base, id: 1, sender: null, text: 'Prüft bitte die Zahlen und sagt mir, was nicht stimmt.', at: at(6) },
      { ...base, id: 2, sender: ava.id, text: 'Ich übernehme das und frage Bea nach den Details.', at: at(5), msgKind: 'interim', requestId: 1 },
      { ...base, id: 3, sender: ava.id, text: 'Bitte die Zahlen aus dem dritten Quartal prüfen.', kind: 'handoff', delegationId: 7, requestId: 1, at: at(5),
        handoff: { id: 7, rootId: 7, fromBot: ava.id, toBot: bea.id, say: 'Zahlen prüfen', brief: 'Bitte die Zahlen aus dem dritten Quartal prüfen.', reply: 'Zwei Summen weichen ab.', state: 'replied', reason: null, createdAt: at(5), finishedAt: at(4), notes: [], files: [] } },
      { ...base, id: 4, sender: bea.id, text: 'Zwei Summen weichen ab: Zeile 4 und Zeile 9.', at: at(4), msgKind: 'member', requestId: 1 },
      { ...base, id: 5, sender: cy.id, text: 'Ich habe die **Quelle** gegengelesen, sie passt.', at: at(4), msgKind: 'member', requestId: 1 },
      { ...base, id: 6, sender: null, text: 'Gva übernimmt, Gvb und Gvc haben mitgedacht', kind: 'route', requestId: 1, at: at(3) },
      { ...base, id: 7, sender: ava.id, text: '### Ergebnis\n\nZwei Summen weichen ab (Zeile 4 und 9). Der Rest stimmt.', at: at(2), msgKind: 'final', requestId: 1 },
    ];
    await page.route(new RegExp(`/api/groups/${group.id}/messages(\\?.*)?$`), route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    try {
      await page.goto(`/#group=${group.id}`);
      await expect(page.locator('#chatName')).toHaveText('Stimme');
      const column = page.locator('#chatColumn');
      // The user sees the voice's two texts, never the members' texts, and one routing line.
      await expect(column.locator('.chat-bubble.bot')).toHaveCount(3); // the voice, one more text, and the asker's sentence before its handoff line
      await expect(column.getByText('Zeile 4 und Zeile 9')).toBeHidden(); // inside the closed panel
      const route = column.locator('.hl-route');
      await expect(route).toHaveCount(1);
      await expect(route).toContainText('Gva übernimmt, Gvb und Gvc haben mitgedacht');
      const button = route.locator('.hl-button');
      await expect(button).toHaveAttribute('aria-expanded', 'false');
      await expect(route.locator('.hl-panel')).toBeHidden();
      // The handoff that started in the group turn is a line of its own, in the third person.
      const line = column.locator('.hl-line:not(.hl-route)');
      await expect(line).toHaveCount(1);
      await expect(line.locator('.hl-button')).toContainText('Gva');
      await expect(line.locator('.hl-button')).toContainText('Nachricht gesendet');
      await expect(line.locator('.hl-button')).toContainText('Gvb');
      // Both names sit on one height: the asking Orbi used to hang above the line.
      const mids = await line.locator('.hl-who').evaluateAll(list => list.map(one => { const box = one.getBoundingClientRect(); return box.top + box.height / 2; }));
      expect(mids).toHaveLength(2);
      expect(Math.abs(mids[0] - mids[1])).toBeLessThan(.6);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/s3d-closed-${theme}.png` });
      // Open it by mouse, then close and open it again by keyboard; the member rows show the texts, as Markdown.
      await button.click();
      await expect(button).toHaveAttribute('aria-expanded', 'true');
      await expect(route.locator('.hl-row')).toHaveCount(2);
      await expect(route.locator('.hl-panel')).toContainText('Zeile 4 und Zeile 9');
      await expect(route.locator('.hl-panel strong')).toHaveText('Quelle');
      await expect(line.locator('.hl-button')).toHaveAttribute('data-handoff-pair', /^#pair=/); // it opens the pair page, not a panel
      if (SHOTS) { await page.waitForTimeout(500); await page.screenshot({ path: `${SHOTS}/s3d-open-${theme}.png` }); }
      await button.focus();
      await button.press('Enter');
      await expect(button).toHaveAttribute('aria-expanded', 'false');
      await button.press('Space');
      await expect(button).toHaveAttribute('aria-expanded', 'true');
      expect(errors).toEqual([]);
    } finally {
      await request.delete(`/api/groups/${group.id}`);
      for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
      await request.put('/api/settings', { data: { theme: 'dark' } });
    }
  });
}

test('a group without a voice row looks as before', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  const bots = [];
  for (const name of ['Gwa', 'Gwb']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
  const group = await (await request.post('/api/groups', { data: { name: 'Alt', members: bots.map(bot => bot.id) } })).json();
  const base = { groupId: group.id, replyTo: null, reactions: [], attachments: [], at: Date.now() - 60000 };
  const messages = [
    { ...base, id: 1, sender: null, text: 'Hallo zusammen' },
    { ...base, id: 2, sender: bots[0].id, text: 'Hallo!' },
    { ...base, id: 3, sender: bots[1].id, text: 'Hallo auch von mir.' },
  ];
  await page.route(new RegExp(`/api/groups/${group.id}/messages(\\?.*)?$`), route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  try {
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatColumn .chat-bubble.bot')).toHaveCount(2);
    await expect(page.locator('#chatColumn .hl-line')).toHaveCount(0);
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});
