import { afterEach, describe, expect, it, vi } from 'vitest';
import { closePops, placePop } from '../../../crates/server/assets/core/ui.js';
import '../../../crates/server/assets/core/slider.js';

const press = (target, key, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
const style = document.createElement('style');
style.textContent = '.pop{position:fixed;display:none;padding:6px;min-width:120px}.pop.open{display:block}.pop button{display:block;width:100%;height:24px}.tabs,.oo-tab,.oo-filter,.filter,.cm-tabs,[role=tablist]{position:relative}.tab-slider{position:absolute;left:0;top:0}';
document.head.append(style);
const menu = (html, id) => { const pop = document.createElement('div'); pop.className = 'pop'; if (id) pop.id = id; pop.innerHTML = html; document.body.append(pop); return pop; };
afterEach(() => { document.body.innerHTML = ''; });

describe('menus: ONE placement and keyboard implementation', () => {
  it('opens next to an element, fully inside the window, and marks rows as menu items', () => {
    const anchor = document.createElement('button'); anchor.textContent = 'Anker'; anchor.style.cssText = 'position:fixed;left:5px;top:5px'; document.body.append(anchor);
    const pop = menu('<button>Eins</button><hr><button>Zwei</button>');
    placePop(pop, anchor);
    expect(pop.classList.contains('open')).toBe(true);
    expect(pop.getAttribute('role')).toBe('menu');
    expect([...pop.querySelectorAll('button')].every(b => b.getAttribute('role') === 'menuitem')).toBe(true);
    expect(parseFloat(pop.style.left)).toBeGreaterThanOrEqual(8);
    expect(parseFloat(pop.style.top)).toBeGreaterThan(5);
  });

  it('Escape closes the topmost submenu first, even when focus still sits on the row that opened it', () => {
    const anchor = document.createElement('button'); anchor.textContent = 'Anker'; document.body.append(anchor);
    const parent = menu('<button id="row">Gruppen</button>', 'p1');
    const sub = menu('<button>Eins</button>', 's1');
    placePop(parent, anchor);
    placePop(sub, parent.querySelector('#row'), { side: 'right', parent });
    parent.querySelector('#row').focus(); // focus did not move into the submenu
    press(parent.querySelector('#row'), 'Escape');
    expect(sub.classList.contains('open')).toBe(false);
    expect(parent.classList.contains('open')).toBe(true);
    expect(document.activeElement).toBe(parent.querySelector('#row'));
  });

  it('opens at a point (right-click) and clamps it into the window', () => {
    const pop = menu('<button>A</button>');
    placePop(pop, { x: innerWidth + 500, y: innerHeight + 500 });
    expect(parseFloat(pop.style.left) + pop.offsetWidth).toBeLessThanOrEqual(innerWidth - 8 + 0.5);
    expect(parseFloat(pop.style.top) + pop.offsetHeight).toBeLessThanOrEqual(innerHeight - 8 + 0.5);
  });

  it('a submenu (eltern) keeps its parent open; opening a sibling closes both', () => {
    const parent = menu('<button id="row" aria-haspopup="menu">Mehr</button>', 'p');
    const child = menu('<button>Kind</button>', 'c');
    const other = menu('<button>Anderes</button>', 'o');
    placePop(parent, { x: 20, y: 20 });
    const row = parent.querySelector('#row');
    placePop(child, row, { side: 'right', parent: parent });
    expect(parent.classList.contains('open') && child.classList.contains('open')).toBe(true);
    expect(child.getBoundingClientRect().left).toBeGreaterThan(row.getBoundingClientRect().right - 1);
    placePop(other, { x: 50, y: 50 });
    expect(parent.classList.contains('open') || child.classList.contains('open')).toBe(false);
  });

  it('arrows, Home and End move between rows', () => {
    const pop = menu('<button id="a">A</button><button id="b" disabled>B</button><button id="c">C</button>');
    placePop(pop, { x: 20, y: 20 });
    pop.querySelector('#a').focus();
    press(document.activeElement, 'ArrowDown'); expect(document.activeElement.id).toBe('c');
    press(document.activeElement, 'ArrowDown'); expect(document.activeElement.id).toBe('a');
    press(document.activeElement, 'End'); expect(document.activeElement.id).toBe('c');
    press(document.activeElement, 'Home'); expect(document.activeElement.id).toBe('a');
  });

  it('ArrowRight opens a submenu and focuses its first row; ArrowLeft / Escape return to the parent row and keep the parent', () => {
    const parent = menu('<button id="row" aria-haspopup="menu">Mehr</button><button id="x">X</button>', 'p');
    const child = menu('<button id="k1">K1</button><button id="k2">K2</button>', 'c');
    placePop(parent, { x: 20, y: 20 });
    const row = parent.querySelector('#row');
    row.addEventListener('click', () => placePop(child, row, { side: 'right', parent: parent }));
    row.focus();
    press(row, 'ArrowRight');
    expect(child.classList.contains('open')).toBe(true);
    expect(document.activeElement.id).toBe('k1');
    press(document.activeElement, 'ArrowLeft');
    expect(child.classList.contains('open')).toBe(false);
    expect(parent.classList.contains('open')).toBe(true);
    expect(document.activeElement).toBe(row);
    press(row, 'ArrowRight'); press(document.activeElement, 'Escape');
    expect(child.classList.contains('open')).toBe(false); // Escape in a submenu closes only the submenu
    expect(parent.classList.contains('open')).toBe(true);
  });

  it('Escape on a root menu closes it and gives focus back to the opener', () => {
    const anchor = document.createElement('button'); document.body.append(anchor);
    const pop = menu('<button>A</button>');
    placePop(pop, anchor);
    pop.querySelector('button').focus();
    press(document.activeElement, 'Escape');
    expect(pop.classList.contains('open')).toBe(false);
    expect(document.activeElement).toBe(anchor);
  });

  it('closePops(keep) keeps the menu and the menus it hangs from', () => {
    const a = menu('<button>a</button>'), b = menu('<button>b</button>'), c = menu('<button>c</button>');
    [a, b, c].forEach(pop => pop.classList.add('open'));
    b._parent = a;
    closePops(b);
    expect([a, b, c].map(pop => pop.classList.contains('open'))).toEqual([true, true, false]);
  });
});

const tabs = (items, role = 'tablist', cls = 'tabs') => {
  const group = document.createElement('div'); group.className = cls; group.setAttribute('role', role);
  group.innerHTML = items.map(([id, on]) => `<button type="button" role="tab" data-id="${id}" aria-selected="${on}" class="${on ? 'on' : ''}">${id}</button>`).join('');
  group.addEventListener('click', event => { const button = event.target.closest('button'); if (!button) return; group.querySelectorAll('button').forEach(item => { item.classList.toggle('on', item === button); item.setAttribute('aria-selected', String(item === button)); }); });
  document.body.append(group);
  return group;
};
const frames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));

