import { afterEach, expect, test } from 'vitest';
import orbiCoreSource from '../../../crates/server/assets/orbicore.js?raw';

const script = document.createElement('script');
script.textContent = `${orbiCoreSource};window.OrbiCore = OrbiCore;`;
document.head.append(script);
const { mount, setState } = await import('../../../crates/server/assets/core/orbi.js');

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
/** How often the picture of a figure is replaced within `ms`. */
async function redraws(element, ms) {
  let count = 0;
  const observer = new MutationObserver(records => { count += records.length; });
  observer.observe(element, { childList: true });
  await wait(ms);
  observer.disconnect();
  return count;
}
const add = attributes => {
  document.body.insertAdjacentHTML('beforeend', `<span class="orbi" data-orbi="strobi" data-size="96" ${attributes}></span>`);
  return document.body.lastElementChild;
};
afterEach(() => { document.body.innerHTML = ''; });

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
