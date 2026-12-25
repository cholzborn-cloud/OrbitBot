import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// The window "Arbeitsrechner": the live picture of an Orbi's computer. The other end is a small VNC
// server in this file (`page.routeWebSocket`), so no container is needed: it can go away, come back
// and write down what the user types and clicks.

const WIDTH = 320, HEIGHT = 200;

/** Speaks RFB 3.8 without a password: one grey picture, and a list of the user's keys and clicks. */
class Vnc {
  constructor() { this.up = true; this.opened = 0; this.live = []; this.keys = []; this.clicks = 0; }

  accept(ws) {
    this.opened += 1;
    if (!this.up) { ws.close(); return; }
    this.live.push(ws);
    let buffer = Buffer.alloc(0), step = 'version';
    ws.send(Buffer.from('RFB 003.008\n'));
    const take = size => { const head = buffer.subarray(0, size); buffer = buffer.subarray(size); return head; };
    ws.onMessage(data => {
      buffer = Buffer.concat([buffer, Buffer.from(data)]);
      while (buffer.length) {
        if (step === 'version') { if (buffer.length < 12) return; take(12); ws.send(Buffer.from([1, 1])); step = 'security'; continue; }
        if (step === 'security') { take(1); ws.send(Buffer.alloc(4)); step = 'init'; continue; }
        if (step === 'init') { take(1); ws.send(serverInit()); step = 'live'; continue; }
        const type = buffer[0];
        const size = { 0: 20, 2: buffer.length >= 4 ? 4 + 4 * buffer.readUInt16BE(2) : 99, 3: 10, 4: 8, 5: 6, 6: 8, 150: 10 }[type];
        if (!size) throw new Error(`unknown RFB message ${type}`);
        if (buffer.length < size) return;
        const message = take(size);
        if (type === 3 && !message[1]) ws.send(picture());
        if (type === 4 && message[1]) this.keys.push(message.readUInt32BE(4));
        if (type === 5 && message[1] === 1) this.clicks += 1;
      }
    });
  }

  drop() { for (const ws of this.live.splice(0)) ws.close(); }
}

function serverInit() {
  const name = Buffer.from('test'), init = Buffer.alloc(24);
  init.writeUInt16BE(WIDTH, 0); init.writeUInt16BE(HEIGHT, 2);
  init.set([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0], 4);
  init.writeUInt32BE(name.length, 20);
  return Buffer.concat([init, name]);
}

/** One full raw frame. */
function picture() {
  const head = Buffer.alloc(16);
  head.writeUInt16BE(1, 2); head.writeUInt16BE(WIDTH, 8); head.writeUInt16BE(HEIGHT, 10);
  return Buffer.concat([head, Buffer.alloc(WIDTH * HEIGHT * 4, 0x88)]);
}

