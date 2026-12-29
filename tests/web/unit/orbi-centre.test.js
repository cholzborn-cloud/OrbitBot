import { describe, expect, it } from 'vitest';
import orbiCoreSource from '../../../crates/server/assets/orbicore.js?raw';

// Every form must sit in the middle of its box (core/orbi.js CENTRE, FRONT, SLEEP), at every size and in every state:
// at rest within 0.5px (small) or 1.5 % of the size, and in motion with a mean over the whole loop that does.
const script = document.createElement('script');
// The frame loop is driven by hand (synthetic time), so a whole loop is measured the same way every time.
script.textContent = `${orbiCoreSource};window.OrbiCore = Object.create(OrbiCore, { subscribe: { value: tick => { window.__orbiTick = tick; } } });`;
document.head.append(script);
document.documentElement.dataset.motion = 'reduce';
const { O, orb, mountAll } = await import('../../../crates/server/assets/core/orbi.js');

describe('Orbi forms are centred', () => {
  for (const size of [16, 36, 100]) {
    it(`all forms at ${size}px: visible shape within 0.5px of the box middle and inside the box`, () => {
      const host = document.createElement('div');
      host.style.cssText = 'position:fixed;left:40px;top:40px;display:flex;flex-wrap:wrap;gap:60px;width:900px';
      host.innerHTML = `<style>.orbi{display:block;line-height:0}.orbi svg{display:block;overflow:visible}</style>${O.SHAPES.map(shape => orb(shape, size, 'data-color="#4f5ae0"')).join('')}`;
      document.body.append(host);
      mountAll(host);
      try {
        for (const element of host.querySelectorAll('.orbi')) {
          const box = element.getBoundingClientRect(), shape = element.querySelector('svg > g > g > g').getBoundingClientRect();
          const name = element.dataset.orbi;
          expect(Math.abs((shape.left + shape.right) / 2 - (box.left + box.right) / 2), `${name} horizontal`).toBeLessThanOrEqual(.5);
          expect(Math.abs((shape.top + shape.bottom) / 2 - (box.top + box.bottom) / 2), `${name} vertical`).toBeLessThanOrEqual(.5);
          expect(Math.max(shape.width, shape.height), `${name} size`).toBeLessThanOrEqual(size * .96 + .5);
        }
      } finally { host.remove(); }
    });
  }
});

/** Middle of the visible body (the form's own paths, without eyes and sleep letters) minus the middle of its box. */
function offset(element) {
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  for (const path of element.querySelector('svg > g > g > g').querySelectorAll(':scope > path:not([d=""])')) {
    const matrix = path.getScreenCTM(), length = path.getTotalLength();
    for (let i = 0; i <= 48; i++) {
      const point = path.getPointAtLength(length * i / 48).matrixTransform(matrix);
      left = Math.min(left, point.x); right = Math.max(right, point.x); top = Math.min(top, point.y); bottom = Math.max(bottom, point.y);
    }
  }
  const box = element.getBoundingClientRect();
  return [(left + right) / 2 - (box.left + box.right) / 2, (top + bottom) / 2 - (box.top + box.bottom) / 2];
}

// Seconds that hold a whole loop of each animation.
const LOOPS = { normal: 1, blick: 20, working: 19, waiting: 13.4, done: 7.5, schlaeft: 10 };

describe('Orbi forms stay centred in every state', () => {
  let clock = 100;
  for (const [state, seconds] of Object.entries(LOOPS)) {
    it(`${state}: rest pose and the mean of a whole loop within 1.5 % of the size`, () => {
      document.documentElement.dataset.motion = 'allow';
      const host = document.createElement('div');
      host.style.cssText = 'position:fixed;left:40px;top:40px;display:grid;grid-template-columns:repeat(5,100px);gap:10px';
      host.innerHTML = `<style>.orbi{display:block;line-height:0}.orbi svg{display:block;overflow:visible}</style>${O.SHAPES.map(shape => orb(shape, 100, `data-state="${state}" data-color="#4f5ae0"`)).join('')}`;
      document.body.append(host);
      mountAll(host);
      try {
        const figures = [...host.querySelectorAll('.orbi')];
        const check = (values, label) => figures.forEach((element, i) => {
          for (const [axis, value] of values[i].entries()) expect(Math.abs(value), `${element.dataset.orbi} ${label} ${'xy'[axis]}`).toBeLessThanOrEqual(1.5);
        });
        check(figures.map(offset), 'rest');
        const sum = figures.map(() => [0, 0]);
        let samples = 0;
        for (let frame = 0; frame < seconds * 30; frame++) {
          clock += 1 / 30;
          window.__orbiTick(clock);
          if (frame % 8) continue;
          samples++;
          figures.forEach((element, i) => offset(element).forEach((value, axis) => { sum[i][axis] += value; }));
        }
        check(sum.map(values => values.map(value => value / samples)), 'mean');
      } finally {
        host.remove();
        document.documentElement.dataset.motion = 'reduce';
      }
    }, 120000);
  }
});