describe('tablists: arrow keys and roving tabindex', () => {
  it('ArrowRight / ArrowLeft / Home / End move focus and choose the tab, wrapping around', () => {
    const group = tabs([['a', true], ['b', false], ['c', false]]);
    const [a, b, c] = group.querySelectorAll('button');
    a.focus();
    press(a, 'ArrowRight'); expect(document.activeElement).toBe(b); expect(b.getAttribute('aria-selected')).toBe('true');
    press(b, 'End'); expect(document.activeElement).toBe(c);
    press(c, 'ArrowRight'); expect(document.activeElement).toBe(a);
    press(a, 'ArrowLeft'); expect(document.activeElement).toBe(c);
    press(c, 'Home'); expect(document.activeElement).toBe(a);
  });

  it('only the chosen tab is in the Tab order, and it follows the choice', async () => {
    const group = tabs([['a', true], ['b', false]]);
    await frames();
    const [a, b] = group.querySelectorAll('button');
    expect([a.tabIndex, b.tabIndex]).toEqual([0, -1]);
    b.click(); await frames();
    expect([a.tabIndex, b.tabIndex]).toEqual([-1, 0]);
  });

  it('a role=group pill or chip row is a single-choice row too: one Tab stop, arrows choose', async () => {
    const group = document.createElement('div'); group.className = 'filter'; group.setAttribute('role', 'group');
    group.innerHTML = '<button aria-pressed="true" class="on">Alle</button><button aria-pressed="false">Mehr</button>';
    group.addEventListener('click', event => { const button = event.target.closest('button'); if (!button) return; group.querySelectorAll('button').forEach(item => { item.classList.toggle('on', item === button); item.setAttribute('aria-pressed', String(item === button)); }); });
    document.body.append(group); await frames();
    const [a, b] = group.querySelectorAll('button');
    expect([a.tabIndex, b.tabIndex]).toEqual([0, -1]);
    a.focus(); press(a, 'ArrowRight'); expect(document.activeElement).toBe(b); expect(b.getAttribute('aria-pressed')).toBe('true');
    await frames(); expect([a.tabIndex, b.tabIndex]).toEqual([-1, 0]);
    press(b, 'ArrowDown'); expect(document.activeElement).toBe(b); // a horizontal row ignores up and down
  });

  it('a radiogroup (colours, figures) moves and chooses with all four arrows, Home and End, with one Tab stop', async () => {
    const group = document.createElement('div'); group.setAttribute('role', 'radiogroup');
    group.innerHTML = [1, 2, 3].map(n => `<button type="button" role="radio" aria-checked="${n === 1}" data-n="${n}">${n}</button>`).join('');
    group.addEventListener('click', event => { const radio = event.target.closest('[role=radio]'); if (!radio) return; group.querySelectorAll('[role=radio]').forEach(item => item.setAttribute('aria-checked', String(item === radio))); });
    document.body.append(group); await frames();
    const [a, b, c] = group.querySelectorAll('button');
    expect([a.tabIndex, b.tabIndex, c.tabIndex]).toEqual([0, -1, -1]);
    a.focus(); press(a, 'ArrowDown'); expect(document.activeElement).toBe(b); expect(b.getAttribute('aria-checked')).toBe('true');
    press(b, 'ArrowLeft'); expect(document.activeElement).toBe(a);
    press(a, 'End'); expect(document.activeElement).toBe(c);
    press(c, 'ArrowRight'); expect(document.activeElement).toBe(a);
    await frames(); expect([a.tabIndex, b.tabIndex, c.tabIndex]).toEqual([0, -1, -1]);
  });
});

