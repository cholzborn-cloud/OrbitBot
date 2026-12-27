import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

// The mail draft, a bot message with a picture and a file, and the question card have the agreed look (maintainer,
// 2026-12-16). Messages are mocked; the files are real uploads. FORMAT_SHOTS=<dir> saves screenshots.
const SHOTS = process.env.FORMAT_SHOTS;
let bot, picture, doc;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  if (!(await (await request.get('/api/bots')).json()).length) await request.post('/api/bots', { data: { name: 'Orbi' } });
  [bot] = await (await request.get('/api/bots')).json();
  const upload = async (name, type, data) => (await (await request.post(`/api/bots/${bot.id}/attachments?name=${encodeURIComponent(name)}`, { data, headers: { 'Content-Type': type } })).json());
  picture = await upload('temperaturen.png', 'image/png', readFileSync(new URL('../fixtures/media/bild.png', import.meta.url)));
  doc = await upload('beispiel-datei.md', 'text/markdown', Buffer.from('# Beispiel\n\nEin Beispiel-Anhang.\n'));
});

const draft = extra => ({ kind: 'draft', status: 'draft', channel: 'email', recipients: ['anna@example.org'], cc: [], subject: 'Beispiel: Mail-Entwurfskarte', body: 'Hallo Anna,\n\ndas ist nur eine Beispiel-Mail.\n\nOrbi', options: ['Senden', 'Bearbeiten', 'Verwerfen'], ...extra });
/** Serves `list` as the chat's messages; `reads` counts how often the page read them (the first load, a resync). */
async function mock(page, list) {
  const seen = { reads: 0 };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => {
    if (route.request().method() !== 'GET') return route.continue();
    seen.reads += 1;
    return route.fulfill({ json: list });
  });
  return seen;
}
/**
 * Draws the feed again as a live event does: the chat reads its messages once more (chat.js resyncChat). A card that did
 * not change would stay as it is, so it is marked as changed (core/feed-rows.js redrawRow) and is really built anew.
 * Done only once the rebuilt card is in the page: the old `card` element has left it (the menu's arrow is put back in the
 * new card, so the card, not the arrow, shows the rebuild), and two frames have passed for render's late placement.
 */
async function redraw(page, seen, card = '.chat-card.draft') {
  const old = await page.locator(card).first().elementHandle();
  const before = seen.reads;
  await old.evaluate(async node => {
    const { redrawRow } = await import('/assets/core/feed-rows.js');
    redrawRow(node);
    window.dispatchEvent(new Event('orbit:resync'));
  });
  await expect.poll(() => seen.reads).toBeGreaterThan(before);
  await expect.poll(() => old.evaluate(node => !node.isConnected)).toBe(true);
  await expect(page.locator(card).first()).toBeVisible();
  await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
}
/** Counts the app's own resyncs (core/app.js resync on the stream's first open), from before the page loads. */
const countResyncs = page => page.addInitScript(() => {
  window.__resyncs = 0;
  window.addEventListener('orbit:resync', () => { window.__resyncs += 1; });
});
/** Waits for the app's first resync after loading, then draws the feed once more itself: that resync raises the chat's
 *  sequence, so a late answer of the first one is dropped and nothing rebuilds the feed behind the test's back. */
async function settle(page, seen) {
  await expect.poll(() => page.evaluate(() => window.__resyncs)).toBeGreaterThan(0);
  await redraw(page, seen);
}
/** The order of an entry's parts: bubble, media (a picture) and doc (a file chip). */
const partsOf = entry => entry.evaluate(node => [...node.children].map(child => ['bubble', 'media', 'doc'].find(name => child.matches(`.chat-${name}, .chat-${name}-line`))).filter(Boolean));
const at = Date.now() - 60000;
/** A screenshot once the first poll has re-rendered the feed (only with FORMAT_SHOTS). */
async function snap(page, target, name) {
  if (!SHOTS) return;
  await page.waitForTimeout(700);
  await target.screenshot({ path: `${SHOTS}/${name}.png` });
}

