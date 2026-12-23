import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

// The hover bar beside a message: three quiet icons (react, reply, more) right of the Orbi's
// bubble and left of the user's, shown on hover or a keyboard focus in the message, hidden otherwise. They use the
// chat's own reactions, reply and message menu. Proof screenshots go to HOVER_SHOTS/<theme>-<name>.png when it is
// set, else into the test's output folder.
const shot = (theme, name) => {
  if (!process.env.HOVER_SHOTS) return test.info().outputPath(`${theme}-${name}`);
  mkdirSync(process.env.HOVER_SHOTS, { recursive: true });
  return join(process.env.HOVER_SHOTS, `${theme}-${name}`);
};

test.describe.configure({ mode: 'serial' });

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

const at = Date.now() - 60_000;
const messages = () => [
  { id: 8102, botId: bot.id, role: 'user', text: 'Wie wird das Wetter morgen?', at, status: 'done' },
  { id: 8101, botId: bot.id, role: 'bot', text: 'Morgen wird es sonnig, bis 14 Grad. Am Abend kommt etwas Wind auf.', at: at + 1000 },
];

async function open(page, theme = 'dark', list = messages) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  let reactions = [];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill({ json: list() }));
  await page.route(url => url.pathname === '/api/messages/8101/reactions', async route => {
    const { emoji } = route.request().postDataJSON();
    reactions = reactions.some(reaction => reaction.emoji === emoji) ? [] : [{ emoji, count: 1, me: true }];
    await route.fulfill({ json: { reactions } });
  });
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
  await expect(page.locator('#chatColumn [data-message-id="8101"] .chat-bubble')).toBeVisible();
  return errors;
}
const entry = (page, id) => page.locator(`#chatColumn article[data-message-id="${id}"]`);
const bar = (page, id) => entry(page, id).locator('.chat-hover');
const opacity = locator => () => locator.evaluate(el => Number(getComputedStyle(el).opacity));
// Safari (WebKit) leaves buttons out of Tab unless the user turns that on; Option+Tab reaches every item, as there.
const tab = page => page.keyboard.press(page.context().browser()?.browserType().name() === 'webkit' ? 'Alt+Tab' : 'Tab');