describe('ONE moving slider under every segmented control', () => {
  for (const [name, cls, role] of [['pill tabs', 'tabs', 'tablist'], ['dialog tabs', 'oo-tab', 'tablist'], ['panel tabs', 'oo-tab large', 'tablist'], ['library filter', 'oo-filter', 'group'], ['chip row', 'filter', 'group'], ['model tabs', 'cm-tabs', 'tablist'], ['any other tablist', 'irgendwas', 'tablist']]) {
    it(`${name} gets exactly one .tab-slider, sized to the chosen button`, async () => {
      const group = document.createElement('div'); group.className = cls; group.setAttribute('role', role);
      group.style.cssText = 'display:flex;gap:4px;width:300px';
      group.innerHTML = '<button type="button" class="on" aria-pressed="true" aria-selected="true" style="width:60px;height:20px">A</button><button type="button" aria-pressed="false" aria-selected="false" style="width:90px;height:20px">B</button>';
      document.body.append(group);
      await frames();
      const sliders = group.querySelectorAll(':scope > .tab-slider');
      expect(sliders).toHaveLength(1);
      expect(group.classList.contains('has-slider')).toBe(true);
      expect(sliders[0].style.width).toBe('60px');
      expect(sliders[0].getAttribute('aria-hidden')).toBe('true');
    });
  }

  it('moving the choice glides place and size (translate + width), never scale, which would squash the round ends', async () => {
    const group = document.createElement('div'); group.className = 'tabs'; group.setAttribute('role', 'tablist'); group.style.cssText = 'display:flex;width:300px';
    group.innerHTML = '<button class="on" aria-selected="true" style="width:60px;height:20px">A</button><button aria-selected="false" style="width:120px;height:20px">B</button>';
    document.body.append(group); await frames();
    const slider = group.querySelector('.tab-slider');
    const [first, second] = group.querySelectorAll('button');
    second.classList.add('on'); second.setAttribute('aria-selected', 'true'); first.classList.remove('on'); first.setAttribute('aria-selected', 'false');
    await frames();
    const animations = slider.getAnimations();
    expect(animations.length).toBe(1);
    const [from] = animations[0].effect.getKeyframes();
    const properties = Object.keys(from).filter(key => !['offset', 'easing', 'composite', 'computedOffset'].includes(key)).sort();
    expect(properties).toEqual(['height', 'transform', 'width']);
    expect(from.transform).not.toContain('scale');
    expect(from.width).toBe('60px');
    expect(animations[0].effect.getTiming().duration).toBeLessThanOrEqual(260);
    expect(slider.style.width).toBe('120px');
    expect(slider.style.transform).toBe('translate(60px, 0px)');
  });

  it('with reduced motion the slider jumps (no animation)', async () => {
    document.documentElement.dataset.motion = 'reduce';
    try {
      const group = document.createElement('div'); group.className = 'tabs'; group.setAttribute('role', 'tablist'); group.style.cssText = 'display:flex;width:300px';
      group.innerHTML = '<button class="on" aria-selected="true" style="width:60px;height:20px">A</button><button aria-selected="false" style="width:120px;height:20px">B</button>';
      document.body.append(group); await frames();
      const [first, second] = group.querySelectorAll('button');
      second.classList.add('on'); second.setAttribute('aria-selected', 'true'); first.classList.remove('on'); first.setAttribute('aria-selected', 'false'); await frames();
      expect(group.querySelector('.tab-slider').getAnimations()).toHaveLength(0);
    } finally { delete document.documentElement.dataset.motion; }
  });
});