for (const theme of ['light', 'dark']) {
  test.describe(theme, () => {
    test.beforeEach(async ({ request, page }) => { await request.put('/api/settings', { data: { theme } }); await page.emulateMedia({ colorScheme: theme }); });
    test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'dark' } }); });

    test(`the mail draft: quiet discard, a send pill with a menu (${theme})`, async ({ page }) => {
      const seen = await mock(page, [{ id: 1, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft() }]);
      await page.goto(`/#bot=${bot.id}`);
      const card = page.locator('.chat-card.draft');
      await expect(card).toBeVisible();
      await snap(page, card, `mail-${theme}`);
      await expect(card.locator('.chat-card-header .chat-channel')).toHaveText('E-Mail');
      // Discard is a quiet text button, not a red one; send is one pill with a menu arrow beside it.
      await expect(card.locator('[data-draft="discard"]')).toHaveClass(/\bquiet\b/);
      await expect(card.locator('[data-draft="discard"]')).not.toHaveClass(/\bdanger\b/);
      const split = card.locator('.chat-send-split');
      await expect(split.locator('[data-draft="send"]')).toHaveText('Senden');
      await expect(split.locator('[data-draft-menu]')).toHaveAttribute('aria-haspopup', 'menu');
      // An empty Bcc row stays out of the way until the menu adds it; attaching a file moved into the menu too.
      await expect(card.locator('[data-df="bcc"]')).toHaveCount(0);
      await expect(card.locator('.chat-actions [data-draft="attach"]')).toHaveCount(0);
      await split.locator('[data-draft-menu]').click();
      const menu = page.getByRole('menu');
      await expect(menu.getByRole('menuitem', { name: 'Datei anhängen' })).toBeVisible();
      await snap(page, page, `mail-menu-${theme}`);
      await menu.getByRole('menuitem', { name: 'Bcc hinzufügen' }).click();
      await expect(card.locator('[data-df="bcc"]')).toBeFocused();
      // The added row survives a redraw of the feed and goes out with the click on "Senden", and only then.
      await page.keyboard.type('chef@example.org');
      await redraw(page, seen);
      await expect(card.locator('[data-df="bcc"]')).toHaveValue('chef@example.org');
      const patches = [];
      await page.route('**/api/drafts/1', route => { patches.push(route.request().postDataJSON()); return route.fulfill({ json: { id: 1, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft({ bcc: ['chef@example.org'] }) } }); });
      await page.route('**/api/drafts/1/send', route => route.fulfill({ json: { id: 1, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft({ status: 'sent', bcc: ['chef@example.org'] }) } }));
      expect(patches).toHaveLength(0);
      await card.locator('[data-draft="send"]').click();
      await expect.poll(() => patches.length).toBe(1);
      expect(patches[0].bcc).toEqual(['chef@example.org']);
      expect(patches[0].cc).toEqual([]);
    });

    test(`a filled Bcc stays visible and nothing is sent without a click (${theme})`, async ({ page }) => {
      let sent = 0;
      await page.route(url => /\/api\/drafts\/\d+\/send$/.test(url.pathname), route => { sent += 1; return route.fulfill({ json: {} }); });
      const seen = await mock(page, [{ id: 2, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft({ bcc: ['chef@example.org'] }) }]);
      await page.goto(`/#bot=${bot.id}`);
      await expect(page.locator('.chat-card.draft [data-df="bcc"]')).toHaveValue('chef@example.org');
      // Drawn again twice, as live events do: still nothing goes out, and the filled row stays.
      await redraw(page, seen);
      await redraw(page, seen);
      await expect(page.locator('.chat-card.draft [data-df="bcc"]')).toHaveValue('chef@example.org');
      expect(sent).toBe(0);
    });

    test(`sending with the Bcc row hidden keeps the card's empty list (${theme})`, async ({ page }) => {
      const patches = [];
      await page.route('**/api/drafts/5', route => { patches.push(route.request().postDataJSON()); return route.fulfill({ json: { id: 5, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft() } }); });
      await page.route('**/api/drafts/5/send', route => route.fulfill({ json: { id: 5, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft({ status: 'sent' }) } }));
      await mock(page, [{ id: 5, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft() }]);
      await page.goto(`/#bot=${bot.id}`);
      await page.locator('.chat-card.draft [data-draft="send"]').click();
      await expect.poll(() => patches.length).toBe(1);
      expect(patches[0]).toMatchObject({ recipients: ['anna@example.org'], bcc: [], subject: 'Beispiel: Mail-Entwurfskarte' });
    });

    test(`a picture under the text, then the file chip (${theme})`, async ({ page }) => {
      await mock(page, [{ id: 3, botId: bot.id, role: 'bot', text: 'Ein Bild unter dem Text: die Temperaturen als Diagramm.', at, status: 'done', attachments: [picture, doc] }]);
      await page.goto(`/#bot=${bot.id}`);
      const entry = page.locator('.chat-entry[data-message-id="3"]');
      await expect(entry.locator('.chat-media img')).toBeVisible();
      await snap(page, entry, `bild-datei-${theme}`);
      // The text comes first, the picture and the file under it; the chip shows name and size.
      expect(await partsOf(entry)).toEqual(['bubble', 'media', 'doc']);
      const chip = entry.locator('.chat-doc');
      await expect(chip.locator('b')).toHaveText('beispiel-datei.md');
      await expect(chip.locator('small')).toContainText('B');
    });

    test(`the question card shows A, B, C plaques (${theme})`, async ({ page }) => {
      await mock(page, [{ id: 4, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: { kind: 'question', question: 'Was soll ich dir als Nächstes zeigen?', options: ['Flug- und Hotelkarten mit echten Preisen', 'Konzert- und Kinokarten in München', 'Passt so, reicht mir'], allowCustom: false } }]);
      await page.goto(`/#bot=${bot.id}`);
      const card = page.locator('.approval-card').first();
      await expect(card).toBeVisible();
      await snap(page, card, `frage-${theme}`);
      await expect(card.locator('.approval-card__option-key')).toHaveText(['A', 'B', 'C']);
      // Round and filled, no outline, for a card with one answer.
      // Polled: the feed can draw the card once more after it appears, and WebKit gives an empty style for the node it replaced.
      const plaque = () => card.locator('.approval-card__option-control').first().evaluate(node => { const style = getComputedStyle(node); return { radius: style.borderRadius, shadow: style.boxShadow }; });
      await expect.poll(plaque).toEqual({ radius: '50%', shadow: 'none' });
    });

    test(`your own files stay above your text (${theme})`, async ({ page }) => {
      await mock(page, [{ id: 7, botId: bot.id, role: 'user', text: 'Hier sind das Bild und die Datei.', at, status: 'done', attachments: [picture, doc] }]);
      await page.goto(`/#bot=${bot.id}`);
      const entry = page.locator('.chat-entry[data-message-id="7"]');
      await expect(entry.locator('.chat-media img')).toBeVisible();
      await expect(entry.locator('.chat-bubble.user')).toBeVisible();
      expect(await partsOf(entry)).toEqual(['media', 'doc', 'bubble']);
    });

    test(`a question with several answers keeps its square box (${theme})`, async ({ page }) => {
      await mock(page, [{ id: 8, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: { kind: 'question', question: 'Was soll ich dir zeigen?', options: ['Flüge', 'Hotels', 'Züge'], multi: true, allowCustom: false } }]);
      await page.goto(`/#bot=${bot.id}`);
      const card = page.locator('.approval-card').first();
      await expect(card.locator('.approval-card__options')).toHaveAttribute('data-mode', 'multiple');
      const box = () => card.locator('.approval-card__option-control').first().evaluate(node => { const style = getComputedStyle(node); return { round: style.borderRadius === '50%', inset: style.boxShadow.includes('inset') }; });
      await expect.poll(box).toEqual({ round: false, inset: true });
    });
  });
}

