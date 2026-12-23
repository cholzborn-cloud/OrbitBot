import { expect, test } from '@playwright/test';

// Old Orbi-to-Orbi rows (no `handoff`) are one quiet line ("Nachricht gesendet an" / "… erhalten von" + the Orbi's name); the chat's messages are mocked.
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

async function open(page) {
  const bots = await (await page.request.get('/api/bots')).json();
  const messages = id => {
    const other = bots.find(bot => bot.id !== id && bot.name === 'Nova') || bots.find(bot => bot.id !== id), name = other.name, now = Date.now(), at = n => now - n * 60000;
    return [
      { id: 1, botId: id, role: 'user', text: `Kannst du @${name} fragen?`, at: at(12), status: 'done' },
      { id: 2, botId: id, role: 'sent', fromBot: other.id, text: 'geheime Frage', at: at(11), status: 'done' },
      { id: 3, botId: id, role: 'reply', fromBot: other.id, text: 'geheime Antwort', at: at(4), status: 'done' },
      { id: 4, botId: id, role: 'bot', text: `@${name} hat geantwortet. \`${name}\` und [${name}](https://example.com) bleiben Text, ${name} und ${name}e auch.`, at: at(3), status: 'done' },
    ];
  };
  await page.route(url => /\/api\/bots\/[^/]+\/messages$/.test(url.pathname) && !url.search, route => route.request().method() === 'GET'
    ? route.fulfill({ json: messages(new URL(route.request().url()).pathname.split('/')[3]) }) : route.continue());
  await page.goto('/');
  await expect(page.locator('.chat-peer')).toHaveCount(2);
}

test('old sent and received rows are two plain lines that open the pair page, no divider between them, no content shown', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await open(page);
  const [sent, received] = [page.locator('.chat-peer').nth(0), page.locator('.chat-peer').nth(1)];
  await expect(sent).toContainText('Nachricht gesendet an');
  await expect(received).toContainText('Nachricht von');
  for (const line of [sent, received]) {
    await expect(line).toHaveClass(/hl-legacy/); // an old row without handoff: a closed line with the old words
    await expect(line.locator('button')).toHaveAttribute('data-handoff-pair', /^#pair=/); // both Orbis are known: it opens the pair page
    await expect(line.locator('[aria-expanded]')).toHaveCount(0);
    expect(await line.evaluate(element => getComputedStyle(element, '::after').content)).not.toBe('""'); // no line on the right (nor on the left, checked below for the first)
  }
  await expect(page.locator('#chatColumn')).not.toContainText('geheime');
  // No divider above or between the lines.
  for (const line of [sent, received]) expect(await line.evaluate(element => getComputedStyle(element, '::before').content)).not.toBe('""');
  expect(errors).toEqual([]);
});

test('mentions are one mark (figure and coloured name): @Name in your message, @Name in the Orbi\'s (a plain name stays text); never in code or links or inside a longer word', async ({ page }) => {
  await open(page);
  const user = page.locator('.chat-bubble.user');
  await expect(user.locator('.chat-brand .orbi')).toHaveCount(1);
  const bot = page.locator('.chat-bubble.bot').last();
  await expect(bot.locator('.chat-brand')).toHaveCount(1); // only the @Name; plain names stay text
  await expect(bot.locator('code .chat-brand, a .chat-brand')).toHaveCount(0);
  const pill = bot.locator('.chat-brand');
  // The feed may rebuild while it settles: poll instead of measuring once.
  // D32: the small figure and the name in the Orbi's colour, no pill background, on the line of the text.
  await expect.poll(() => pill.evaluate(element => getComputedStyle(element).backgroundColor)).toBe('rgba(0, 0, 0, 0)');
  await expect.poll(() => pill.evaluate(element => getComputedStyle(element).color)).not.toBe(await bot.evaluate(element => getComputedStyle(element).color));
  await expect.poll(() => pill.locator('.orbi').evaluate(element => element.getBoundingClientRect().height)).toBe(16);
});

test('a typed @Orbi shows the figure over the @ and the tint behind it without moving the text', async ({ page }) => {
  await open(page);
  const input = page.locator('#chatInput');
  const nova = (await (await page.request.get('/api/bots')).json()).find(bot => bot.name === 'Nova');
  await input.click();
  await input.pressSequentially(`Hallo @${nova.name} ok`);
  const mark = page.locator('#chatMarked mark');
  await expect(mark.locator('.chat-at .orbi')).toHaveCount(1);
  expect(await page.locator('#chatMarked').evaluate(layer => layer.textContent)).toBe(`Hallo @${nova.name} ok`); // the layer carries exactly the field's text
  // Same wrapping as the field: the layer's text ends where the field's text ends.
  const [layerWidth, fieldWidth] = await page.evaluate(() => {
    const range = document.createRange(), layer = document.querySelector('#chatMarked');
    range.selectNodeContents(layer);
    const field = document.createElement('span'), input = document.querySelector('#chatInput');
    field.textContent = input.value; field.style.cssText = `position:absolute;visibility:hidden;white-space:pre;font:${getComputedStyle(input).font};letter-spacing:${getComputedStyle(input).letterSpacing}`;
    document.body.append(field); const width = field.getBoundingClientRect().width; field.remove();
    return [range.getBoundingClientRect().width, width];
  });
  expect(Math.abs(layerWidth - fieldWidth)).toBeLessThan(1);
  await expect(input).toHaveCSS('color', 'rgba(0, 0, 0, 0)'); // the text is painted by the layer
});

test('the @ menu lists plain rows (orb and name), not pills', async ({ page }) => {
  await open(page);
  await page.locator('#chatInput').click();
  await page.locator('#chatInput').pressSequentially('@');
  const rows = page.locator('#chatMentions button[data-mention]');
  await expect(rows.first()).toBeVisible();
  await expect(page.locator('#chatMentions .chat-brand')).toHaveCount(0);
  await expect(rows.first().locator('.orbi')).toHaveCount(1);
});
