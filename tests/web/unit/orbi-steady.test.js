import { expect, test, vi } from 'vitest';
import source from '../../../crates/server/assets/orbicore.js?raw';

// The frame loop is run by hand here: half a minute of work for every form takes a moment.
let frame;
const engine = new Function(`${source};return OrbiCore;`)();
window.OrbiCore = Object.create(engine, { subscribe: { value: run => { frame = run; } } });
const { mountAll, orb } = await import('../../../crates/server/assets/core/orbi.js');

// Every SVG thrown away stays in WebKit's memory for long: the page of the Mac app grew to 2 GB while six Orbis worked.
test('no form throws its picture away while it works, however its head turns', () => {
  document.body.innerHTML = engine.SHAPES.map(shape => orb(shape, 36, 'data-state="working"')).join('');
  mountAll();
  const figures = [...document.querySelectorAll('.orbi')], first = figures.map(figure => figure.firstElementChild), moved = new Set();
  const built = Object.fromEntries(engine.SHAPES.map(shape => [shape, 0]));
  const before = figures.map(figure => figure.innerHTML);
  for (let i = 0; i < 600; i++) {
    frame(100 + i / 20);
    figures.forEach((figure, k) => {
      if (figure.firstElementChild !== first[k]) { built[engine.SHAPES[k]]++; first[k] = figure.firstElementChild; }
      if (i === 300 && figure.innerHTML !== before[k]) moved.add(k);
    });
  }
  expect(moved.size).toBe(figures.length);
  expect(built).toEqual(Object.fromEntries(engine.SHAPES.map(shape => [shape, 0])));
});

test('a gaze that is only tried out does not draw the body, and nothing is drawn while nothing is to be seen', () => {
  const eyes = vi.fn(engine.eyesGeometry), whole = vi.fn(engine.renderGeometry);
  Object.defineProperties(window.OrbiCore, { eyesGeometry: { value: eyes }, renderGeometry: { value: whole } });
  document.body.innerHTML = orb('nova', 36, 'data-state="working"');
  mountAll();
  frame(200);
  whole.mockClear();
  for (let i = 1; i <= 400; i++) frame(200 + i / 20);
  expect(eyes.mock.calls.length).toBeGreaterThan(400);
  expect(whole.mock.calls.length).toBeGreaterThan(150);
  expect(whole.mock.calls.length).toBeLessThan(350);
});
