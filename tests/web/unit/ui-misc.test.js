import { afterEach, describe, expect, it } from 'vitest';
import { AVATAR_COLORS, fadeOut, setBar, loadingBar, loadingRing, layoutGlide, outsideOrigin } from '../../../crates/server/assets/core/ui.js';

afterEach(() => { document.body.innerHTML = ''; delete document.documentElement.dataset.motion; });

describe('wait states', () => {
  it('loadingRing(size) is one ring element with a size class and no text', () => {
    document.body.innerHTML = loadingRing(22);
    const ring = document.querySelector('.loading-ring');
    expect(ring.classList.contains('loading-ring-22')).toBe(true);
    expect(ring.getAttribute('aria-hidden')).toBe('true');
  });

  it('loadingBar fills by transform (compositor), never by width', () => {
    document.body.innerHTML = loadingBar();
    const bar = document.querySelector('.loading-bar');
    expect(bar.classList.contains('indeterminate')).toBe(true);
    setBar(bar, 0.5);
    const fill = bar.firstElementChild;
    expect(bar.classList.contains('indeterminate')).toBe(false);
    expect(fill.style.transform).toBe('scaleX(0.5)');
    expect(fill.style.width).toBe('');
    expect(bar.getAttribute('aria-valuenow')).toBe('50');
    setBar(bar, 0);
    expect(fill.style.transform).toBe('scaleX(0.04)'); // a sliver stays visible
    setBar(bar, null);
    expect(bar.classList.contains('indeterminate')).toBe(true);
    expect(fill.style.transform).toBe('');
    expect(bar.hasAttribute('aria-valuenow')).toBe(false);
  });
});

describe('fadeOut', () => {
  it('the fading copy shows what was there: its entrances do not play again, an endless one goes on', () => {
    document.body.innerHTML = `<style>@keyframes in { from { opacity: 0; } } @keyframes on { to { rotate: 1turn; } } #part { animation: in 300ms 100ms backwards; } #ring { animation: on 1s infinite; }</style><div id="sheet"><p id="part" class="part">Text</p><i id="ring">o</i></div>`;
    document.getElementById('part').getAnimations()[0].finish();
    fadeOut(document.getElementById('sheet'));
    const copy = document.body.lastElementChild;
    expect(copy.inert).toBe(true);
    copy.querySelector('p').style.animation = 'in 300ms 100ms backwards'; // the id, and with it the rule, is gone in the copy
    const again = copy.cloneNode(true); again.removeAttribute('inert'); document.body.append(again);
    expect(getComputedStyle(again.querySelector('p')).opacity).toBe('0');
    fadeOut(again);
    expect(getComputedStyle(document.body.lastElementChild.querySelector('p')).opacity).toBe('1');
  });
});

describe('avatar palette', () => {
  it('AVATAR_COLORS carries only id and label (the pastels live in tokens.css as --avatar-*)', () => {
    expect(AVATAR_COLORS.map(([id]) => id)).toEqual(['blau', 'gruen', 'rosa', 'violett', 'sand']);
    expect(AVATAR_COLORS.every(entry => entry.length === 2)).toBe(true);
  });
});

describe('layoutGlide (D21: the window layout glides by transform, never by a layout property of the chat)', () => {
  const page = () => {
    document.body.innerHTML = `<div class="app" style="position:fixed;inset:0;display:grid;grid-template-columns:var(--sw,200px) 1fr 0">
      <aside class="side" style="margin:8px"></aside><hr class="sidebar-resize" style="position:absolute"><main class="main"><section id="chat" style="width:100px;height:40px"></section></main><aside class="right" style="width:100px"></aside></div>`;
    document.documentElement.style.setProperty('--sw', '200px');
    return { app: document.querySelector('.app'), chat: document.querySelector('#chat'), side: document.querySelector('.side'), main: document.querySelector('.main') };
  };

  it('runs the change once, then moves the chat content with `translate` and the sidebar by its own width', () => {
    const { chat, side } = page();
    const calls = [];
    const glided = layoutGlide(() => { calls.push(1); document.documentElement.style.setProperty('--sw', '100px'); });
    expect(calls).toHaveLength(1);
    expect(glided).toBe(true);
    const chatProps = chat.getAnimations().flatMap(a => Object.keys(a.effect.getKeyframes()[0])).filter(k => !['offset', 'easing', 'composite', 'computedOffset'].includes(k));
    expect(chatProps).toEqual(['translate']);
    const sideProps = side.getAnimations().flatMap(a => Object.keys(a.effect.getKeyframes()[0])).filter(k => !['offset', 'easing', 'composite', 'computedOffset'].includes(k));
    expect(sideProps).toEqual(['width']);
    expect(document.body.classList.contains('sb-anim')).toBe(true);
    expect(document.body.style.getPropertyValue('--sb-target')).toBe('84px');
    document.documentElement.style.removeProperty('--sw');
  });

  it('for a shortcut it jumps and stops a glide that is still running (⌘B: the keyboard does not wait)', () => {
    const { chat, side } = page();
    layoutGlide(() => document.documentElement.style.setProperty('--sw', '100px'));
    expect(chat.getAnimations()).toHaveLength(1);
    let glided;
    const press = () => { glided = layoutGlide(() => document.documentElement.style.setProperty('--sw', '200px')); };
    addEventListener('keydown', press, { once: true });
    dispatchEvent(new KeyboardEvent('keydown', { key: 'b', metaKey: true }));
    expect(glided).toBe(false);
    expect([...chat.getAnimations(), ...side.getAnimations()]).toHaveLength(0);
    expect(document.body.classList.contains('sb-anim')).toBe(false);
    document.documentElement.style.removeProperty('--sw');
  });

  it('with reduced motion it only runs the change', () => {
    const { chat } = page();
    document.documentElement.dataset.motion = 'reduce';
    let ran = 0;
    expect(layoutGlide(() => { ran++; document.documentElement.style.setProperty('--sw', '100px'); })).toBe(false);
    expect(ran).toBe(1);
    expect(chat.getAnimations()).toHaveLength(0);
    document.documentElement.style.removeProperty('--sw');
  });
});

describe('outsideOrigin', () => {
  it('gives no address for a loopback origin (the Mac app tunnel, a local test)', () => {
    for (const origin of ['http://127.0.0.1:53124', 'http://localhost:7420', 'http://app.localhost', 'http://[::1]:7420', 'http://127.1.2.3', 'not a url']) expect(outsideOrigin(origin)).toBeNull();
  });
  it('keeps a real domain or address', () => {
    expect(outsideOrigin('https://orbit.example')).toBe('https://orbit.example');
    expect(outsideOrigin('http://203.0.113.5:7420')).toBe('http://203.0.113.5:7420');
  });
});
