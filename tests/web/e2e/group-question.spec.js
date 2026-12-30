import { expect, test } from '@playwright/test';

// Question cards in a group: the card of the direct chat under the name of the Orbi that asks, one per Orbi, never joined with a
// bubble. A tap goes to the group and stays in the card. The group's messages are written here; who is woken is tested in
// crates/server/tests/groups.rs. With SHOTS_DIR set the spec also saves screenshots.
const SHOTS = process.env.SHOTS_DIR;

for (const theme of ['light', 'dark']) {
  test(`question cards of two Orbis stand in the group and take their answers (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { setupDone: true, language: 'de', theme } });
    await page.emulateMedia({ colorScheme: theme });
    const bots = [];
    for (const name of ['Gqa', 'Gqb']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
    const [ava, bea] = bots;
    const group = await (await request.post('/api/groups', { data: { name: 'Flyer', members: bots.map(bot => bot.id) } })).json();
    const base = { groupId: group.id, replyTo: null, reactions: [], attachments: [], card: null, requestId: 1 };
    const question = (title, options) => ({ kind: 'question', question: title, options, multi: false, allowCustom: true, allowSkip: true, root: 1 });
    const messages = [
      { ...base, id: 1, requestId: null, sender: null, text: 'Gqa: Flyer. Gqb: Plakat.' },
      { ...base, id: 2, sender: ava.id, text: 'Für den Flyer fehlt mir noch die Farbe.', msgKind: 'interim' },
      { ...base, id: 3, sender: ava.id, text: 'Welche Farbe?', card: question('Welche Farbe?', ['Blau', 'Grün']) },
      { ...base, id: 4, sender: bea.id, text: 'Wie groß wird das Plakat?', card: question('Wie groß wird das Plakat?', ['A2', 'A1']) },
    ].map((message, i) => ({ ...message, at: Date.now() - 60000 + i * 1000 }));
    const sent = [];
    await page.route(new RegExp(`/api/groups/${group.id}/messages(\\?.*)?$`), route => {
      if (route.request().method() === 'GET') return route.fulfill({ json: messages });
      const body = route.request().postDataJSON();
      sent.push(body);
      const card = messages.find(message => message.id === body.answers[0].messageId);
      card.text += `\n→ ${card.card.options[body.answers[0].option]}`;
      card.card = { ...card.card, picked: body.answers[0].option, answeredBy: 9 };
      return route.fulfill({ status: 202, json: card });
    });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    try {
      await page.goto(`/#group=${group.id}`);
      await expect(page.locator('#chatName')).toHaveText('Flyer');
      const cards = page.locator('#chatColumn .chat-question');
      await expect(cards).toHaveCount(2);
      const run = title => page.locator('#chatColumn [data-card-run]', { hasText: title });
      await expect(run('Welche Farbe?').locator('.chat-sender')).toHaveText('Gqa');
      await expect(run('Wie groß wird das Plakat?').locator('.chat-sender')).toHaveText('Gqb');
      // The question stands in the card only, and no card joins the bubble above it.
      await expect(page.locator('#chatColumn .chat-bubble.bot')).toHaveText(['Für den Flyer fehlt mir noch die Farbe.']);
      await expect(page.locator('#chatColumn [data-card-run][data-same-request]')).toHaveCount(0);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/frage-offen-${theme}.png` });

      const color = cards.filter({ hasText: 'Welche Farbe?' });
      await color.getByText('Grün').click();
      const send = color.getByRole('button', { name: 'Senden' });
      if (await send.count()) await send.click();
      await expect(color).toHaveClass(/answered/);
      expect(sent).toHaveLength(1);
      expect(sent[0].answers).toEqual([{ messageId: 3, option: 1 }]);
      expect(sent[0].clientId).toBeTruthy();
      // No message of the user appears, and the other card still waits.
      await expect(page.locator('#chatColumn .chat-bubble.user')).toHaveCount(1);
      await expect(cards.filter({ hasText: 'Wie groß' })).not.toHaveClass(/answered/);
      if (SHOTS) { await page.waitForTimeout(500); await page.screenshot({ path: `${SHOTS}/frage-beantwortet-${theme}.png` }); }

      // A message to another Orbi answers nothing: only the server closes a card (`closedBy`).
      messages.push({ ...base, id: 5, requestId: null, sender: null, text: '@Gqa wie spät ist es?', at: Date.now() });
      await page.reload();
      await expect(page.locator('#chatColumn .chat-bubble.user')).toHaveCount(2);
      await expect(cards.filter({ hasText: 'Wie groß' }).getByText('A1')).toBeEnabled();
      await expect(cards.filter({ hasText: 'Wie groß' })).not.toHaveClass(/answered/);

      // Answered by writing: the card is gone, the question reads as the chat it was.
      messages[3].card = { ...messages[3].card, closedBy: 6 };
      messages.push({ ...base, id: 6, requestId: null, sender: null, text: 'A1 bitte', at: Date.now() });
      await page.reload();
      await expect(page.locator('#chatColumn .chat-bubble.bot').last()).toHaveText('Wie groß wird das Plakat?');
      await expect(cards).toHaveCount(1);
      await expect(cards).toHaveClass(/answered/);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/frage-geschrieben-${theme}.png` });
      expect(errors).toEqual([]);
    } finally {
      await request.delete(`/api/groups/${group.id}`);
      for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
    }
  });
}
