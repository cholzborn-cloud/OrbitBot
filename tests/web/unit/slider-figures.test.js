import { afterEach, expect, test, vi } from 'vitest';
import '../../../crates/server/assets/core/slider.js';

const frames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(resolve, 0))));
afterEach(() => { vi.restoreAllMocks(); document.body.innerHTML = ''; });

// Every frame of a working Orbi had the whole page searched for tabs and switches.
test('a moving Orbi does not have the page searched for controls, a new control does', async () => {
  document.body.innerHTML = '<span class="orbi"></span><main></main>';
  await frames();
  const search = vi.spyOn(document, 'querySelectorAll');
  document.querySelector('.orbi').innerHTML = '<svg><g><path d="M0 0"/></g></svg>';
  await frames();
  document.querySelector('.orbi').innerHTML = '<svg></svg>';
  await frames();
  expect(search).not.toHaveBeenCalled();
  document.querySelector('main').innerHTML = '<button class="switch"></button>';
  await frames();
  expect(search).toHaveBeenCalled();
});
