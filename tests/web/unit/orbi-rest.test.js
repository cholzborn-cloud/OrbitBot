import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import orbiCoreSource from '../../../crates/server/assets/orbicore.js?raw';

const script = document.createElement('script');
script.textContent = `${orbiCoreSource};window.OrbiCore = OrbiCore;`;
document.head.append(script);
const { holdJoy, liven, mount, setState } = await import('../../../crates/server/assets/core/orbi.js');

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
/** Any change to the picture of a figure: a new SVG or new values in the one that stands there. One frame is one call. */
const PICTURE = { childList: true, attributes: true, subtree: true };
/** How often the picture of a figure is drawn within `ms`. */
async function redraws(element, ms) {
  let count = 0;
  const observer = new MutationObserver(() => { count++; });
  observer.observe(element, PICTURE);
  await wait(ms);
  observer.disconnect();
  return count;
}
const add = attributes => {
  document.body.insertAdjacentHTML('beforeend', `<span class="orbi" data-orbi="strobi" data-size="96" ${attributes}></span>`);
  return document.body.lastElementChild;
};
/** The picture of a figure without its own clip path id. */
const picture = element => element.innerHTML.replace(/oc\d+/g, 'oc');
/** As if the window were minimised: the engine draws nothing while document.hidden is true. */
const hide = () => Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
const show = () => { delete document.hidden; };
// The test runs in a frame, which may or may not have the focus: every test says whether the figures may blink by themselves.
beforeEach(() => { vi.spyOn(document, 'hasFocus').mockReturnValue(false); });
afterEach(() => { show(); vi.restoreAllMocks(); document.body.innerHTML = ''; });

test('a figure that follows the pointer is not redrawn while the pointer rests', async () => {
  const element = add('data-follow');
  mount(element);
  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 400, clientY: 300 }));
  await wait(3000);
  expect(await redraws(element, 500)).toBe(0);
  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 5, clientY: 5 }));
  expect(await redraws(element, 300)).toBeGreaterThan(3);
});

test('a working figure keeps moving', async () => {
  const element = add('');
  setState(mount(element), 'working');
  expect(await redraws(element, 800)).toBeGreaterThan(5);
});

// A new SVG for every frame kept WebKit at a full processor core as soon as a few Orbis worked.
test('a working figure moves within the picture that stands there, and it is the same picture', async () => {
  const element = add('');
  const figure = mount(element);
  setState(figure, 'working');
  await wait(400);
  const svg = element.firstElementChild, fresh = document.createElement('span'), wrong = [];
  let replaced = 0, frames = 0;
  const observer = new MutationObserver(records => {
    frames++;
    if (records.some(record => record.type === 'childList' && record.target === element)) replaced++;
    fresh.innerHTML = figure.picture.html;
    if (fresh.innerHTML !== element.innerHTML) wrong.push(figure.picture.html);
  });
  observer.observe(element, PICTURE);
  await wait(3000);
  observer.disconnect();
  expect(frames).toBeGreaterThan(30);
  expect(wrong).toEqual([]);
  expect(replaced).toBeLessThan(frames / 5); // only when a part comes or goes (closed eyes, a hidden eye)
  expect(svg.isConnected || replaced > 0).toBe(true);
});

test('a picture somebody gave an attribute of their own is still drawn right', async () => {
  const element = add('');
  const figure = mount(element);
  element.firstElementChild.setAttribute('class', 'fremd');
  setState(figure, 'working');
  await wait(500);
  const fresh = document.createElement('span');
  fresh.innerHTML = figure.picture.html;
  expect(element.innerHTML.replace(' class="fremd"', '')).toBe(fresh.innerHTML);
});

test('the figure of the open chat rests like the others', async () => {
  const element = add('data-state="blick"');
  mount(element);
  await wait(1000);
  expect(await redraws(element, 500)).toBe(0);
});

test('now and then one resting figure in sight blinks and is still again afterwards', async () => {
  const figures = [add('data-state="blick"'), add('')];
  for (const element of figures) mount(element);
  document.hasFocus.mockReturnValue(true);
  vi.spyOn(Math, 'random').mockReturnValue(0); // every 4 s, the first figure in sight, a blink
  const counts = figures.map(() => 0);
  const observers = figures.map((element, i) => {
    const observer = new MutationObserver(() => { counts[i]++; });
    observer.observe(element, PICTURE);
    return observer;
  });
  await wait(9000);
  observers.forEach(observer => { observer.disconnect(); });
  expect(counts[0]).toBeGreaterThan(3);
  expect(counts[0]).toBeLessThan(60); // at most three blinks, not a running loop
  expect(counts[1]).toBe(0); // never two at once
  document.hasFocus.mockReturnValue(false);
  await wait(300);
  expect(await redraws(figures[0], 500)).toBe(0);
}, 20000);

test('a glance ends by itself, and a new state ends it at once', async () => {
  const element = add('');
  const figure = mount(element), rest = picture(element);
  liven(figure);
  await wait(400);
  expect(picture(element)).not.toBe(rest);
  await wait(1300);
  expect(picture(element)).toBe(rest);
  expect(await redraws(element, 300)).toBe(0);
  liven(figure);
  await wait(300);
  setState(figure, 'working');
  expect(figure.act).toBeNull();
  liven(figure);
  expect(figure.act).toBeNull(); // a working figure has no idle life
});

test('nothing blinks or glances with reduced motion', async () => {
  document.documentElement.dataset.motion = 'reduce';
  const element = add('');
  liven(mount(element));
  expect(await redraws(element, 500)).toBe(0);
  delete document.documentElement.dataset.motion;
});

