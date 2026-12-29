// ONE gliding slider for every segmented control, tab bar and pill group: it sits under the chosen button and glides
// to the next one. Groups are found by selector, also when they appear later or are rebuilt. The glide animates translate
// together with width and height on this one small absolutely positioned element: never scale, which would squash the
// rounded ends of the pill. Only the slider is laid out again, nothing around it.
// Also keeps arrow-key navigation honest for tablists: only the chosen tab is in the Tab order (roving tabindex).
//
// Screens are often rebuilt with innerHTML (a new element replaces the old one), and a CSS transition cannot run on an element
// that is new. So this file remembers every moving part (slider position, switch state) under a key that is the same before and
// after a rebuild, and plays the move from the remembered place on the new element: sliders by FLIP, switch knobs by a CSS
// animation (`data-glide`, core/orbitbot.css). Without a rebuild the normal transition runs; with reduced motion nothing moves.
import { ms, curve, reducedMotion } from './ui.js';

const SELECTOR = '.tabs, .filter, .oo-tab, .oo-filter, .cm-tabs, .ob-fonts:not(.segment), .st-avatar-choice:has(> .st-font), [role="tablist"]:not(.segment, .approval-card__steps)'; // segments and the card's step dots draw their own pill
const CHOSEN = ['button.on', 'button[aria-selected="true"]', 'button[aria-pressed="true"]', 'button[aria-checked="true"]'].map(part => `:scope > ${part}`).join(', ');
const REMEMBER_MS = 500; // a rebuild replaces the element in the same moment; an older memory belongs to another visit
const GLIDE_MS = 240; // short and crisp, like a native segmented control

// ---------------------------------------------------------------- keys that survive a rebuild

/** A key for an element that is the same before and after its screen is rebuilt: ids and data attributes up the tree, else the child index. */
export function controlKey(element) {
  const parts = [];
  for (let node = element, depth = 0; node && node !== document.body && depth < 10; node = node.parentElement, depth++) {
    const tag = node.tagName.toLowerCase();
    if (node.id) { parts.push(`${tag}#${node.id}`); break; }
    const data = [...node.attributes].filter(attribute => attribute.name.startsWith('data-')
      && !['data-glide', 'data-last', 'data-ready', 'data-selected', 'data-disabled', 'data-hovered', 'data-pressed', 'data-focus-visible'].includes(attribute.name))
      .map(attribute => `${attribute.name}=${attribute.value}`).join(',');
    const index = node.parentElement ? [...node.parentElement.children].indexOf(node) : 0;
    parts.push(data ? `${tag}[${data}]` : `${tag}:${index}`);
  }
  return parts.join('<');
}

/** A segmented control is also told apart by its labels (digits left out), so two different groups never swap places. */
const groupKey = group => `${controlKey(group)}|${[...group.children].filter(child => child.tagName === 'BUTTON').map(button => button.textContent.replace(/\d+/g, '').trim()).join('/')}`;

const sliderMemory = new Map(); // group key -> { plan, at }
const segmentMemory = new Map(); // segment key -> { rect, at }
const switchMemory = new Map(); // switch key -> { on, at }

const fresh = entry => entry && performance.now() - entry.at < REMEMBER_MS;

// ---------------------------------------------------------------- the slider

/** Reads where the slider belongs (no writes), so several groups can be measured before any is changed. */
function measure(group) {
  const slider = group.querySelector(':scope > .tab-slider');
  if (!slider) return null;
  const on = group.querySelector(CHOSEN);
  if (!on?.offsetWidth) return { slider, hidden: true };
  return { slider, width: on.offsetWidth, height: on.offsetHeight, x: on.offsetLeft, y: on.offsetTop };
}

/** The slider's box as it looks right now (also in the middle of a glide), from its computed style. */
function visibleBox(slider) {
  const style = getComputedStyle(slider);
  const matrix = new DOMMatrixReadOnly(style.transform);
  return { x: matrix.e, y: matrix.f, width: parseFloat(style.width), height: parseFloat(style.height) };
}

const same = (from, plan) => ['x', 'y', 'width', 'height'].every(side => Math.abs(from[side] - plan[side]) < .5);

