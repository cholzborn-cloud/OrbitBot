import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';

// Step 8, plan step 9: the cards' detail windows, expanders, tabs and "Alle N zeigen" work with the mouse, with the keyboard,
// in a narrow window and with and without reduced motion. An animation never blocks a click: a dialog closes while it is
// still scaling in, its fading copy lets clicks through, and nothing is left on top of the card afterwards.
// step8-cards.spec.js clicks every button once; this spec checks how they behave. No button here sends a message.

test.describe.configure({ mode: 'serial', timeout: 120_000 });

const SHOTS = process.env.STEP8_KNOEPFE_SHOTS || join(process.cwd(), 'test-results', 'knoepfe');
const snap = async (page, target, name) => {
  mkdirSync(SHOTS, { recursive: true });
  await target.screenshot({ path: join(SHOTS, `${page.context().browser().browserType().name()}-${name}.png`) });
};

let bot;
test.beforeAll(async ({ request }) => {
  test.setTimeout(180_000); // ten Orbi runs
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  await request.delete(`/api/bots/${bot.id}/messages`);
  for (const type of ['products', 'hotels', 'places', 'flights', 'parcel', 'weather', 'calendar', 'table', 'grid', 'map']) {
    expect(await runAsOrbi(request, [readPages(CARDS[type]), orbiCall('show', { card: CARDS[type], text: `Hier ${type}.` }), 'echo END'].join('\n')), type).toMatch(/"shown":true/);
  }
});

const liveDialog = page => page.locator('.modal.open:not([inert]) .blk-dialog');
/** The fading copies fadeOut() leaves for 150 ms (ui.js); they must be gone soon and never take a click. */
const ghosts = page => page.locator('body > [inert][aria-hidden="true"]');
/** Scrolls with the wheel, like a person, until `target` is inside the chat (a script scroll is undone by chat.js). */
async function reach(page, target) {
  for (let i = 0; i < 10; i++) {
    const box = await target.boundingBox(), feed = await page.locator('#chatFeed').boundingBox();
    if (!box || !feed || (box.y >= feed.y && box.y + box.height <= feed.y + feed.height)) return;
    await page.mouse.move(feed.x + feed.width / 2, feed.y + feed.height / 2);
    await page.mouse.wheel(0, box.y - (feed.y + feed.height / 2) + box.height / 2);
    await page.waitForTimeout(150);
  }
}
/** Nothing lies on top of `target`: the element at its middle is the target or inside it. */
const onTop = target => target.evaluate(el => {
  const r = el.getBoundingClientRect(), hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
  return !!hit && (hit === el || el.contains(hit));
});
/** Animations still playing with a real duration (reduced motion makes every one 0 ms). */
const running = page => page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running' && Number(a.effect?.getComputedTiming().duration) > 0).length);
const open = async page => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.blk--map').last()).toBeVisible();
};

const OPENERS = [['products', '.blk-prod__open'], ['hotels', '.mv-card, .blk-place:visible'], ['places', '.mv-card, .blk-place:visible']];