// The menu beside "Senden" (findings of the second review round).
test('a long question that is answered shows the answer clearly, without the fade of its list', async ({ page }) => {
  const options = ['Montag', 'Dienstag', 'Mittwoch', 'Donnerstag', 'Freitag', 'Samstag', 'Sonntag', 'Egal'];
  await mock(page, [{ id: 1, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: { kind: 'question', question: 'Welcher Tag?', options, picked: 2 } }]);
  await page.goto(`/#bot=${bot.id}`);
  const card = page.locator('.approval-card[data-sent]');
  await expect(card.locator('.approval-card__option:visible')).toHaveText(/Mittwoch/);
  await expect(card.locator('.approval-card__option-list')).toHaveCSS('mask-image', 'none'); // polled: the feed may draw the card once more
});

test('a sent mail is one short row; its letter opens, and a redraw leaves it open', async ({ page }) => {
  const seen = await mock(page, [{ id: 1, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft({ status: 'sent', channel: 'outlook' }) }]);
  await countResyncs(page);
  await page.goto(`/#bot=${bot.id}`);
  const card = page.locator('.chat-card.draft');
  await expect(card.locator('.chat-result')).toHaveText('Gesendet');
  await expect(card.locator('.chat-channel')).toHaveText('E-Mail');
  await settle(page, seen);
  await expect(card.locator('.chat-text-field')).toBeHidden();
  await card.locator('summary').click();
  await expect(card.locator('.chat-text-field')).toContainText('Hallo Anna');
  await redraw(page, seen);
  await expect(card.locator('.chat-text-field')).toBeVisible();
  await card.locator('summary').press('Enter');
  await redraw(page, seen);
  await expect(card.locator('.chat-text-field')).toBeHidden();
});

