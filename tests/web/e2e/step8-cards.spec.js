import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';

// Step 8, plan steps 1, 7 and 9: an Orbi shows every card type it may build, from data of any source, and every
// button of every card does something: it sends a purchase request, opens a dialog or changes the card.
// A button without any of these is a bug. Links must be https and open in a new tab. The cart's +/- buttons are
// covered by step7-shop.spec.js (they change the server's cart).

test.describe.configure({ mode: 'serial' });

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
});
/** "Kaufen" sends a real message, so the Orbi starts a turn; the next run waits until it is over and starts on an empty
 * chat (a busy chat keeps scrolling to the bottom, which WebKit reports as a button outside the viewport). */
const idle = request => expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
test.beforeEach(async ({ request }) => {
  await idle(request);
  await request.delete(`/api/bots/${bot.id}/messages`);
});
test.afterEach(async ({ request }) => { await idle(request); });

/** Scrolls the chat like a person does, with the wheel, until `target` is on screen. The feed only leaves its end for
 * the user's own scrolling (wheel, touch, keys, focus); a scroll by script, as Playwright's own scrollIntoView, is
 * undone so new messages stay in view (chat.js onScroll). */
async function reach(page, target) {
  for (let i = 0; i < 8; i++) {
    const box = await target.boundingBox();
    const feed = await page.locator('#chatFeed').boundingBox();
    if (box && feed && box.y >= feed.y && box.y + box.height <= feed.y + feed.height) return;
    if (!box || !feed) return;
    await page.mouse.move(feed.x + feed.width / 2, feed.y + feed.height / 2);
    await page.mouse.wheel(0, box.y - (feed.y + feed.height / 2) + box.height / 2);
    await page.waitForTimeout(150);
  }
}

const liveDialog = page => page.locator('.modal.open:not([inert]) .blk-dialog');
const ask = page => page.locator('.modal.open:not([inert]) .blk-ask');
/** Buttons that send their request at once. */
const SENDS = '[data-buy], [data-say], [data-search], [data-reserve]';
const draft = 'Mein eigener Entwurf';
const state = async (page, host) => ({
  dialogs: await liveDialog(page).count(),
  html: await host.innerHTML(),
});
const reset = async page => {
  while (await liveDialog(page).count()) {
    await page.keyboard.press('Escape');
    await expect(liveDialog(page)).toHaveCount(0);
  }
  await expect(page.locator('#chatInput')).toHaveValue(draft);
};