function apply(plan, instant, remembered) {
  if (!plan) return;
  const { slider } = plan;
  if (plan.hidden) { slider.style.opacity = '0'; return; }
  const key = `${plan.width}|${plan.height}|${plan.x}|${plan.y}`;
  if (slider.dataset.last !== key) { // unchanged: no write, no style recalculation
    const glide = !reducedMotion() && (remembered || (!instant && slider.dataset.ready && slider.style.opacity !== '0'));
    const from = !glide ? null : remembered ? remembered.plan : visibleBox(slider); // mid-glide: from where it is now
    slider.getAnimations().forEach(animation => animation.cancel());
    slider.style.width = `${plan.width}px`;
    slider.style.height = `${plan.height}px`;
    slider.style.transform = `translate(${plan.x}px, ${plan.y}px)`;
    slider.dataset.last = key;
    slider._plan = { x: plan.x, y: plan.y, width: plan.width, height: plan.height };
    if (from && !same(from, plan)) {
      // The slider already has its final size and place; play it from where it was (place and size, no scale).
      const elapsed = remembered?.elapsed || 0; // a glide that was cut off by a second rebuild goes on where it was
      slider._glide = { from: { x: from.x, y: from.y, width: from.width, height: from.height }, at: performance.now() - elapsed };
      const box = ({ x, y, width, height }) => ({ transform: `translate(${x}px, ${y}px)`, width: `${width}px`, height: `${height}px` });
      const animation = slider.animate([box(from), box(plan)], { duration: ms(GLIDE_MS), easing: curve('orbit-ease-out') });
      if (elapsed) animation.currentTime = elapsed;
    }
  }
  slider.style.opacity = '1';
  slider.dataset.ready = '1';
}

const place = (group, instant, remembered) => apply(measure(group), instant, remembered);

const sizes = new ResizeObserver(entries => entries.forEach(entry => place(entry.target, true)));
const observed = new Set(); // groups under observation; dropped again once they are removed from the page

function enhance(group) {
  const slider = document.createElement('span');
  slider.className = 'tab-slider';
  slider.setAttribute('aria-hidden', 'true');
  group.prepend(slider);
  group.classList.add('has-slider');
  sizes.observe(group);
  observed.add(group);
  const key = groupKey(group);
  const memory = sliderMemory.get(key);
  sliderMemory.delete(key);
  group._key = key;
  place(group, true, fresh(memory) ? memory : null);
}

/** Roving tabindex: the chosen tab, radio or pill is the one stop in the Tab order, arrow keys (ui.js) move between them. */
function rove(group) {
  const items = [...group.querySelectorAll('[role="tab"], [role="radio"], :scope > button')].filter(item => item.closest('[role="tablist"], [role="radiogroup"], .tabs, .filter, .oo-filter') === group);
  const chosen = items.find(item => item.matches('.on, [aria-selected="true"], [aria-checked="true"], [aria-pressed="true"]')) || items[0];
  items.forEach(item => { const index = item === chosen ? '0' : '-1'; if (item.getAttribute('tabindex') !== index) item.setAttribute('tabindex', index); });
}

let frame = 0;
function scan() {
  frame = 0;
  for (const group of observed) if (!group.isConnected) { sizes.unobserve(group); observed.delete(group); }
  // First every existing slider is measured, then all are written: no layout read between two writes.
  const ready = [];
  document.querySelectorAll('[role="radiogroup"]').forEach(rove);
  document.querySelectorAll(SELECTOR).forEach(group => {
    rove(group);
    if (!group.matches('.has-slider') || !group.querySelector(':scope > .tab-slider')) enhance(group);
    else { group._key = groupKey(group); ready.push([measure(group), false]); }
  });
  ready.forEach(([plan, instant]) => apply(plan, instant));
  document.querySelectorAll('.segment').forEach(seg => {
    seg._key ??= groupKey(seg);
    const ind = seg.querySelector('.segment__indicator');
    if (ind?.offsetWidth) seg._rect = ind.getBoundingClientRect();
    rove(seg);
  });
  document.querySelectorAll('.toggle, .switch').forEach(toggle => { toggle._key ??= controlKey(toggle); toggle._on ??= isOn(toggle); });
}
const schedule = () => { if (!frame) frame = requestAnimationFrame(scan); };

// ---------------------------------------------------------------- switches

const isOn = toggle => {
  if (toggle.matches('.switch')) return toggle.dataset.selected === 'true' || !!toggle.querySelector('input[role="switch"]')?.checked;
  return toggle.getAttribute('aria-checked') === 'true' || (!toggle.hasAttribute('aria-checked') && toggle.classList.contains('on'));
};
const switches = node => node.nodeType !== 1 ? [] : [...(node.matches('.toggle, .switch') ? [node] : []), ...node.querySelectorAll('.toggle, .switch')];
const segments = node => node.nodeType !== 1 ? [] : [...(node.matches('.segment') ? [node] : []), ...node.querySelectorAll('.segment')];

