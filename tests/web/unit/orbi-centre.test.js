import { describe, expect, it } from 'vitest';
import orbiCoreSource from '../../../crates/server/assets/orbicore.js?raw';

// Every form must sit in the middle of its box (core/orbi.js CENTRE), at every size.
const script = document.createElement('script');
script.textContent = `${orbiCoreSource};window.OrbiCore = OrbiCore;`;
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