for (const theme of ['light', 'dark']) {
  test(`hover bar: three quiet icons beside the message, only while the pointer is on it (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme } });
    const errors = await open(page, theme);
    const botBar = bar(page, 8101), userBar = bar(page, 8102);
    await expect(botBar.locator('button')).toHaveCount(3);
    await expect(botBar.getByRole('button', { name: 'Reagieren' })).toHaveCount(1);
    await expect(botBar.getByRole('button', { name: 'Antworten' })).toHaveCount(1);
    await expect(botBar.getByRole('button', { name: 'Mehr' })).toHaveCount(1);
    await page.mouse.move(0, 0);
    await expect.poll(opacity(botBar)).toBe(0);
    await expect.poll(opacity(userBar)).toBe(0);

    const bubble = entry(page, 8101).locator('.chat-bubble');
    await bubble.hover();
    await expect.poll(opacity(botBar)).toBe(1);
    await expect.poll(opacity(userBar)).toBe(0);
    // right of the Orbi's bubble, vertically centred on it
    const [box, icons] = await Promise.all([bubble.boundingBox(), botBar.boundingBox()]);
    expect(icons.x).toBeGreaterThanOrEqual(box.x + box.width - 1);
    expect(Math.abs(icons.y + icons.height / 2 - (box.y + box.height / 2))).toBeLessThan(4);
    // the pointer can cross the gap to the icons without the bar going away
    await page.mouse.move(box.x + box.width + 3, box.y + box.height / 2, { steps: 3 });
    await expect.poll(opacity(botBar)).toBe(1);
    await page.waitForTimeout(300);
    await page.screenshot({ path: shot(theme, 'hover-bot.png'), clip: { x: box.x - 16, y: box.y - 80, width: box.width + 160, height: box.height + 120 } });

    // the user's bubble: the bar sits on its left
    const own = entry(page, 8102).locator('.chat-bubble');
    await own.hover();
    await expect.poll(opacity(userBar)).toBe(1);
    await expect.poll(opacity(botBar)).toBe(0);
    const [ownBox, ownIcons] = await Promise.all([own.boundingBox(), userBar.boundingBox()]);
    expect(ownIcons.x + ownIcons.width).toBeLessThanOrEqual(ownBox.x + 1);
    await page.waitForTimeout(300);
    await page.screenshot({ path: shot(theme, 'hover-user.png'), clip: { x: ownBox.x - 140, y: ownBox.y - 20, width: ownBox.width + 160, height: ownBox.height + 40 } });
    expect(errors).toEqual([]);
  });
}

test('hover bar: react, reply and more use the chat\'s reactions, reply and message menu', async ({ page }) => {
  const errors = await open(page);
  const botBar = bar(page, 8101);

  // Emoji: the quick reactions only; a pick adds the reaction under the message
  await entry(page, 8101).locator('.chat-bubble').hover();
  await botBar.getByRole('button', { name: 'Reagieren' }).click();
  const menu = page.locator('#chatMessageMenu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('[data-menu-reaction]')).toHaveCount(6);
  await expect(menu.getByRole('menuitem')).toHaveCount(0);
  await expect(botBar).toHaveCSS('opacity', '1'); // stays while its popover is open
  await menu.locator('[data-menu-reaction="👍"]').click();
  await expect(menu).toBeHidden();
  await expect(entry(page, 8101).locator('.chat-reactions [data-reaction="👍"]')).toBeVisible();

  // "+" swaps the quick reactions for the full emoji picker at the hover bar's button
  await entry(page, 8101).locator('.chat-bubble').hover();
  const react = botBar.getByRole('button', { name: 'Reagieren' });
  await react.click();
  await menu.getByRole('button', { name: 'Alle Emojis' }).click();
  const picker = page.locator('.emoji-picker__popover');
  await expect(picker).toBeVisible();
  const [pickerBox, reactBox] = await Promise.all([picker.boundingBox(), react.boundingBox()]);
  // under the button, or above it when the room below is short
  const gap = Math.min(Math.abs(pickerBox.y - (reactBox.y + reactBox.height)), Math.abs(reactBox.y - (pickerBox.y + pickerBox.height)));
  expect(gap).toBeLessThan(24);
  await page.keyboard.press('Escape');
  await expect(picker).toBeHidden();

  // Reply: the composer answers this message
  await entry(page, 8101).locator('.chat-bubble').hover();
  await botBar.getByRole('button', { name: 'Antworten' }).click();
  await expect(page.locator('#chatReply.on')).toBeVisible();
  await expect(page.locator('#chatReplyText')).toContainText('Morgen wird es sonnig');
  await expect(page.locator('#chatInput')).toBeFocused();
  await page.locator('#chatReplyX').click();

  // More: the whole message menu; its own button closes it again, Escape gives the focus back
  await entry(page, 8101).locator('.chat-bubble').hover();
  const more = botBar.getByRole('button', { name: 'Mehr' });
  await more.click();
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Antworten' })).toBeVisible();
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await more.click();
  await expect(menu).toBeHidden();
  await more.click();
  await expect(menu).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(more).toBeFocused();
  expect(errors).toEqual([]);
});

test('hover bar: a keyboard focus in the message shows it, Tab reaches its icons', async ({ page }) => {
  const errors = await open(page);
  await page.mouse.move(0, 0);
  const botBar = bar(page, 8101);
  await expect.poll(opacity(botBar)).toBe(0);
  await page.keyboard.press('Shift'); // a keyboard interaction first, so the scripted focus is a :focus-visible one
  await entry(page, 8101).locator('.chat-bubble').focus();
  await expect.poll(opacity(botBar)).toBe(1);
  await tab(page);
  await expect(botBar.getByRole('button', { name: 'Reagieren' })).toBeFocused();
  await tab(page);
  await expect(botBar.getByRole('button', { name: 'Antworten' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.locator('#chatReply.on')).toBeVisible();
  await expect.poll(opacity(botBar)).toBe(0); // the focus moved on to the message box
  expect(errors).toEqual([]);
});

test('hover bar: a narrow window puts it on the bubble\'s top corner, inside the chat, also beside a one-emoji bubble', async ({ page }) => {
  await page.setViewportSize({ width: 700, height: 800 });
  // A bubble narrower than the bar (one emoji) must not push it out of the column on either side.
  const errors = await open(page, 'dark', () => [
    ...messages(),
    { id: 8103, botId: bot.id, role: 'user', text: '👍', at: at + 2000, status: 'done' },
    { id: 8104, botId: bot.id, role: 'bot', text: '😀', at: at + 3000 },
  ]);
  const column = await page.locator('#chatColumn').boundingBox();
  for (const id of [8101, 8103, 8104]) {
    const bubble = entry(page, id).locator('.chat-bubble'), botBar = bar(page, id);
    const size = await bubble.boundingBox();
    await bubble.hover({ position: { x: size.width / 2, y: size.height - 4 } }); // the bar of a one-line bubble overlaps its top edge
    await expect.poll(opacity(botBar)).toBe(1);
    const [box, icons] = await Promise.all([bubble.boundingBox(), botBar.boundingBox()]);
    expect(icons.y + icons.height).toBeGreaterThan(box.y); // on the corner, overlapping the bubble's top edge only
    expect(icons.y + icons.height).toBeLessThan(box.y + box.height / 2);
    expect(icons.y).toBeLessThan(box.y);
    expect(icons.x).toBeGreaterThanOrEqual(column.x - 1);
    expect(icons.x + icons.width).toBeLessThanOrEqual(column.x + column.width + 1);
    for (const button of await botBar.locator('button').all()) expect((await button.boundingBox()).height).toBeGreaterThanOrEqual(32); // a finger's size
  }
  expect(await page.locator('#chatFeed').evaluate(feed => feed.scrollWidth <= feed.clientWidth)).toBe(true);
  expect(errors).toEqual([]);
});

test('hover bar: with reduced motion Tab still reaches it, and Escape gives the focus back to "Mehr"', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const errors = await open(page);
  await page.mouse.move(0, 0);
  const botBar = bar(page, 8101);
  await expect.poll(opacity(botBar)).toBe(0);
  await page.keyboard.press('Shift');
  await entry(page, 8101).locator('.chat-bubble').focus();
  await tab(page);
  await tab(page);
  await tab(page);
  const more = botBar.getByRole('button', { name: 'Mehr' });
  await expect(more).toBeFocused();
  await expect.poll(opacity(botBar)).toBe(1);
  await page.keyboard.press('Enter');
  await expect(page.locator('#chatMessageMenu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#chatMessageMenu')).toBeHidden();
  await expect(more).toBeFocused();
  await expect.poll(opacity(botBar)).toBe(1);
  expect(errors).toEqual([]);
});

// After a reaction picked with the keyboard the focus stays on "Reagieren": the menu gives it back to its button, and the
// render after it finds the button by its kind, not by its place (the new reaction chip now sits before the bar).
async function keyboardToReact(page) {
  await page.mouse.move(0, 0);
  await page.keyboard.press('Shift'); // a keyboard interaction first, so the scripted focus is a :focus-visible one
  await entry(page, 8101).locator('.chat-bubble').focus();
  await tab(page);
  const react = bar(page, 8101).getByRole('button', { name: 'Reagieren' });
  await expect(react).toBeFocused();
  return react;
}

test('hover bar: a quick reaction with the keyboard keeps the focus on "Reagieren", a second Enter opens the menu again', async ({ page }) => {
  const errors = await open(page);
  const react = await keyboardToReact(page);
  await page.keyboard.press('Enter');
  const menu = page.locator('#chatMessageMenu');
  await expect(menu.locator('[data-menu-reaction="👍"]')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(menu).toBeHidden();
  const chip = entry(page, 8101).locator('.chat-reactions [data-reaction="👍"]');
  await expect(chip).toBeVisible();
  await expect(react).toBeFocused();
  await page.keyboard.press('Enter'); // on "Reagieren" again, not on the new chip: the reaction stays
  await expect(menu).toBeVisible();
  await expect(chip).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(react).toBeFocused();
  expect(errors).toEqual([]);
});

test('hover bar: a reaction from the emoji picker with the keyboard keeps the focus on "Reagieren"', async ({ page }) => {
  const errors = await open(page);
  const react = await keyboardToReact(page);
  await page.keyboard.press('Enter');
  await page.keyboard.press('End'); // "+" at the end of the reaction row
  await expect(page.locator('#chatMessageMenu [data-more-emoji]')).toBeFocused();
  await page.keyboard.press('Enter');
  const picker = page.locator('.emoji-picker__popover');
  await expect(picker).toBeVisible();
  await expect(picker.locator('input')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(picker).toBeHidden();
  await expect(entry(page, 8101).locator('.chat-reactions [data-reaction]')).toHaveCount(1);
  await expect(react).toBeFocused();
  expect(errors).toEqual([]);
});

test('hover bar: it stays while the emoji picker is open, and "Reagieren" again closes the picker', async ({ page }) => {
  const errors = await open(page);
  const botBar = bar(page, 8101), react = botBar.getByRole('button', { name: 'Reagieren' });
  await entry(page, 8101).locator('.chat-bubble').hover();
  await react.click();
  await page.locator('#chatMessageMenu').getByRole('button', { name: 'Alle Emojis' }).click();
  const picker = page.locator('.emoji-picker__popover');
  await expect(picker).toBeVisible();
  await page.mouse.move(0, 0); // the pointer leaves the message: the bar stays for its open picker
  await expect.poll(opacity(botBar)).toBe(1);
  await expect(botBar).toHaveAttribute('data-open', '');
  await entry(page, 8101).locator('.chat-bubble').hover();
  await react.click();
  await expect(picker).toBeHidden();
  await expect(page.locator('#chatMessageMenu')).toHaveCount(0);
  await expect(react).toHaveAttribute('aria-expanded', 'false');
  await expect(botBar).not.toHaveAttribute('data-open', '');
  await page.mouse.move(0, 0);
  await expect.poll(opacity(botBar)).toBe(0);
  expect(errors).toEqual([]);
});