/** A switch that was removed leaves its state behind; the new one (same key) in the same moment plays the knob from there. */
function rememberSwitch(toggle) {
  if (!toggle._key) return;
  const now = performance.now();
  // One that has not finished its move keeps the state it started from and how far it got: a second rebuild right after the
  // first, or a switch that was flipped in place (its CSS transition runs) and is replaced a moment later.
  const gliding = toggle.dataset.glide && toggle._glideAt !== undefined;
  const flipping = !gliding && toggle._changedAt !== undefined && now - toggle._changedAt < ms(300);
  const on = gliding ? toggle.dataset.glide === 'off' : flipping ? !isOn(toggle) : isOn(toggle);
  switchMemory.set(toggle._key, { on, at: now, since: gliding ? toggle._glideAt : flipping ? toggle._changedAt : undefined });
}
/** A switch flipped in place: note when, so a rebuild right after can carry the move on. */
function noteSwitchChange(toggle, now) {
  const on = isOn(toggle);
  if (toggle._on !== undefined && toggle._on !== on) toggle._changedAt = now;
  toggle._on = on;
}
function glideSwitch(toggle) {
  toggle._key = controlKey(toggle);
  toggle._on = isOn(toggle);
  const memory = switchMemory.get(toggle._key);
  if (!fresh(memory) || reducedMotion()) return;
  switchMemory.delete(toggle._key);
  const on = isOn(toggle);
  toggle._on = on;
  if (memory.on === on) return;
  const total = ms(500); // the longest of the knob and the track move, with a little to spare
  const elapsed = memory.since === undefined ? 0 : performance.now() - memory.since;
  toggle._glideAt = performance.now() - elapsed;
  // A move that was already running goes on where it was, also when the rebuild came within the same millisecond.
  if (memory.since !== undefined) toggle.style.setProperty('--glide-elapsed', `-${Math.round(elapsed)}ms`);
  toggle.dataset.glide = on ? 'on' : 'off';
  setTimeout(() => { delete toggle.dataset.glide; delete toggle._glideAt; toggle.style.removeProperty('--glide-elapsed'); }, Math.max(0, total - elapsed));
}

/** Where a removed slider was: its place, or, when it was still gliding, the place it started from and how far it got. */
const placeOf = (slider, now) => {
  if (!slider) return null;
  if (slider._glide && now - slider._glide.at < ms(GLIDE_MS)) return { plan: slider._glide.from, elapsed: now - slider._glide.at };
  return slider._plan ? { plan: slider._plan, elapsed: 0 } : null;
};

const sameBox = (a, b) => ['left', 'top', 'width', 'height'].every(side => Math.abs(a[side] - b[side]) < .5);

/** Plays a segment indicator's glide from `from` to `to` (viewport boxes), `started` at that time, and remembers it for a rebuild. */
function playGlide(seg, ind, from, to, started) {
  const duration = ms(GLIDE_MS), elapsed = performance.now() - started;
  if (elapsed >= duration || sameBox(from, to)) return;
  const animation = ind.animate([
    { translate: `${from.left - to.left}px ${from.top - to.top}px`, width: `${from.width}px`, height: `${from.height}px` },
    { translate: '0px 0px', width: `${to.width}px`, height: `${to.height}px` },
  ], { duration, easing: curve('ease-out-fluid') });
  animation.currentTime = elapsed;
  seg._glide = { from, to, started };
  seg._glideAnimation = animation;
}

/** Where a segment's indicator is drawn right now in the middle of its glide (scan() only saw where it started). */
function glidingRect(seg) {
  const { _glide: glide, _glideAnimation: animation } = seg;
  const progress = glide && animation?.playState === 'running' ? animation.effect?.getComputedTiming().progress : null;
  if (progress == null) return null;
  const mix = side => glide.from[side] + (glide.to[side] - glide.from[side]) * progress;
  return { left: mix('left'), top: mix('top'), width: mix('width'), height: mix('height') };
}

function glideSegment(seg) {
  const key = groupKey(seg);
  seg._key = key;
  rove(seg);
  const ind = seg.querySelector('.segment__indicator');
  const to = ind?.getBoundingClientRect();
  if (to?.width) seg._rect = to;
  const memory = segmentMemory.get(key);
  segmentMemory.delete(key);
  if (!fresh(memory) || reducedMotion() || seg.closest('[data-reduce-motion="true"]')) return;
  if (!to?.width || !memory.rect?.width) return;
  // A glide that is still running (the click started it, or a settings response and its live event rebuilt the
  // control before its first frame) goes on where it is; a new target glides from where the indicator is now.
  const glide = memory.glide;
  const sameTarget = glide && sameBox(to, glide.to);
  playGlide(seg, ind, sameTarget ? glide.from : memory.rect, to, sameTarget ? glide.started : performance.now());
}