test.describe('the draft menu', () => {
  const open = async page => {
    const seen = await mock(page, [{ id: 6, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft() }]);
    await countResyncs(page);
    await page.goto(`/#bot=${bot.id}`);
    const card = page.locator('.chat-card.draft[data-message-id="6"]');
    await expect(card).toBeVisible();
    await settle(page, seen); // no rebuild of the feed is left that could take the pressed button away
    return { seen, card, arrow: card.locator('[data-draft-menu]') };
  };

  test('stays on its arrow when the feed is drawn again; Escape gives the focus back to it', async ({ page }) => {
    const { seen, arrow } = await open(page);
    await arrow.click();
    const menu = page.getByRole('menu');
    await expect(menu).toBeVisible();
    await expect(arrow).toHaveAttribute('aria-expanded', 'true');
    await redraw(page, seen);
    // The rebuilt card shows the same open state; the menu is still the arrow's.
    await expect(menu).toBeVisible();
    await expect(arrow).toHaveAttribute('aria-expanded', 'true');
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(arrow).toBeFocused();
    await expect(arrow).toHaveAttribute('aria-expanded', 'false');
  });

  test('a second click on the arrow closes the menu', async ({ page }) => {
    const { arrow } = await open(page);
    await arrow.click();
    await expect(page.getByRole('menu')).toBeVisible();
    await arrow.click();
    await expect(page.getByRole('menu')).toHaveCount(0);
    await expect(arrow).toHaveAttribute('aria-expanded', 'false');
  });

  test('closes when no chat is left: the feed is gone, so its arrow is too', async ({ page }) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    const { arrow } = await open(page);
    await arrow.click();
    const menu = page.getByRole('menu');
    await expect(menu).toBeVisible();
    // The last Orbi was deleted elsewhere: the snapshot without it lands (core/app.js reloadState sets the Orbis before it
    // moves the open chat on), so the chat view draws its empty state while the chat is still the current one.
    await page.evaluate(async () => (await import('/assets/core/app.js')).store.set({ bots: [], groups: [] }));
    await expect(page.locator('.chat-card.draft')).toHaveCount(0);
    await expect(menu).toHaveCount(0);
    expect(errors).toEqual([]); // the empty state draws without an error (keepFeedMenu with no chat to look in)
  });

  test('the pill presses as one surface, not one half', async ({ page }) => {
    const { card } = await open(page);
    const split = card.locator('.chat-send-split'), send = split.locator('[data-draft="send"]');
    const box = await send.boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await expect.poll(() => send.evaluate(node => getComputedStyle(node).transform)).toBe('none');
    await expect.poll(() => split.evaluate(node => getComputedStyle(node).transform)).not.toBe('none');
    await page.mouse.move(0, 0); // let go away from the button: no click, nothing is sent
    await page.mouse.up();
    await expect.poll(() => split.evaluate(node => getComputedStyle(node).transform)).toBe('none');
    // A disabled half gives no press, like a disabled button alone (no transition, so a wrong press shows at once).
    await send.evaluate(node => node.setAttribute('aria-disabled', 'true'));
    await split.evaluate(node => { node.style.transition = 'none'; });
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await expect.poll(() => send.evaluate(node => node.matches(':active'))).toBe(true);
    expect(await split.evaluate(node => getComputedStyle(node).transform)).toBe('none');
    await page.mouse.move(0, 0);
    await page.mouse.up();
  });
});