for (const motion of ['no-preference', 'reduce']) {
  test(`detail windows open and close by mouse and keys, also mid-animation (${motion}) @step8`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: motion });
    await open(page);
    for (const [type, selector] of OPENERS) {
      const opener = page.locator(`.blk--${type}`).last().locator(selector).first();
      await reach(page, opener);
      // Mouse: open, then close at once, while the dialog still scales in (orbit-scale, 220 ms).
      await opener.click();
      await expect(liveDialog(page), type).toBeVisible();
      if (motion === 'reduce') expect(await running(page), `${type}: reduced motion still animates`).toBe(0);
      else expect(await page.locator('.modal.open').last().evaluate(el => [el, ...el.querySelectorAll('.dialog')].some(n => n.getAnimations().length > 0)), `${type}: the dialog has no entrance`).toBe(true);
      await snap(page, page.locator('.modal.open .blk-dialog').last(), `${type}-dialog-${motion}`);
      await liveDialog(page).locator('[data-close]').click();
      await expect(liveDialog(page), `${type}: Schließen`).toHaveCount(0);
      // The fading copy goes within its 150 ms and never covers the card.
      await expect(ghosts(page), `${type}: the exit copy stays`).toHaveCount(0, { timeout: 1000 });
      expect(await onTop(opener), `${type}: something lies on the card after closing`).toBe(true);
      // A second open right after the close works (the exit does not hold the next dialog back), and a double click opens one.
      await opener.dblclick();
      await expect(liveDialog(page), `${type}: double click`).toHaveCount(1);
      await page.keyboard.press('Escape');
      await expect(liveDialog(page)).toHaveCount(0);
      // Keyboard: Enter opens, focus is inside, Tab stays inside, Escape closes and the focus is back on the opener.
      await opener.focus();
      await page.keyboard.press('Enter');
      await expect(liveDialog(page), `${type}: Enter`).toBeVisible();
      for (let i = 0; i < 5; i++) {
        expect(await page.evaluate(() => !!document.activeElement?.closest('.modal.open')), `${type}: focus left the dialog after ${i} Tabs`).toBe(true);
        await page.keyboard.press('Tab');
      }
      await page.keyboard.press('Escape');
      await expect(liveDialog(page)).toHaveCount(0);
      await expect(opener, `${type}: focus back on the card`).toBeFocused();
      // Outside: a click right after opening (the second click of a double click) keeps it, a later one closes it.
      await opener.click();
      await page.mouse.click(5, 5);
      await expect(liveDialog(page), `${type}: early outside click`).toHaveCount(1);
      await page.waitForTimeout(600);
      if (type === 'products') await page.keyboard.press('Escape'); else await page.mouse.click(5, 5); // a product is a page: nothing lies outside it
      await expect(liveDialog(page), `${type}: outside click`).toHaveCount(0);
      await expect(ghosts(page)).toHaveCount(0, { timeout: 1000 });
    }
  });
}

test('flights and "Alle N zeigen" work by keyboard and keep the focus @step8', async ({ page }) => {
  await open(page);
  const products = page.locator('.blk--products').last();
  const all = products.locator('[data-all]');
  await reach(page, all);
  await all.focus();
  await page.keyboard.press('Enter');
  await expect(products.locator('.blk-prod')).toHaveCount(12);
  await expect(products.locator('[data-open="6"]'), 'the first new product has the focus').toBeFocused();

  const flights = page.locator('.blk--flights').last();
  await reach(page, flights.locator('[data-pick="0"]'));
  // One badge per flight at most: the first one is the Orbi's tip, the other one is neither cheaper nor faster.
  await expect(flights.locator('.blk-flight__badge')).toHaveText(['Empfohlen']);
  const pick = flights.locator('[data-pick="1"]').first();
  await pick.focus();
  await page.keyboard.press('Enter');
  await expect(flights.locator('.is-picked [data-pick="1"]')).toHaveCount(1);
  await expect(pick, 'the picked flight keeps the focus').toBeFocused();
  await expect(pick).toHaveAttribute('aria-pressed', 'true');
  await expect(flights.locator('.blk-flight__summary')).toContainText('280 €');
});

test('with reduced motion nothing on the cards animates @step8', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await open(page);
  const flights = page.locator('.blk--flights').last(), pick = flights.locator('[data-pick="1"]');
  await reach(page, pick);
  await pick.click(); // the ring, the plane and the total would move
  expect(await running(page)).toBe(0);
  await expect(flights.locator('.is-gliding')).toHaveCount(0);
  await flights.locator('[data-step="1"]').first().click();
  await flights.locator('[data-book]').click();
  expect(await running(page)).toBe(0);
});

test('in a narrow window every card fits and every button is reachable @step8', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  for (const type of ['products', 'hotels', 'places', 'flights', 'parcel', 'weather', 'calendar', 'table', 'grid', 'map']) {
    const host = page.locator(`.blk--${type}`).last();
    await reach(page, host);
    await expect(host, type).toBeVisible();
    const fit = await host.evaluate(el => ({ over: el.scrollWidth - el.clientWidth, right: el.getBoundingClientRect().right, width: innerWidth }));
    expect(fit.over, `${type} is wider than its card`).toBeLessThanOrEqual(1);
    expect(fit.right, `${type} leaves the window`).toBeLessThanOrEqual(fit.width);
    for (const button of await host.locator('button:not(.mv-pin--dot, [data-go]):visible').all()) { // a dot has its card beside it and a larger area than its box; the arrows of a row come and go
      await button.evaluate(el => el.scrollIntoView({ block: 'nearest', inline: 'nearest' })); // products and hotels sit in one row that scrolls sideways: a tile further right is reached by scrolling
      const box = await button.boundingBox();
      expect(box.x, type).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width, `${type}: a button leaves the window: ${await button.textContent()}`).toBeLessThanOrEqual(fit.width + 1);
      expect(Math.min(box.width, box.height), `${type}: a button is too small to tap`).toBeGreaterThanOrEqual(20);
    }
    await snap(page, host, `schmal-${type}`);
  }
  const opener = page.locator('.blk--hotels').last().locator('.mv-card, .blk-place:visible').first();
  await reach(page, opener);
  await opener.click();
  const dialog = liveDialog(page);
  await expect(dialog).toBeVisible();
  const box = await dialog.boundingBox();
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(391);
  await expect(dialog.locator('[data-act="book"]')).toBeInViewport();
  await snap(page, page, 'schmal-hotel-dialog');
  await page.keyboard.press('Escape');
});

