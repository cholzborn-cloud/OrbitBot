import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// Every form sits in the middle of the area it is seen in, with the app's own CSS: the header pill, a chat row, the
// pinned tile, a group stack, and the small rail. The figures are put into the real elements, measured by the outline of
// their body (no eyes, no sleep letters), and taken out again by the next render.

const STATES = ['normal', 'blick', 'working', 'waiting', 'done', 'schlaeft'];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Fina']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { sidebar: { width: 335, collapsed: false } } }); });

async function start(page, mini) {
  await page.request.put('/api/settings', { data: { sidebar: { width: 335, collapsed: mini } } });
  await page.emulateMedia({ reducedMotion: 'reduce' }); // the resting pose of every state
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.sb-row').first()).toBeVisible();
  await expect(page.locator('#chatAvatarNew .orbi').first()).toBeVisible();
  await motionDone(page);
}

/** Per form and state, how far the body is from the middle of the area: [dx, dy] in px, and the air above and below. */
const measure = (page, { slot, area, size, stack = false }) => page.evaluate(async ({ slot, area, size, stack, states }) => {
  const { O, orb, mountAll } = await import('/assets/core/orbi.js');
  const holder = document.querySelector(slot), found = [];
  const before = [...holder.childNodes];
  for (const state of states) for (const shape of O.SHAPES) {
    const figure = orb(shape, stack ? Math.round(size * (stack === 1 ? .72 : .64)) : size, `data-state="${state}"`);
    holder.innerHTML = stack ? `<span class="stack" data-n="${stack}" data-stack="${size}">${figure.repeat(stack)}</span>` : figure;
    mountAll(holder);
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const path of holder.querySelectorAll('.orbi > svg > g > g > g > path:not([d=""])')) {
      const matrix = path.getScreenCTM(), length = path.getTotalLength();
      for (let i = 0; i <= 96; i++) {
        const point = path.getPointAtLength(length * i / 96).matrixTransform(matrix);
        left = Math.min(left, point.x); right = Math.max(right, point.x); top = Math.min(top, point.y); bottom = Math.max(bottom, point.y);
      }
    }
    const box = holder.closest(area).getBoundingClientRect();
    found.push({ name: `${shape} ${state}`, dx: (left + right) / 2 - (box.left + box.right) / 2, dy: (top + bottom) / 2 - (box.top + box.bottom) / 2, above: top - box.top, below: box.bottom - bottom, left: left - box.left });
  }
  holder.replaceChildren(...before);
  return found;
}, { slot, area, size, stack, states: STATES });

const within = size => Math.max(.5, size * .015);

test('the header pill: as much air above the figure as below, for every form and state', async ({ page }) => {
  await start(page, false);
  for (const found of await measure(page, { slot: '#chatAvatarNew', area: '.identity', size: 28 })) {
    expect(Math.abs(found.above - found.below), `${found.name} air above and below`).toBeLessThanOrEqual(2 * within(28));
    expect(found.left, `${found.name} air at the left`).toBeGreaterThanOrEqual(5);
  }
});

test('a group of different forms stands in the middle by what is seen of it', async ({ page }) => {
  await start(page, false);
  const found = await page.evaluate(async () => {
    const { O, orb, mountAll } = await import('/assets/core/orbi.js');
    const holder = document.querySelector('#chatAvatarNew'), before = [...holder.childNodes], out = [];
    const measureBox = () => {
      const box = holder.closest('.identity').getBoundingClientRect();
      const bodies = [...holder.querySelectorAll('.orbi > svg > g > g > g')].map(body => body.getBoundingClientRect());
      const slot = holder.getBoundingClientRect(), mid = (a, b) => (Math.min(...a) + Math.max(...b)) / 2;
      return { dy: mid(bodies.map(b => b.top), bodies.map(b => b.bottom)) - (box.top + box.bottom) / 2, dx: mid(bodies.map(b => b.left), bodies.map(b => b.right)) - (slot.left + slot.right) / 2 };
    };
    for (const n of [2, 3]) for (let i = 0; i < O.SHAPES.length; i++) {
      const shapes = Array.from({ length: n }, (_, k) => O.SHAPES[(i * (k + 1) + 7 * k) % O.SHAPES.length]);
      holder.innerHTML = `<span class="stack" data-n="${n}" data-stack="28">${shapes.map(shape => orb(shape, 18)).join('')}</span>`;
      mountAll(holder);
      out.push({ name: shapes.join('+'), ...measureBox() });
    }
    holder.replaceChildren(...before);
    return out;
  });
  for (const { name, dx, dy } of found) {
    expect(Math.abs(dy), `${name} dy`).toBeLessThanOrEqual(.5);
    expect(Math.abs(dx), `${name} dx`).toBeLessThanOrEqual(.5);
  }
});

test('the header pill with a group stack stands on the middle line', async ({ page }) => {
  await start(page, false);
  for (const stack of [2, 3]) for (const found of await measure(page, { slot: '#chatAvatarNew', area: '.identity', size: 28, stack })) expect(Math.abs(found.dy), `${found.name} of ${stack}`).toBeLessThanOrEqual(.6);
});

for (const mini of [false, true]) test(`${mini ? 'small rail' : 'sidebar'}: rows, tile and stack hold the figure in the middle`, async ({ page }) => {
  await start(page, mini);
  const places = [
    { slot: '.sb-row .sb-fig', area: '.sb-row', size: 36, x: mini }, // beside the words only the line's middle counts
    { slot: '.sb-tile .sb-fig', area: '.sb-fig', size: mini ? 36 : 64, x: true },
    { slot: '.sb-row .sb-fig', area: '.sb-fig', size: 36, x: true, stack: 1 },
  ];
  for (const { slot, area, size, x, stack } of places) {
    for (const found of await measure(page, { slot, area, size, stack })) {
      expect(Math.abs(found.dy), `${slot} ${found.name} dy`).toBeLessThanOrEqual(within(size));
      if (x) expect(Math.abs(found.dx), `${slot} ${found.name} dx`).toBeLessThanOrEqual(within(size));
    }
  }
});