/** A draft chat whose live stream is this test's: `push(card)` sends the card as the server does. */
async function draftChat(page, card = draft()) {
  const message = { id: 9, botId: bot.id, role: 'bot', text: '', at, status: 'done', card };
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; setTimeout(() => this.onopen?.()); } close() {} }; });
  const list = [message];
  const seen = await mock(page, list);
  const push = extra => page.evaluate(value => window.__stream.onmessage({ data: JSON.stringify(value) }), { type: 'message', message: { ...message, card: { ...message.card, ...extra } } });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.chat-card.draft')).toBeVisible();
  return { message, list, push, seen };
}

test('a double click on Senden sends once and ends as sent, without an error', async ({ page }) => {
  const { message, push } = await draftChat(page);
  const calls = { patch: 0, send: 0 };
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route('**/api/drafts/9', async route => { calls.patch += 1; await push({}); await gate; return route.fulfill({ json: message }); });
  await page.route('**/api/drafts/9/send', route => { calls.send += 1; return route.fulfill(calls.send === 1 ? { json: { ...message, card: { ...message.card, status: 'sent' } } } : { status: 409, json: { error: 'x', code: 'draft_already_handled' } }); });
  const send = page.locator('.chat-card.draft [data-draft="send"]');
  await send.click();
  await expect(send).toBeDisabled(); // the push of the first request redrew the card
  await send.click({ force: true });
  release();
  await expect(page.locator('.chat-card.draft .chat-result')).toHaveText('Gesendet');
  expect(calls).toEqual({ patch: 1, send: 1 });
  await expect(page.locator('#toast')).toHaveCount(0);
});

test('a send that fails keeps the reason the server put on the card', async ({ page }) => {
  const { message, push } = await draftChat(page);
  await page.route('**/api/drafts/9', route => route.fulfill({ json: message }));
  await page.route('**/api/drafts/9/send', async route => {
    await push({ status: 'error', error: 'Kein Postfach verbunden.' });
    return route.fulfill({ status: 409, json: { error: 'no sender', code: 'no_sender' } });
  });
  await page.locator('.chat-card.draft [data-draft="send"]').click();
  await expect(page.locator('#toast')).toBeVisible();
  await page.waitForTimeout(300);
  await expect(page.locator('.chat-card.draft p.error')).toBeVisible();
  await expect(page.locator('.chat-card.draft [data-draft="send"]')).toBeEnabled();
});