describe('moving parts glide even when their screen is rebuilt with innerHTML', () => {
  let hosts = 0; // every test gets its own id, so the keys (and the short memory of removed controls) never meet
  const host = html => { const box = document.createElement('div'); box.id = `rebuilt-${++hosts}`; box.innerHTML = html; document.body.append(box); return box; };
  const tabsHtml = chosen => `<div class="tabs" role="tablist">${['A', 'Breit', 'C'].map(label => `<button type="button" role="tab" class="${label === chosen ? 'on' : ''}" aria-selected="${label === chosen}" style="width:${label === 'Breit' ? 120 : 60}px;height:20px">${label}</button>`).join('')}</div>`;

  it('a rebuilt segmented control plays the slider from where the old one was (place and size, no scale)', async () => {
    const box = host(tabsHtml('A'));
    await frames();
    box.innerHTML = tabsHtml('Breit'); // new elements, the chosen tab moved
    await frames();
    const slider = box.querySelector('.tab-slider');
    expect(slider.style.transform).toBe('translate(60px, 0px)');
    const animations = slider.getAnimations();
    expect(animations).toHaveLength(1);
    const [from, to] = animations[0].effect.getKeyframes();
    expect(from.transform).toBe('translate(0px, 0px)'); // starts at the old place (tab A)
    expect(from.width).toBe('60px'); // with the old size, the new tab is 120 px wide
    expect(to.transform).toBe('translate(60px, 0px)');
    expect(to.width).toBe('120px');
  });

  it('a rebuilt group has its slider in the same task, before any paint (no frame without it)', async () => {
    const box = host(tabsHtml('A'));
    await frames();
    box.innerHTML = tabsHtml('C');
    await Promise.resolve(); // only the mutation callback ran, no frame yet
    const slider = box.querySelector('.tabs > .tab-slider');
    expect(slider).not.toBeNull();
    expect(slider.getAnimations()).toHaveLength(1);
  });

  it('only the slider replaced (the buttons rebuilt in the same group) glides too', async () => {
    const box = host(tabsHtml('A'));
    await frames();
    const group = box.querySelector('.tabs');
    group.innerHTML = [...group.querySelectorAll('button')].map(button => `<button type="button" role="tab" class="${button.textContent === 'C' ? 'on' : ''}" aria-selected="${button.textContent === 'C'}" style="width:${button.textContent === 'Breit' ? 120 : 60}px;height:20px">${button.textContent}</button>`).join('');
    await frames();
    expect(group.querySelector('.tab-slider').getAnimations()).toHaveLength(1);
  });

  it('a rebuild without a change does not animate, and an old memory (a later visit) does not either', async () => {
    const box = host(tabsHtml('A'));
    await frames();
    box.innerHTML = tabsHtml('A');
    await frames();
    expect(box.querySelector('.tab-slider').getAnimations()).toHaveLength(0);
    box.innerHTML = '';
    await new Promise(resolve => setTimeout(resolve, 650)); // longer than the memory
    box.innerHTML = tabsHtml('C');
    await frames();
    expect(box.querySelector('.tab-slider').getAnimations()).toHaveLength(0);
  });

  it('two rebuilds in a row (state flips twice before the next frame) still glide from the first place', async () => {
    const box = host(tabsHtml('A'));
    await frames();
    box.innerHTML = tabsHtml('Breit');
    box.innerHTML = tabsHtml('C');
    await frames();
    const slider = box.querySelector('.tab-slider');
    expect(slider.getAnimations()).toHaveLength(1);
    expect(slider.getAnimations()[0].effect.getKeyframes()[0].transform).toContain('translate(0px, 0px)');
  });

  it('a switch flipped in place and replaced a moment later carries its running move on (no jump to the end)', async () => {
    const toggle = on => `<span><button type="button" class="toggle ${on ? 'on' : ''}" role="switch" aria-checked="${on}" data-toggle="flip"></button></span>`;
    const box = host(toggle(false));
    await frames();
    const button = box.querySelector('.toggle');
    button.classList.add('on'); button.setAttribute('aria-checked', 'true'); // the transition starts
    const started = performance.now();
    await new Promise(resolve => setTimeout(resolve, 60));
    box.innerHTML = toggle(true); // the screen is rebuilt with the final state
    await Promise.resolve();
    const rebuilt = box.querySelector('.toggle');
    expect(rebuilt.dataset.glide).toBe('on');
    const skipped = parseFloat(rebuilt.style.getPropertyValue('--glide-elapsed'));
    const ran = performance.now() - started; // 60 ms plus whatever a busy machine added
    expect(skipped).toBeLessThanOrEqual(-50); // about the 60 ms that already ran
    expect(skipped).toBeGreaterThan(-(ran + 50));
  });

  it('a rebuilt switch plays its knob (data-glide) and the track; unchanged or reduced motion: nothing', async () => {
    const toggle = on => `<span><button type="button" class="toggle ${on ? 'on' : ''}" role="switch" aria-checked="${on}" data-toggle="sound"></button></span>`;
    const box = host(toggle(false));
    await frames();
    const microtask = () => Promise.resolve();
    box.innerHTML = toggle(true);
    await microtask();
    expect(box.querySelector('.toggle').dataset.glide).toBe('on'); // set in the same microtask, before the first paint
    box.innerHTML = toggle(true); // rebuilt again before it finished: it goes on from the state it started from (off), not from the start
    await microtask();
    const again = box.querySelector('.toggle');
    expect(again.dataset.glide).toBe('on');
    expect(again.style.getPropertyValue('--glide-elapsed')).toMatch(/^-\d+ms$/);
    await vi.waitFor(() => expect(again.dataset.glide).toBeUndefined(), { timeout: 5000 }); // the move is over and the marker gone
    box.innerHTML = toggle(true); // the same state again: nothing moves
    await microtask();
    expect(box.querySelector('.toggle').dataset.glide).toBeUndefined();
    document.documentElement.dataset.motion = 'reduce';
    try {
      box.innerHTML = toggle(true);
      await Promise.resolve();
      expect(box.querySelector('.toggle').dataset.glide).toBeUndefined();
    } finally { delete document.documentElement.dataset.motion; }
  });
});