let vnc, takeovers;
test.beforeEach(async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  vnc = new Vnc();
  takeovers = [];
  await page.routeWebSocket(/\/api\/bots\/[^/]+\/screen$/, ws => vnc.accept(ws));
  // noVNC looks for `send`, `close` and the others on the class itself; Playwright's stand-in inherits them.
  await page.addInitScript(() => {
    const own = WebSocket.prototype, base = Object.getPrototypeOf(own);
    for (const [name, value] of Object.entries(Object.getOwnPropertyDescriptors(base))) if (!Object.hasOwn(own, name)) Object.defineProperty(own, name, value);
  });
  // This server has no container to take over; the answer is the one a real one gives.
  await page.route(/\/api\/bots\/[^/]+\/takeover$/, route => {
    takeovers.push(route.request().postDataJSON().on);
    return route.fulfill({ json: { ok: true, takeover: takeovers.at(-1) } });
  });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

const open = page => page.evaluate(async () => (await import('/assets/orbis.js')).openComputer());
const screen = page => page.locator('#screen');

test('the picture comes back by itself after the line broke', async ({ page }) => {
  await open(page);
  await expect(screen(page)).toHaveAttribute('data-state', 'live');
  vnc.up = false;
  vnc.drop();
  await expect(screen(page)).toContainText('Verbinde neu');
  // Long gone: the window says so and goes on trying.
  await expect(screen(page)).toHaveAttribute('data-state', 'error', { timeout: 15000 });
  await expect(screen(page)).toContainText('siehst du hier live zu');
  vnc.up = true;
  await expect(screen(page)).toHaveAttribute('data-state', 'live', { timeout: 15000 });
  await expect(screen(page).locator('canvas')).toHaveCount(1);
  await expect(screen(page).locator('.oo-none, .oo-connect')).toHaveCount(0);
});

test('a computer that starts later shows up without a click, and at once when the line is back', async ({ page }) => {
  vnc.up = false;
  await open(page);
  await expect(screen(page)).toHaveAttribute('data-state', 'error', { timeout: 15000 });
  vnc.up = true;
  await page.evaluate(() => dispatchEvent(new Event('online')));
  await expect(screen(page)).toHaveAttribute('data-state', 'live', { timeout: 1500 });
});

test('watching sends nothing, taking control sends keys and clicks on the same picture', async ({ page }) => {
  await open(page);
  await expect(screen(page)).toHaveAttribute('data-state', 'live');
  const canvas = screen(page).locator('canvas');
  await canvas.click();
  await page.keyboard.type('nein');
  expect(vnc.keys).toEqual([]);
  expect(vnc.clicks).toBe(0);

  await page.locator('#takeoverBtn').click();
  await expect(page.locator('#finishTakeover')).toBeVisible();
  // No new connection, and the keyboard is on the screen without a click into it first.
  await page.keyboard.type('ja');
  await expect.poll(() => vnc.keys).toEqual([0x6a, 0x61]);
  await canvas.click();
  await expect.poll(() => vnc.clicks).toBe(1);
  expect(vnc.opened).toBe(1);

  await page.locator('#finishTakeover').click();
  await expect(page.locator('#takeoverBtn')).toBeVisible();
  await canvas.click();
  await page.keyboard.type('x');
  expect(vnc.keys).toEqual([0x6a, 0x61]);
  expect(takeovers).toEqual([true, false]);
});

test('closing the window ends the picture and gives the control back', async ({ page }) => {
  await open(page);
  await expect(screen(page)).toHaveAttribute('data-state', 'live');
  await page.locator('#takeoverBtn').click();
  await expect(page.locator('#finishTakeover')).toBeVisible();
  await page.locator('#orbisComputer [data-close]').first().click();
  await expect(page.locator('#orbisComputer')).toHaveCount(0);
  await expect.poll(() => takeovers).toEqual([true, false]);
  vnc.drop();
  await page.waitForTimeout(1500);
  expect(vnc.opened).toBe(1);
});

for (const [name, width, height] of [['narrow', 390, 780], ['wide', 1900, 700]]) {
  test(`the picture keeps its shape in a ${name} window`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page);
    await expect(screen(page)).toHaveAttribute('data-state', 'live');
    const canvas = screen(page).locator('canvas');
    await expect.poll(async () => { const box = await canvas.boundingBox(); return Math.abs(box.width / box.height - WIDTH / HEIGHT) < 0.02; }).toBe(true);
    // At rest: a picture measured while the window opened would stay too small.
    await motionDone(page);
    await expect.poll(() => page.evaluate(() => document.querySelector('#screen').getBoundingClientRect().width - document.querySelector('#screen canvas').getBoundingClientRect().width)).toBeLessThan(3);
    const frame = await screen(page).boundingBox();
    expect(frame.x).toBeGreaterThanOrEqual(0);
    expect(frame.x + frame.width).toBeLessThanOrEqual(width);
    expect(frame.y + frame.height).toBeLessThanOrEqual(height);
  });
}

test('closing the window before the control was handed over gives it back all the same', async ({ page }) => {
  let answer;
  const gate = new Promise(resolve => { answer = resolve; });
  await page.route(/\/api\/bots\/[^/]+\/takeover$/, async route => {
    if (route.request().postDataJSON().on) await gate;
    return route.fallback();
  });
  await open(page);
  await page.locator('#takeoverBtn').click();
  await page.locator('#orbisComputer [data-close]').first().click();
  await expect(page.locator('#orbisComputer')).toHaveCount(0);
  answer();
  await expect.poll(() => takeovers).toEqual([true, false]);
  expect(await page.evaluate(async () => (await import('/assets/core/app.js')).store.get().bots.some(bot => bot.takeover))).toBe(false);
});