test('a card comes in together with its text and plays its entry, instead of popping in later @step8', async ({ request, page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page);
  const before = await page.locator('.blk--calendar').count();
  await page.evaluate(count => {
    window.__arrival = null;
    new MutationObserver(() => {
      const cards = document.querySelectorAll('.blk--calendar');
      if (!window.__arrival && cards.length > count) window.__arrival = cards[cards.length - 1].closest('.chat-run').className;
    }).observe(document.querySelector('#chatColumn'), { childList: true, subtree: true });
  }, before);
  expect(await runAsOrbi(request, [orbiCall('show', { card: CARDS.calendar, text: 'Hier ist dein Tag.' }), 'echo END'].join('\n'))).toMatch(/"shown":true/);
  await expect.poll(() => page.evaluate(() => window.__arrival)).toMatch(/chat-entry-in is-new/);
});

test('order and cart cards (server-built): every button does its part @step8', async ({ page }) => {
  await open(page);
  // The server builds these two; the test draws them with the same module the chat uses.
  const actions = await page.evaluate(async () => {
    const blocks = await import('/assets/core/blocks.js');
    const host = document.createElement('div');
    host.id = 'testCards';
    host.innerHTML = ['order', 'cart'].map((type, i) => `<div class="blk blk--${type}" data-block data-message-id="t${i}"></div>`).join('');
    // Above the chat, where its redraws and its scroll-to-end do not touch it.
    Object.assign(host.style, { position: 'fixed', top: '8px', left: '8px', width: '380px', zIndex: '60' });
    document.body.append(host);
    const cards = {
      t0: { kind: 'block', v: 1, type: 'order', shop: 'Otto', domain: 'otto.de', color: '#d6001c', status: 'Bestellt', items: 'Schuhe', carrier: 'DHL', progress: 0.4 },
      t1: { kind: 'block', v: 1, type: 'cart', items: [{ id: 'a', name: 'Kaffee', shop: 'Otto', amount: 12.9, qty: 2 }, { id: 'b', name: 'Tee', shop: 'Otto', amount: 5 }] },
    };
    for (const el of host.children) blocks.renderBlock(el, cards[el.dataset.messageId], el.dataset.messageId);
    window.__cardActions = [];
    window.__cardTexts = [];
    addEventListener('orbit:card-send', e => { e.preventDefault(); e.stopImmediatePropagation(); window.__cardTexts.push(e.detail.text); }, true);
    blocks.wire(host, id => cards[id], action => window.__cardActions.push(action));
    return true;
  });
  expect(actions).toBe(true);
  const order = page.locator('#testCards .blk--order');
  await order.getByRole('button', { name: /DHL/ }).click();
  await expect.poll(() => page.evaluate(() => window.__cardTexts.join())).toMatch(/Verfolg das Paket bei DHL/);
  const cart = page.locator('#testCards .blk--cart');
  await cart.getByRole('button', { name: 'Mehr' }).first().click();
  await cart.getByRole('button', { name: /Entfernen.*Tee/ }).click();
  expect(await page.evaluate(() => window.__cardActions)).toEqual([{ type: 'cartQty', item: 'a', qty: 3 }, { type: 'cartQty', item: 'b', qty: 0 }]);
  await cart.getByRole('button', { name: 'Zur Kasse' }).click();
  await expect.poll(() => page.evaluate(() => window.__cardTexts.join())).toMatch(/Bestellung aus meinem Warenkorb/);
  await expect(liveDialog(page)).toHaveCount(0);
  await expect(page.locator('#chatInput')).toHaveValue('');
  await snap(page, page.locator('#testCards'), 'bestellung-warenkorb');
});
