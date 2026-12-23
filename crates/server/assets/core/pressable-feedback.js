// HeroUI Pressable Feedback (ADR 19): press layers for ANY pressable (a .button, a card, a row).
//   Highlight          opacity overlay on hover / press (CSS only, core/heroui.css)
//   Ripple             M3 radial ripple from the press point (centre for keyboard presses)
//   HoldConfirm        hold to reveal an overlay; confirms after `duration` ms (onComplete)
//   ProgressFeedback   one press starts a reveal; completes after `duration` ms, then resets
// Two ways in, same markup and behaviour:
//   1. Elements: createPressableFeedback({...}) builds a button with layers, or addRipple(el),
//      addHoldConfirm(el, {...}), addProgressFeedback(el, {...}), addHighlight(el) on an existing one.
//   2. Template strings: rippleHtml(), holdConfirmHtml({...}), progressFeedbackHtml({...}),
//      highlightHtml() inside the markup, then ONE bindPressableFeedback(root) for everything below
//      root. Completion is also announced as DOM events on the host (bubbling):
//      'holdconfirm', 'progresscomplete', 'progressreset'.
// Hosts get React Aria data attributes through pressStates() (core/popover.js) when built here.
import { pressStates } from './popover.js';
import { esc, reducedMotion } from './ui.js';

const RIPPLE = 'pressable-feedback__ripple', HOLD = 'pressable-feedback__hold-confirm', PROGRESS = 'pressable-feedback__progress-feedback';
const SWEEPS = ['right', 'left', 'down', 'up'];
// M3 ripple geometry (Material Web): start at 20 % of the long side, grow past the far corner plus a soft edge.
const INITIAL_ORIGIN_SCALE = 0.2, PADDING = 10, SOFT_EDGE_MINIMUM_SIZE = 75, SOFT_EDGE_CONTAINER_RATIO = 0.35;
const STANDARD_EASE = 'cubic-bezier(0.2, 0, 0, 1)';

const reduced = el => reducedMotion() || !!el.closest('[data-reduce-motion="true"]');
const disabled = host => host.disabled || host.getAttribute('aria-disabled') === 'true' || host.dataset.disabled === 'true';
const ms = (value, fallback) => (Number.isFinite(+value) && value !== '' && value != null ? +value : fallback);
const layerOf = (host, cls) => [...host.children].find(child => child.classList.contains(cls)) || null;
const sweepOf = value => (SWEEPS.includes(value) ? value : 'right');
const attr = (name, value) => (value == null ? '' : ` ${name}="${esc(value)}"`);

// ------------------------------------------------------------------ markup

/** The highlight overlay (styled in core/heroui.css). */
export const highlightHtml = () => '<span class="pressable-feedback__highlight" data-slot="pressable-feedback-highlight" aria-hidden="true"></span>';

/** The ripple layer. Options: duration (150), hoverOpacity (.08), pressedOpacity (.12), minimumPressDuration (225), disabled. */
export function rippleHtml({ duration, hoverOpacity, pressedOpacity, minimumPressDuration, disabled: off = false } = {}) {
  const style = [hoverOpacity != null && `--pressable-feedback-ripple-hover-opacity:${+hoverOpacity}`, pressedOpacity != null && `--pressable-feedback-ripple-pressed-opacity:${+pressedOpacity}`].filter(Boolean).join(';');
  return `<span class="${RIPPLE}" data-slot="pressable-feedback-ripple" aria-hidden="true"${off ? ' aria-disabled="true"' : ''}${attr('data-duration', duration)}${attr('data-minimum-press-duration', minimumPressDuration)}${style ? ` style="${style}"` : ''}><span class="pressable-feedback__ripple-surface"></span></span>`;
}

function overlayHtml(cls, slot, { duration, releaseDuration, sweep, content = '', className = '', style = '', disabled: off = false, extra = '' }) {
  const vars = [duration != null && `--${cls.replace('__', '-')}-duration:${+duration}ms`, releaseDuration != null && `--${cls.replace('__', '-')}-release-duration:${+releaseDuration}ms`, style].filter(Boolean).join(';');
  return `<span class="${cls}${className ? ` ${esc(className)}` : ''}" data-slot="${slot}" aria-hidden="true" data-sweep="${sweepOf(sweep)}"${off ? ' data-disabled="true"' : ''}${attr('data-duration', duration)}${extra}${vars ? ` style="${esc(vars)}"` : ''}>${content}</span>`;
}