test('a waiting figure sways and then rests until its next round', async () => {
  const element = add('');
  setState(mount(element), 'waiting');
  expect(await redraws(element, 1500)).toBeGreaterThan(20);
  await wait(3500);
  expect(await redraws(element, 800)).toBe(0);
}, 20000);

test('a waiting figure whose window was hidden in the middle of a sway still ends straight', async () => {
  const straight = add(''), hidden = add('');
  setState(mount(straight), 'waiting');
  setState(mount(hidden), 'waiting');
  await wait(800);
  hide();
  await wait(4000);
  show();
  await wait(2500);
  expect(picture(hidden)).toBe(picture(straight));
  expect(await redraws(hidden, 500)).toBe(0);
}, 20000);

// WebKit keeps every list matchMedia() returns and evaluates them all before each paint: 1800 new ones a second at rest.
test('the frame loop asks the system for no new media query', async () => {
  for (let i = 0; i < 5; i++) mount(add(''));
  setState(document.body.lastElementChild._orbi, 'working');
  await wait(200);
  const ask = vi.spyOn(window, 'matchMedia');
  await wait(500);
  expect(ask).not.toHaveBeenCalled();
});

test('a hidden window draws nothing, not even a working figure', async () => {
  const element = add('');
  setState(mount(element), 'working');
  await wait(300);
  hide();
  await wait(100);
  expect(await redraws(element, 500)).toBe(0);
});

test('a done figure hops with happy eyes and then stands still', async () => {
  const element = add(''), calm = add('');
  mount(element);
  mount(calm);
  setState(element._orbi, 'done');
  let top = 0;
  for (let i = 0; i < 20; i++) {
    await wait(40);
    top = Math.min(top, element._orbi.pose.y);
  }
  expect(top).toBeLessThan(-4);
  expect(getComputedStyle(element.querySelector('svg')).overflow).toBe('visible'); // or the top of a tall form is cut off
  expect(element.querySelector('[stroke-linecap="round"]')).not.toBeNull(); // the ^^ eyes
  await wait(2200);
  expect(await redraws(element, 500)).toBe(0);
  expect(element.querySelector('[stroke-linecap="round"]')).toBeNull();
  expect(Math.abs(element._orbi.pose.y)).toBe(0);
}, 20000);

test('a done figure whose window was hidden mid-hop lands and keeps no half closed eyes', async () => {
  const element = add('');
  setState(mount(element), 'done');
  await wait(300);
  hide();
  await wait(2500);
  show();
  await wait(2500);
  expect(element._orbi.pose).toMatchObject({ y: 0, happy: 0, sx: 1, sy: 1 });
  expect(await redraws(element, 500)).toBe(0);
}, 20000);

test('a hop interrupted by going back to normal comes down to the ground', async () => {
  const element = add('');
  setState(mount(element), 'done');
  await wait(330);
  setState(element._orbi, 'normal');
  await wait(2500);
  expect(Math.abs(element._orbi.pose.y)).toBeLessThan(.01);
  expect(await redraws(element, 500)).toBe(0);
});

/** Samples `read` every few milliseconds for `ms`. */
async function watch(read, ms) {
  const seen = [];
  for (const end = performance.now() + ms; performance.now() < end;) { await wait(15); seen.push(read()); }
  return seen;
}

test('the hop crouches clearly, goes high, and waits while its row is still on the way', async () => {
  const element = add('');
  const figure = mount(element);
  setState(figure, 'done');
  holdJoy(figure, .4);
  expect((await watch(() => figure.pose.y, 350)).every(y => y === 0)).toBe(true);
  const poses = await watch(() => ({ ...figure.pose }), 900);
  expect(Math.min(...poses.map(pose => pose.y))).toBeLessThan(-10);
  expect(Math.min(...poses.map(pose => pose.sy))).toBeLessThan(.9);
}, 20000);

test('a hop that has begun is not set back', async () => {
  const figure = mount(add(''));
  setState(figure, 'done');
  await wait(300);
  const before = figure.pose.y;
  holdJoy(figure, .4);
  await wait(60);
  expect(before).toBeLessThan(-1);
  expect(figure.pose.y).not.toBe(0);
}, 20000);

test('the open Orbi blinks more often than the rest, every fifth time twice', async () => {
  const open = add('data-state="blick"'), other = add('');
  const figure = mount(open);
  mount(other);
  document.hasFocus.mockReturnValue(true);
  vi.spyOn(Math, 'random').mockReturnValue(0); // every 4 s, and always within its 40 %
  const kinds = [];
  for (const end = performance.now() + 30000; kinds.length < 5 && performance.now() < end; await wait(20)) {
    expect(other._orbi.act).toBeFalsy();
    if (figure.act && kinds.at(-1) !== figure.act) kinds.push(figure.act);
  }
  expect(kinds.map(act => act.kind).sort()).toEqual(['blink', 'blink', 'blink', 'blink', 'double']); // wherever the count stands
}, 40000);

test('set down, it squashes, looks at the person and is still again', async () => {
  const element = add('');
  const figure = mount(element), rest = picture(element);
  setState(figure, 'normal');
  liven(figure, 'drop', .1);
  const poses = await watch(() => ({ ...figure.pose }), 700);
  expect(Math.min(...poses.map(pose => pose.sy))).toBeLessThan(.95);
  expect(Math.max(...poses.map(pose => pose.face || 0))).toBe(1);
  await wait(1200);
  expect(picture(element)).toBe(rest);
  expect(await redraws(element, 300)).toBe(0);
});

test('a yes blinks also while it works, once', async () => {
  const element = add('');
  const figure = mount(element);
  setState(figure, 'working');
  liven(figure, 'yes');
  expect((await watch(() => figure.pose.blink, 250)).some(blink => blink > .8)).toBe(true);
  expect(figure.act).toBeNull();
});