for (const [language, reasons] of [
  ['de', { send_unclear: 'Unklar, ob gesendet.', draft_attachment_changed: 'häng sie neu an', no_sender: 'Verbinde Gmail oder Outlook', plain: 'Versuch es noch einmal.' }],
  ['en', { send_unclear: 'Check your Sent folder', draft_attachment_changed: 'attach it again', no_sender: 'Connect Gmail or Outlook', plain: 'Try again.' }],
]) {
  test(`a draft that did not go out says why on the card and what helps (${language})`, async ({ page, request }) => {
    const texts = {
      send_unclear: 'Unklar, ob gesendet. Schau erst in deinen Gesendet-Ordner, bevor du es noch einmal sendest.',
      draft_attachment_changed: 'The file rechnung.pdf was changed after it was attached',
      no_sender: 'No connected mail account can send this draft', plain: 'garbled',
    };
    await request.put('/api/settings', { data: { language } });
    try {
      await mock(page, Object.entries(texts).map(([code, error], index) => ({ id: 20 + index, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: draft({ status: 'error', error, ...(code === 'plain' ? {} : { errorCode: code }) }) })));
      await page.goto(`/#bot=${bot.id}`);
      await expect(page.locator('html')).toHaveAttribute('lang', language, { timeout: 15000 });
      const lines = page.locator('.chat-card.draft p.error');
      await expect(lines).toHaveCount(4);
      for (const [index, code] of Object.keys(texts).entries()) await expect(lines.nth(index)).toContainText(reasons[code]);
      await snap(page, page.locator('.chat-card.draft').nth(2), `draft-no-account-${language}`);
    } finally {
      await page.goto('about:blank');
      await request.put('/api/settings', { data: { language: 'de' } });
    }
  });
}

test('a resync shows the newer draft in untouched fields; typed text stays', async ({ page }) => {
  const { list, seen, message } = await draftChat(page);
  const card = page.locator('.chat-card.draft');
  list[0] = { ...message, card: draft({ status: 'error', error: 'x', recipients: ['neu@example.org'], body: 'Korrigiert' }) };
  await redraw(page, seen);
  await expect(card.locator('[data-df="recipients"]')).toHaveValue('neu@example.org');
  await expect(card.locator('[data-df="body"]')).toHaveValue('Korrigiert');
  await card.locator('[data-df="body"]').fill('Selbst getippt');
  list[0] = { ...message, card: draft({ recipients: ['zuletzt@example.org'], body: 'Vom anderen Gerät' }) };
  await redraw(page, seen);
  await expect(card.locator('[data-df="body"]')).toHaveValue('Selbst getippt');
  await expect(card.locator('[data-df="recipients"]')).toHaveValue('zuletzt@example.org');
  let patched;
  await page.route('**/api/drafts/9', route => { patched = route.request().postDataJSON(); return route.fulfill({ json: list[0] }); });
  await page.route('**/api/drafts/9/send', route => route.fulfill({ json: list[0] }));
  await card.locator('[data-draft="send"]').click();
  await expect.poll(() => patched?.recipients).toEqual(['zuletzt@example.org']);
});

test('a failed connect card asks for a new sign-in link instead of the used one', async ({ page }) => {
  const message = { id: 9, botId: bot.id, role: 'bot', text: '', at, status: 'done', card: { kind: 'connect', plugin: 'gmail', status: 'failed', url: 'https://connect.test/old', accountId: 'ca_1' } };
  await mock(page, [message]);
  let sent;
  await page.route(`**/api/bots/${bot.id}/connect-link`, route => { sent = route.request().postDataJSON(); return route.fulfill({ json: { ...message, card: { ...message.card, status: 'pending', url: 'https://connect.test/new' } } }); });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('[data-connect="open"]')).toHaveCount(0);
  await page.locator('[data-connect="renew"]').click();
  await expect(page.locator('[data-connect="open"]')).toHaveAttribute('href', 'https://connect.test/new');
  expect(sent).toEqual({ messageId: 9 });
});