/**
 * The hold-to-confirm overlay. `content` is trusted markup shown during the reveal (escape text with esc()).
 * Options: duration (2000), releaseDuration (200), sweep ('right'), resetOnComplete (true), disabled,
 * content, className, style (e.g. 'background-color:var(--danger);color:var(--danger-foreground)').
 */
export const holdConfirmHtml = (options = {}) => overlayHtml(HOLD, 'pressable-feedback-hold-confirm', { ...options, extra: options.resetOnComplete === false ? ' data-reset-on-complete="false"' : '' });

/**
 * The click-to-progress overlay. Options: duration (2000), releaseDuration (300), sweep ('right'),
 * autoReset (true), resetDelay (1500), disabled, content, className, style.
 */
export const progressFeedbackHtml = (options = {}) => overlayHtml(PROGRESS, 'pressable-feedback-progress-feedback', {
  ...options, extra: `${options.autoReset === false ? ' data-auto-reset="false"' : ''}${attr('data-reset-delay', options.resetDelay)}`,
});

// ------------------------------------------------------------------ ripple behaviour

function rippleSize(host) {
  const { width, height } = host.getBoundingClientRect();
  const maxDim = Math.max(width, height);
  const softEdge = Math.max(SOFT_EDGE_CONTAINER_RATIO * maxDim, SOFT_EDGE_MINIMUM_SIZE);
  const initial = Math.max(1, Math.floor(maxDim * INITIAL_ORIGIN_SCALE));
  return { width, height, initial, scale: (Math.hypot(width, height) + PADDING + softEdge) / initial };
}

function rippleDown(layer, event) {
  const surface = layer.firstElementChild;
  if (!surface || layer.getAttribute('aria-disabled') === 'true') return;
  const rect = layer.getBoundingClientRect();
  const { width, height, initial, scale } = rippleSize(layer);
  const centred = !event || event.clientX == null || (event.clientX === 0 && event.clientY === 0 && event.detail === 0);
  const x = centred ? width / 2 : event.clientX - rect.left, y = centred ? height / 2 : event.clientY - rect.top;
  const start = `${x - initial / 2}px, ${y - initial / 2}px`, end = `${width / 2 - initial / 2}px, ${height / 2 - initial / 2}px`;
  const state = ripples.get(layer) || {};
  state.growth?.cancel?.();
  surface.classList.add('--press');
  state.pressed = true;
  state.pressedAt = performance.now();
  state.growth = surface.animate?.({
    top: [0, 0], left: [0, 0], height: [`${initial}px`, `${initial}px`], width: [`${initial}px`, `${initial}px`],
    transform: [`translate(${start}) scale(1)`, `translate(${end}) scale(${scale})`],
  }, { pseudoElement: '::after', duration: reduced(layer) ? 0 : ms(layer.dataset.duration, 150), easing: STANDARD_EASE, fill: 'forwards' });
  ripples.set(layer, state);
}

function rippleUp(layer) {
  const state = ripples.get(layer);
  if (!state?.pressed) return;
  const wait = Math.max(0, ms(layer.dataset.minimumPressDuration, 225) - (performance.now() - state.pressedAt));
  state.pressed = false;
  clearTimeout(state.release);
  state.release = setTimeout(() => layer.firstElementChild?.classList.remove('--press'), reduced(layer) ? 0 : wait);
}
const ripples = new WeakMap();

// ------------------------------------------------------------------ hold confirm and progress behaviour

const timers = new WeakMap();
const clear = layer => { for (const id of timers.get(layer) || []) clearTimeout(id); timers.delete(layer); };
const later = (layer, fn, delay) => { const list = timers.get(layer) || []; list.push(setTimeout(fn, delay)); timers.set(layer, list); };
const fire = (host, type) => host.dispatchEvent(new CustomEvent(type, { bubbles: true }));

function holdStart(host, layer) {
  if (layer.dataset.disabled === 'true' || layer.dataset.holding === 'true' || layer.dataset.complete === 'true') return;
  clear(layer);
  layer.dataset.holding = 'true';
  later(layer, () => {
    layer.dataset.complete = 'true';
    fire(host, 'holdconfirm');
  }, ms(layer.dataset.duration, 2000));
}

function holdEnd(layer) {
  if (layer.dataset.holding !== 'true') return;
  if (layer.dataset.complete === 'true' && layer.dataset.resetOnComplete === 'false') return; // stays revealed until reset()
  clear(layer);
  delete layer.dataset.holding;
  delete layer.dataset.complete;
}

