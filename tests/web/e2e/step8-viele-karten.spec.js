import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';

// Many cards in one message (maintainer 2026-12-10: "unendlich karten pro nachricht"): one `botctl show` with five cards of
// different types is one message; a later show of the same request is appended live, without a reload; a list of 40
// entries opens in one tap; the buttons of the third card work. Shots go to VIELE_KARTEN_SHOTS (else the test output).

test.describe.configure({ mode: 'serial', timeout: 120_000 });

const shot = name => {
  const dir = process.env.VIELE_KARTEN_SHOTS;
  if (!dir) return test.info().outputPath(name);
  mkdirSync(dir, { recursive: true });
  return join(dir, name);
};
const hotels = n => ({ type: 'hotels', title: 'Lissabon · 15.–22. Jan.', nights: '7 Nächte', total: n,
  items: Array.from({ length: n }, (_, i) => ({ name: `Hotel ${i + 1}`, price: `${50 + i} €`, total: `${350 + 7 * i} €`, rating: 4.1 })) });

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  await request.delete(`/api/bots/${bot.id}/messages`);
});

test('one message carries five cards, a 40-entry list and working buttons in its third card', async ({ request, page }) => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const cards = [CARDS.flights, CARDS.weather, hotels(40), CARDS.places, CARDS.products];
  // The second show of the same run is appended to the same message while the page is open.
  const out = await runAsOrbi(request, [
    readPages(CARDS.products),
    orbiCall('show', { cards, text: 'Alles für Lissabon: Flug, Wetter, Hotels, Essen und Schuhe.' }),
    'sleep 1',
    orbiCall('show', { card: CARDS.grid, text: 'Dazu ein Preisvergleich.' }),
    'echo END',
  ].join('\n'));
  expect(out.match(/"shown":true.* HTTP=200/g)).toHaveLength(2);
  const list = await (await request.get(`/api/bots/${bot.id}/messages`)).json();
  const stacks = list.filter(m => m.card?.kind === 'stack');
  expect(stacks).toHaveLength(1);
  expect(stacks[0].card.cards.map(c => c.type)).toEqual(['flights', 'weather', 'hotels', 'places', 'products', 'grid']);
  expect(stacks[0].text).toContain('Dazu ein Preisvergleich.');

  // Live: all six cards are in one stack without a reload.
  const stack = page.locator('.blk-stack');
  await expect(stack).toHaveCount(1);
  await expect(stack.locator('> .blk[data-block]')).toHaveCount(6);
  const third = stack.locator('> .blk').nth(2);
  await expect(third).toHaveClass(/blk--hotels/);
  await expect(third).toHaveAttribute('data-card', '2');

  // Consistent gaps between the cards.
  const gaps = await stack.evaluate(el => {
    const boxes = [...el.children].map(c => c.getBoundingClientRect());
    return boxes.slice(1).map((b, i) => Math.round(b.top - boxes[i].bottom));
  });
  expect(new Set(gaps).size).toBe(1);
  expect(gaps[0]).toBe(12);

  // A shot of the whole stack before anything is opened: the window is made tall enough for all six cards.
  const browser = page.context().browser().browserType().name();
  await page.setViewportSize({ width: 1440, height: 3600 });
  await page.waitForTimeout(500);
  await page.screenshot({ path: shot(`${browser}-stack.png`), fullPage: true });
  await page.setViewportSize({ width: 1440, height: 900 });

  // The third card: 6 first, "Alle 40 zeigen" shows all 40, the first new one gets the focus.
  await expect(third.locator('[data-open]')).toHaveCount(6);
  await third.getByRole('button', { name: 'Alle 40 zeigen' }).click();
  await expect(third.locator('[data-open]')).toHaveCount(40);
  await expect(third.locator('[data-open="6"]')).toBeFocused();
  // The fifth card's list stays as it was: its own state.
  await expect(stack.locator('> .blk').nth(4).locator('[data-open]')).toHaveCount(6);
  // A row of the third card opens its own detail window.
  await third.locator('[data-open="12"]').click();
  const dialog = page.locator('.modal.open:not([inert]) .blk-dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Hotel 13');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);

  await page.waitForTimeout(400);
  await page.screenshot({ path: shot(`${browser}-third-card-open.png`) });
});