test('every card type from any source, and every button does something @step8', async ({ request, page }) => {
  test.setTimeout(200_000); // about 60 buttons and dialog buttons, each with a check before and after
  for (const [type, card] of Object.entries(CARDS)) {
    const out = await runAsOrbi(request, [readPages(card), orbiCall('show', { card, text: `Hier die ${type}-Karte.` }), 'echo END'].join('\n'));
    expect(out, type).toMatch(/"shown":true.* HTTP=200/);
  }
  // The message list is the latest page only, so a count can stand still while a new message comes in: compare ids.
  const lastUserId = async () => Math.max(0, ...(await (await request.get(`/api/bots/${bot.id}/messages`)).json()).filter(m => m.role === 'user').map(m => Number(m.id)));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#chatInput').fill(draft);
  const checked = [];
  const sentIds = new Set(), sentFrom = new Set();
  const firstUserId = await lastUserId();
  for (const type of Object.keys(CARDS)) {
    const host = page.locator(`.blk--${type}`).last();
    await expect(host, type).toBeVisible();
    await expect(host, type).not.toContainText('Diese Karte lässt sich nicht anzeigen');
    for (const link of await host.locator('a').all()) {
      expect(await link.getAttribute('href'), type).toMatch(/^https:\/\//);
      expect(await link.getAttribute('target'), type).toBe('_blank');
    }
    // The buttons are looked up again after every click: a click may redraw the card (step, "Alle N zeigen").
    // The list of a places card is hidden while every place has its card on the map. The arrows of a product row only scroll it.
    for (let i = 0; i < (await host.locator('button:not([data-go]):visible').count()); i++) {
      const button = host.locator('button:not([data-go]):visible').nth(i);
      const name = `${type} #${i} ${(await button.textContent()).trim() || (await button.getAttribute('aria-label'))}`;
      await expect(button, name).toBeVisible();
      await expect(button, name).toBeEnabled();
      // The page or flight that is already chosen stays as it is, like every choice.
      if (await button.evaluate(el => el.matches('[aria-current="step"], .is-picked [data-pick]'))) continue;
      // "Kaufen" and the other requests send a real message and start a turn: one of each kind is proven, the others
      // run the same code and are left out (each would wait for a turn).
      const kind = await button.evaluate((el, sends) => el.matches(sends) && Object.keys(el.dataset).find(k => /buy|say|search|reserve/.test(k)), SENDS);
      const sends = !!kind;
      if (sends && sentFrom.has(kind)) continue;
      const before = await state(page, host);
      const sentBefore = await lastUserId();
      await reach(page, button);
      // The whole map opens the large one; its sign in the corner is never under a photo card.
      const press = async () => { const box = await button.boundingBox(); await button.click(await button.evaluate(el => el.matches('.mv-open')) ? { position: { x: box.width - 24, y: 24 } } : {}); };
      await press();
      // Its effect is a new message of the user ("Kaufen": ADR 31).
      if (sends) {
        await expect.poll(lastUserId, `${name} hat nichts gesendet`).toBeGreaterThan(sentBefore);
        sentIds.add(await lastUserId());
        sentFrom.add(kind);
        await idle(request); // the turn it started is over: a working chat keeps scrolling to the bottom
        checked.push(name);
        await reset(page);
        continue;
      }
      const after = await state(page, host);
      expect(after.dialogs !== before.dialogs || after.html !== before.html, `${name} hat keine Wirkung`).toBe(true);
      // Every button of a dialog the card opened works too, then the dialog is closed again.
      if (await ask(page).count()) {
        await expect(ask(page).locator('.blk-ask__body')).not.toBeEmpty();
        await ask(page).locator('[data-close]').first().click();
      } else if (after.dialogs > before.dialogs) {
        const acts = await liveDialog(page).locator('[data-act]').count();
        for (let j = 0; j < acts; j++) {
          if (!(await liveDialog(page).count())) await press();
          const act = liveDialog(page).locator('[data-act]').nth(j);
          const actName = `${name} → ${(await act.textContent()).trim()}`;
          const what = await act.getAttribute('data-act'), fromDialog = ['buy', 'order'].includes(what);
          if (fromDialog && sentFrom.has(`dialog ${what}`)) continue;
          if (await act.evaluate(el => el.inert)) continue; // in the cart already: the steps for how many stand in its place
          const sent = await lastUserId();
          await act.click();
          if (fromDialog) {
            await expect.poll(lastUserId, `${actName} hat nichts gesendet`).toBeGreaterThan(sent);
            sentIds.add(await lastUserId());
            sentFrom.add(`dialog ${what}`);
            await idle(request);
          } else if (what === 'cart') {
            // Into the cart without a message; the button turns into the steps for how many.
            await expect(liveDialog(page).locator('.pw-put'), `${actName} hat keine Wirkung`).toHaveAttribute('data-on', 'true');
            expect(await lastUserId(), `${actName} darf nichts senden`).toBe(sent);
          } else {
            await expect(ask(page).locator('.blk-ask__body'), `${actName} hat keine Wirkung`).not.toBeEmpty();
            await ask(page).locator('[data-close]').first().click();
            await expect(ask(page)).toHaveCount(0);
          }
          checked.push(actName);
        }
      }
      checked.push(name);
      await reset(page);
    }
  }
  // The 12 products started as 6 with "Alle 12 zeigen"; the click showed all of them.
  await expect(page.locator('.blk--products').last().locator('.blk-prod')).toHaveCount(12);
  for (const type of ['products', 'parcel', 'hotels', 'places']) await page.locator(`.blk--${type}`).last().screenshot({ path: test.info().outputPath(`step8-${type}.png`) });
  // Only the buttons that say so sent anything.
  for (const kind of ['search', 'say', 'reserve', 'dialog buy', 'dialog order']) expect([...sentFrom]).toContain(kind);
  expect(sentIds.size).toBe(sentFrom.size);
  const userIds = (await (await request.get(`/api/bots/${bot.id}/messages`)).json()).filter(m => m.role === 'user' && Number(m.id) > firstUserId).map(m => Number(m.id));
  expect(userIds.every(id => sentIds.has(id))).toBe(true);
  expect(checked.length).toBeGreaterThan(20);
});

test('a table request carries people, day, time and wish and leaves the draft intact @step8', async ({ request, page }) => {
  expect(await runAsOrbi(request, [orbiCall('show', { card: CARDS.places, text: 'Orte' }), 'echo END'].join('\n'))).toMatch(/"shown":true/);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#chatInput').fill(draft);
  await page.locator('.blk--places [data-open="0"]').last().click();
  await liveDialog(page).locator('[data-act="table"]').click();
  await expect(ask(page)).toContainText('Taberna Sal Grosso');
  await ask(page).getByRole('button', { name: /Mehr/ }).click();
  const day = ask(page).locator('[data-day]:not([disabled])').nth(1);
  await day.click();
  await expect(day).toHaveAttribute('aria-checked', 'true');
  await ask(page).locator('.blk-ask__wish input').fill('draußen');
  await ask(page).locator('[data-act="send"]').click();
  await expect(ask(page)).toHaveCount(0);
  const wanted = /^Bitte reservier einen Tisch bei Taberna Sal Grosso.* für 3 Personen, .* um \d\d:\d\d\. Wunsch: draußen$/;
  await expect.poll(async () => (await (await request.get(`/api/bots/${bot.id}/messages`)).json()).filter(m => m.role === 'user' && wanted.test(m.text)).length).toBe(1);
  await expect(page.locator('#chatInput')).toHaveValue(draft);
});

test('the focus on a card button far up keeps it in view; the chat does not jump back to its end @step8', async ({ request, page }) => {
  for (const type of ['products', 'hotels', 'places', 'map', 'weather']) {
    expect(await runAsOrbi(request, [orbiCall('show', { card: CARDS[type], text: `Hier ${type}.` }), 'echo END'].join('\n'))).toMatch(/"shown":true/);
  }
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const first = page.locator('.blk--products').last().locator('button').first();
  await first.focus(); // what Tab does: the browser scrolls the focused button into view
  await page.waitForTimeout(1200); // longer than the 800 ms in which chat.js counts a scroll as the user's
  const [box, feed] = [await first.boundingBox(), await page.locator('#chatFeed').boundingBox()];
  expect(box.y).toBeGreaterThanOrEqual(feed.y - 1);
  expect(box.y + box.height).toBeLessThanOrEqual(feed.y + feed.height + 1);
  await expect(first).toBeFocused();
});

test('an Orbi may not build the order card; it shows a parcel instead @step8', async ({ request }) => {
  const order = { type: 'order', shop: 'Otto', domain: 'otto.de', color: '#d6001c', status: 'Bestellt', items: 'Schuhe' };
  const out = await runAsOrbi(request, [orbiCall('show', { card: order, text: 'Hier.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"code":"card_kind_reserved".* HTTP=403/);
});

test('an @Name in the text of a card is the pill, like in any other message', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  await request.delete(`/api/bots/${bot.id}/messages`);
  expect(await runAsOrbi(request, [orbiCall('show', { card: CARDS.calendar, text: `@${bot.name} hat das geprüft.` }), 'echo END'].join('\n'))).toMatch(/"shown":true/);
  await page.goto(`/#bot=${bot.id}`);
  const bubble = page.locator('#chatColumn .chat-bubble.bot', { hasText: 'hat das geprüft.' });
  await expect(bubble.locator('.chat-brand')).toHaveText(bot.name);
  await expect(bubble).not.toContainText('@');
});