function progressStart(host, layer) {
  if (layer.dataset.disabled === 'true' || layer.dataset.progressing === 'true' || layer.dataset.complete === 'true') return;
  layer.dataset.progressing = 'true';
  later(layer, () => {
    layer.dataset.complete = 'true';
    fire(host, 'progresscomplete');
    if (layer.dataset.autoReset !== 'false') later(layer, () => resetLayer(host, layer), ms(layer.dataset.resetDelay, 1500));
  }, ms(layer.dataset.duration, 2000));
}

function resetLayer(host, layer) {
  clear(layer);
  const was = layer.dataset.complete === 'true' || layer.dataset.progressing === 'true' || layer.dataset.holding === 'true';
  delete layer.dataset.holding; delete layer.dataset.progressing; delete layer.dataset.complete;
  if (was && layer.classList.contains(PROGRESS)) fire(host, 'progressreset');
}

/** Puts every hold-confirm / progress layer of `host` back to idle (for resetOnComplete: false / autoReset: false). */
export function resetPressableFeedback(host) {
  for (const layer of [layerOf(host, HOLD), layerOf(host, PROGRESS)]) if (layer) resetLayer(host, layer);
}

// ------------------------------------------------------------------ one delegated binding

/** The nearest host at or above `target` (inside `root`) that carries a direct `cls` layer: [host, layer]. */
function hostWith(target, root, cls) {
  for (let el = target instanceof Element ? target : target?.parentElement; el; el = el.parentElement) {
    const layer = layerOf(el, cls);
    if (layer) return [el, layer];
    if (el === root) break;
  }
  return [null, null];
}

const ACTIVATE = new Set([' ', 'Enter']);

/**
 * Drives every ripple, hold-confirm and progress layer under `root` (root itself included) with one set
 * of listeners. Safe to call on markup that is re-rendered later. Returns a cleanup.
 */
export function bindPressableFeedback(root = document) {
  const handlers = {
    pointerdown(event) {
      if (event.button !== 0) return;
      const [rippleHost, ripple] = hostWith(event.target, root, RIPPLE);
      if (ripple && !disabled(rippleHost)) rippleDown(ripple, event);
      const [holdHost, hold] = hostWith(event.target, root, HOLD);
      if (hold && !disabled(holdHost)) {
        try { holdHost.setPointerCapture(event.pointerId); } catch { /* synthetic or already released pointer */ }
        holdStart(holdHost, hold);
      }
    },
    pointerup(event) { release(event.target); },
    pointercancel(event) { release(event.target); },
    lostpointercapture(event) { release(event.target); },
    pointerover(event) {
      if (event.pointerType !== 'mouse') return;
      const [host, ripple] = hostWith(event.target, root, RIPPLE);
      if (ripple && !disabled(host)) ripple.firstElementChild?.classList.add('--hover');
    },
    pointerout(event) {
      const [host, ripple] = hostWith(event.target, root, RIPPLE);
      if (ripple && !host.contains(event.relatedTarget)) { ripple.firstElementChild?.classList.remove('--hover'); rippleUp(ripple); }
    },
    keydown(event) {
      if (!ACTIVATE.has(event.key) || event.repeat) return;
      const host = event.target;
      const ripple = layerOf(host, RIPPLE), hold = layerOf(host, HOLD);
      if (disabled(host)) return;
      if (ripple) rippleDown(ripple, null);
      if (hold) { if (event.key === ' ') event.preventDefault(); holdStart(host, hold); }
    },
    keyup(event) {
      if (!ACTIVATE.has(event.key)) return;
      const host = event.target;
      const ripple = layerOf(host, RIPPLE), hold = layerOf(host, HOLD);
      if (ripple) rippleUp(ripple);
      if (hold) holdEnd(hold);
    },
    click(event) {
      const [host, layer] = hostWith(event.target, root, PROGRESS);
      if (layer && !disabled(host)) progressStart(host, layer);
    },
    focusout(event) {
      const hold = event.target instanceof Element ? layerOf(event.target, HOLD) : null;
      if (hold) holdEnd(hold);
    },
  };
  function release(target) {
    const [, ripple] = hostWith(target, root, RIPPLE);
    if (ripple) rippleUp(ripple);
    const [, hold] = hostWith(target, root, HOLD);
    if (hold) holdEnd(hold);
  }
  for (const [type, fn] of Object.entries(handlers)) root.addEventListener(type, fn);
  return () => { for (const [type, fn] of Object.entries(handlers)) root.removeEventListener(type, fn); };
}

// ------------------------------------------------------------------ element helpers

