import { afterEach, describe, expect, it, vi } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/motion.css';
import '../../../crates/server/assets/orbitbot.css';
import '../../../crates/server/assets/onboarding.css';
import '../../../crates/server/assets/chat.css';
import '../../../crates/server/assets/core/text-shimmer.css';
import macStart from '../../../apps/macos/ui/index.html?raw';
import { textShimmerHtml } from '../../../crates/server/assets/core/text-shimmer.js';
import { programStatus } from '../../../crates/server/assets/providers.js';
import * as ui from '../../../crates/server/assets/core/ui.js';

// Whatever waits for a slow server shows that it does: something that keeps moving, from the click to the answer.
const sources = Object.entries(import.meta.glob('../../../crates/server/assets/**/*.js', { query: '?raw', import: 'default', eager: true }))
  .filter(([file]) => !/orbicore|novnc/.test(file)).map(([file, text]) => [file.replace(/^.*assets\//, ''), text]);
const root = document.documentElement;
/** Animations of `el` (or its ::before/::after) that never end and take real time. */
const turning = (el, pseudo = null) => el.getAnimations({ subtree: true }).filter(({ effect }) => {
  const { iterations, duration } = effect.getComputedTiming();
  return effect.pseudoElement === pseudo && iterations === Infinity && duration > 100;
}).length;
const deferred = () => { const d = {}; d.promise = new Promise((resolve, reject) => Object.assign(d, { resolve, reject })); return d; };

afterEach(() => { document.body.innerHTML = ''; delete root.dataset.motion; root.classList.remove('ob-clear'); });

describe('confirmDialog({ run })', () => {
  it('stays open with a ring in the pressed button until the work is done, and starts it only once', async () => {
    const work = deferred(), run = vi.fn(() => work.promise);
    const answer = ui.confirmDialog({ title: 'Löschen?', confirm: 'Löschen', danger: true, run });
    const yes = document.querySelector('[data-yes]');
    yes.click(); yes.click();
    await Promise.resolve();
    expect(run).toHaveBeenCalledTimes(1);
    expect(yes.isConnected).toBe(true);
    expect(yes.getAttribute('aria-busy')).toBe('true');
    expect(turning(yes, '::after')).toBe(1);
    expect(document.querySelector('.btn[data-close]').disabled).toBe(true);
    expect(document.querySelector('.dialog').contains(document.activeElement)).toBe(true);
    work.resolve();
    expect(await answer).toBe(true);
    expect(document.querySelector('.modal.open:not([inert])')).toBeNull();
  });

  it('the X only hides it: the answer still is the one of the work', async () => {
    const work = deferred();
    const answer = ui.confirmDialog({ title: 'Löschen?', run: () => work.promise });
    document.querySelector('[data-yes]').click();
    document.querySelector('.close[data-close]').click();
    expect(document.querySelector('.modal.open:not([inert])')).toBeNull();
    let settled = false; answer.then(() => { settled = true; });
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(settled).toBe(false);
    work.resolve();
    expect(await answer).toBe(true);
  });

  it('an error of the work closes the dialog and reaches the caller; "no" never starts it', async () => {
    const failing = ui.confirmDialog({ title: 'Löschen?', run: async () => { throw new Error('nein'); } });
    document.querySelector('[data-yes]').click();
    await expect(failing).rejects.toThrow('nein');
    expect(document.querySelector('.modal.open:not([inert])')).toBeNull();
    const run = vi.fn(), no = ui.confirmDialog({ title: 'Löschen?', run });
    document.querySelector('.modal.open:not([inert]) .btn[data-close]').click();
    expect(await no).toBe(false);
    expect(run).not.toHaveBeenCalled();
  });

  // The ones without run ask about something in this window (a recording, a cart, an order of rows) or let the card show the wait.
  it('no question lets its request run after it is gone', () => {
    const without = {};
    for (const [file, text] of sources) for (const match of text.matchAll(/await (?:confirmDialog|question)\(/g)) {
      let depth = 0, end = match.index + match[0].length - 1;
      do { if (text[end] === '(') depth++; else if (text[end] === ')') depth--; end++; } while (depth && end < text.length);
      if (!/\brun\b/.test(text.slice(match.index, end))) without[file] = (without[file] || 0) + 1;
    }
    expect(without).toEqual({ 'chat.js': 3, 'core/cart-window.js': 1, 'routines.js': 1, 'settings.js': 1, 'sidebar.js': 1 });
  });
});

it('a state that is still being checked has a ring where its dot stands later', () => {
  const box = Object.assign(document.createElement('div'), { innerHTML: ui.statusText('wait', programStatus(null)) });
  expect(box.querySelectorAll('.loading-ring').length).toBe(1);
  expect(box.querySelector('.status-dot')).toBeNull();
  box.innerHTML = ui.statusText('ok', 'x');
  expect(box.querySelector('.loading-ring')).toBeNull();
});

describe('ringWhile()', () => {
  it('puts a ring in the place of a picture and brings it back, also after an error', async () => {
    document.body.innerHTML = '<button><svg></svg>Fortsetzen</button>';
    const button = document.querySelector('button'), work = deferred(), over = ui.ringWhile(button.querySelector('svg'), work.promise);
    expect(turning(button)).toBe(1);
    work.reject(new Error('nein'));
    await expect(over).rejects.toThrow('nein');
    expect(button.innerHTML).toBe('<svg></svg>Fortsetzen');
  });
});

describe('with reduced motion a wait still moves, slowly', () => {
  for (const [name, html, pseudo] of [
    ['a ring', ui.loadingRing()],
    ['a ring in the first setup', `<div class="ob">${ui.loadingRing(22)}</div>`],
    ['a progress bar', ui.loadingBar()],
    ['a progress bar in the first setup', `<div class="ob">${ui.loadingBar()}</div>`],
    ['a waiting button', '<button class="btn busy">Speichern</button>', '::after'],
    ['a waiting button in the first setup', '<div class="ob"><button class="btn busy">Weiter</button></div>', '::after'],
    ['the line of a working Orbi', `<div class="chat-live">${textShimmerHtml('Ich schaue mir Dateien an')}</div>`],
    ['a decision on its way', '<div class="approval-card" data-deciding><button class="btn" data-chosen disabled>Erlauben</button></div>', '::after'],
  ]) it(name, () => {
    root.dataset.motion = 'reduce';
    document.body.innerHTML = html;
    expect(turning(document.body, pseudo)).toBe(1);
  });

  it('the start page of the Mac app', () => {
    const reduced = macStart.slice(macStart.indexOf('@media(prefers-reduced-motion:reduce)'));
    const still = [...reduced.matchAll(/([^{}]+)\{animation:none\}/g)].map(match => match[1]).join();
    expect(still).toContain('.shake');
    expect(still).not.toContain('.bar.running');
    expect(still).not.toContain('.steps li.now');
  });
});