/**
 * A segment that its screen draws as markup and rebuilds once the server has saved the choice (Settings) is not
 * hydrated by core/segment.js. A click on it moves the indicator at once, before the answer, so the pill glides on the
 * click and not a round trip later. The rebuild then carries the same glide on (glideSegment); a refused save
 * rebuilds the old choice, and the indicator glides back from where it is.
 */
function onSegmentClick(event) {
  const item = event.target.closest?.('.segment__item');
  const seg = item?.parentElement;
  if (!seg?.matches('.segment') || seg._hydrated || item.disabled || item.dataset.disabled === 'true' || item.dataset.selected === 'true') return;
  const ind = seg.querySelector(':scope > .segment__item > .segment__indicator');
  if (!ind) return;
  const from = ind.getBoundingClientRect(); // also in the middle of a glide: from where it is drawn now
  ind.getAnimations().forEach(animation => animation.cancel());
  const checked = seg.getAttribute('role') === 'tablist' ? 'aria-selected' : 'aria-checked';
  for (const button of seg.querySelectorAll(':scope > .segment__item')) {
    const on = button === item;
    button.setAttribute(checked, String(on));
    if (on) button.dataset.selected = 'true'; else button.removeAttribute('data-selected');
  }
  item.append(ind);
  const to = ind.getBoundingClientRect();
  seg._rect = to;
  seg._key ??= groupKey(seg);
  delete seg._glide;
  delete seg._glideAnimation;
  if (!from.width || reducedMotion() || seg.closest('[data-reduce-motion="true"]')) return;
  playGlide(seg, ind, from, to, performance.now());
}

/** Runs in the same microtask as the rebuild, before the next paint: first what was removed, then what appeared. */
function onMutations(all) {
  // The figure of a working Orbi changes with every frame and holds no control: it must not have the page looked through 60 times a second.
  const records = all.filter(record => !record.target.closest?.('.orbi'));
  if (!records.length) return;
  const now = performance.now();
  for (const record of records) {
    if (record.type === 'attributes' && record.target.matches?.('.toggle, .switch')) noteSwitchChange(record.target, now);
    for (const node of record.removedNodes) {
      if (node.nodeType !== 1) continue;
      switches(node).forEach(rememberSwitch);
      segments(node).forEach(seg => { if (seg._key && seg._rect?.width) segmentMemory.set(seg._key, { rect: glidingRect(seg) || seg._rect, glide: seg._glide, at: now }); });
      const groups = [...(node.matches?.('.has-slider') ? [node] : []), ...node.querySelectorAll('.has-slider')];
      groups.forEach(group => { const place = placeOf(group.querySelector(':scope > .tab-slider'), now); if (place && group._key) sliderMemory.set(group._key, { ...place, at: now }); });
      // Only the slider went (the group's buttons were rebuilt in place): the group is still in the page.
      const place = node.matches?.('.tab-slider') && record.target.isConnected ? placeOf(node, now) : null;
      if (place) sliderMemory.set(groupKey(record.target), { ...place, at: now });
    }
  }
  for (const record of records) record.addedNodes.forEach(node => {
    if (node.nodeType !== 1) return;
    switches(node).forEach(glideSwitch);
    if (node.isConnected) segments(node).forEach(glideSegment);
  });
  // A group that just appeared (a rebuild) gets its slider now, before the next paint: no frame without it, no jump.
  for (const record of records) record.addedNodes.forEach(node => {
    if (node.nodeType !== 1 || !node.isConnected) return;
    [...(node.matches(SELECTOR) ? [node] : []), ...node.querySelectorAll(SELECTOR)].forEach(group => { if (!group.matches('.has-slider')) enhance(group); });
  });
  for (const [key, entry] of sliderMemory) if (!fresh(entry)) sliderMemory.delete(key);
  for (const [key, entry] of segmentMemory) if (!fresh(entry)) segmentMemory.delete(key);
  for (const [key, entry] of switchMemory) if (!fresh(entry)) switchMemory.delete(key);
  schedule();
}

document.addEventListener('click', onSegmentClick, true); // before the screen's own handler, which may rebuild the segment at once
document.addEventListener('change', event => {
  if (!event.target?.matches?.('input[role="switch"]')) return;
  const sw = event.target.closest('.switch');
  if (sw) noteSwitchChange(sw, performance.now());
});
new MutationObserver(onMutations).observe(document.documentElement, {
  subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'aria-selected', 'aria-pressed', 'aria-checked', 'data-selected', 'hidden'],
});
window.addEventListener('orbit:theme', schedule);
document.fonts?.ready.then(schedule);
schedule();