const fromHtml = markup => { const t = document.createElement('template'); t.innerHTML = markup; return t.content.firstElementChild; };

function attach(host, layer, { onComplete, onReset } = {}) {
  // Layers are absolutely placed and inherit the radius; the host only has to be a containing block.
  if (getComputedStyle(host).position === 'static') host.style.position = 'relative';
  host.append(layer);
  const unbind = bindPressableFeedback(host);
  const listeners = [];
  const on = (type, fn) => { if (!fn) return; const handler = event => { if (event.target === host) fn(event); }; host.addEventListener(type, handler); listeners.push([type, handler]); };
  if (layer.classList.contains(HOLD)) on('holdconfirm', onComplete);
  if (layer.classList.contains(PROGRESS)) { on('progresscomplete', onComplete); on('progressreset', onReset); }
  return {
    el: layer,
    reset: () => resetLayer(host, layer),
    destroy() { unbind(); for (const [type, fn] of listeners) host.removeEventListener(type, fn); clear(layer); layer.remove(); },
  };
}

/** Adds the highlight overlay to `host`. Returns { el, destroy }. */
export const addHighlight = host => { const el = fromHtml(highlightHtml()); host.prepend(el); return { el, destroy: () => el.remove() }; };
/** Adds a ripple to `host` (options as rippleHtml). Returns { el, destroy }. */
export const addRipple = (host, options = {}) => attach(host, fromHtml(rippleHtml(options)));
/** Adds a hold-confirm overlay (options as holdConfirmHtml, plus onComplete). Returns { el, reset, destroy }. */
export const addHoldConfirm = (host, options = {}) => attach(host, fromHtml(holdConfirmHtml(options)), options);
/** Adds a progress overlay (options as progressFeedbackHtml, plus onComplete, onReset). Returns { el, reset, destroy }. */
export const addProgressFeedback = (host, options = {}) => attach(host, fromHtml(progressFeedbackHtml(options)), options);

/**
 * A pressable with feedback layers. Options:
 *   tag ('button'), className (e.g. 'button button--secondary'; .pressable-feedback is added),
 *   content (trusted markup) or label (text), ariaLabel, disabled,
 *   highlight (bool), ripple (bool | rippleHtml options), holdConfirm / progressFeedback (option objects),
 *   onPress(event), onHoldComplete(), onProgressComplete(), onProgressReset().
 * Returns { el, setDisabled(bool), reset(), destroy() }.
 */
export function createPressableFeedback(options = {}) {
  const { tag = 'button', className = '', content, label = '', ariaLabel, disabled: off = false, highlight = false, ripple = false, holdConfirm, progressFeedback, onPress } = options;
  const el = document.createElement(tag);
  el.className = `pressable-feedback ${className}`.trim();
  el.dataset.slot = 'pressable-feedback';
  if (tag === 'button') el.type = 'button';
  else { el.tabIndex = 0; el.setAttribute('role', 'button'); }
  if (ariaLabel) el.setAttribute('aria-label', ariaLabel);
  el.innerHTML = [
    highlight ? highlightHtml() : '',
    ripple ? rippleHtml(ripple === true ? {} : ripple) : '',
    content ?? esc(label),
    holdConfirm ? holdConfirmHtml(holdConfirm) : '',
    progressFeedback ? progressFeedbackHtml(progressFeedback) : '',
  ].join('');
  const setDisabled = value => {
    if (tag === 'button') el.disabled = !!value; else el.setAttribute('aria-disabled', String(!!value));
    if (value) el.dataset.disabled = 'true'; else delete el.dataset.disabled;
  };
  setDisabled(off);
  const cleanups = [bindPressableFeedback(el), pressStates(el)];
  const listen = (type, fn) => { if (!fn) return; el.addEventListener(type, fn); cleanups.push(() => el.removeEventListener(type, fn)); };
  listen('click', onPress);
  if (tag !== 'button') listen('keydown', event => { if (event.key === 'Enter' && !disabled(el)) el.click(); });
  if (tag !== 'button') listen('keyup', event => { if (event.key === ' ' && !disabled(el)) el.click(); });
  listen('holdconfirm', options.onHoldComplete || holdConfirm?.onComplete);
  listen('progresscomplete', options.onProgressComplete || progressFeedback?.onComplete);
  listen('progressreset', options.onProgressReset || progressFeedback?.onReset);
  return {
    el, setDisabled,
    reset: () => resetPressableFeedback(el),
    destroy() { for (const fn of cleanups) fn(); for (const layer of el.children) clear(layer); },
  };
}
