// The ONE window of a map in the chat: the large map fills it, and the page of a place (or the list of names) lies in it as a
// panel, at the left on a wide window, as a sheet from below on a narrow one. Nothing in here opens a second dialog: a tap on
// another place changes the panel, "Alle Orte" and Escape go back to the whole map.
// Motion: the window grows out of the small map in the chat and goes back into it. Map, pins, cards, panel and the photo that
// flies from its small card into the page share one clock (liveMap().go), and each of them starts from where it is right now.
// From one place to the next the map stands still: the photo of the new one flies from its card over the photo that is there, the
// text changes below it, one pin grows and the other becomes a dot with its card again.
import { curve, esc, fadeOut, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { openDialog, wholePictures } from './blocks.js';
import { flyPhoto } from './gallery.js';
import { liveBox, liveMap, STRIP, stillOf, warmMap } from './map-view.js';

const OPEN = 480, TURN = 420, CLOSE = 360, SWAP = 220;
const NARROW = '(max-width: 760px)';
const narrow = () => matchMedia(NARROW).matches;
const motion = duration => ({ duration: ms(duration), easing: curve('orbit-ease-out') });
/** The size of the window; the same numbers stand in blocks.css (.mw). */
const windowSize = () => (narrow() ? { w: innerWidth - 16, h: innerHeight - 16 } : { w: Math.min(1120, innerWidth - 48), h: Math.min(780, innerHeight - 48) });

/** Fetches the first large picture while the pointer is still on its way to the click. */
export const warmWindow = el => { const { w, h } = windowSize(); warmMap(el, w, h); };

const boxOf = el => { const r = el.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; };
const inSight = box => box.w > 0 && box.y + box.h > 60 && box.y < innerHeight - 60 && box.x + box.w > 60 && box.x < innerWidth - 60;

/**
 * Opens the window. `spec` is what mapBox() takes, `source` the small map in the chat, `page(n)` gives the page of place `n`
 * ({ label, html, wire }), `first` the place to start with, `list` the names of a map without pages (HTML),
 * `all` the words of the button back to the whole map.
 */
export function openMapWindow({ title, spec, source = null, page = null, first = null, list = '', host, acts = {}, all = t('Alle Orte', 'All places') }) {
  const from = source?.isConnected ? { ...stillOf(source), box: boxOf(source) } : null;
  const back = page && spec.pins.length > 1;
  let at = null, via = null, live = null, slide = null, leaving = false, fromMap = false, ready = false; // `via`: the view before a page was opened from the whole map

  const ctl = openDialog({
    title, label: title, className: 'free blk-dialog mw', layerClass: 'mw-layer', start: '.mv--live',
    body: `${liveBox({ ...spec, label: title })}<section class="mw-side" tabindex="-1" hidden></section>`,
    leave: layer => leave(layer),
  }, Object.fromEntries(Object.entries(acts).map(([name, act]) => [name, own => act(at, own)])), host);
  const { card, layer } = ctl, side = card.querySelector('.mw-side'), map = card.querySelector('.mv--live');

  /** The part of the map the panel leaves free. */
  const room = () => {
    const panel = !leaving && side.querySelector('.mw-page:not(.is-old)');
    const under = panel && narrow() ? side.clientHeight - panel.offsetTop : 0;
    card.style.setProperty('--under', `${under}px`);
    return { left: panel && !under ? side.offsetLeft + side.offsetWidth : 0, top: 0, right: STRIP, bottom: under };
  };
  const away = () => { const panel = side.querySelector('.mw-page'); return narrow() && panel ? `translateY(${side.clientHeight - panel.offsetTop}px)` : `translateX(-${side.offsetLeft + side.offsetWidth + 30}px)`; };
  /** Slides the panel in or out from wherever it is at this moment. */
  const move = (inside, options) => {
    const start = slide ? getComputedStyle(side).transform : inside ? away() : 'none';
    slide?.cancel();
    const mine = side.animate({ transform: [start, inside ? 'none' : away()] }, { ...options, fill: 'forwards' });
    slide = mine;
    mine.finished.then(() => { if (slide !== mine) return; if (inside) mine.cancel(); slide = null; }, () => {});
    return mine;
  };
  /** Where the first photo of the open page lies in the window, or null when it is scrolled out of sight. */
  const stage = () => {
    const el = side.querySelector('.mw-page:not(.is-old) .blk-gal__stage'), scroller = narrow() ? side : el?.closest('.mw-page');
    if (!el || scroller.scrollTop > 40) return null;
    const a = el.getBoundingClientRect(), b = side.getBoundingClientRect();
    return { x: a.left - b.left + side.offsetLeft, y: a.top - b.top + side.offsetTop, w: a.width, h: a.height, r: parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0 };
  };

  /** `over`: the new page fades in over the old one, which stays below it until then, so nothing shines through. */
  function put(html, label, wire, over = false) {
    const panel = document.createElement('div');
    panel.className = 'mw-page'; panel.innerHTML = html; wholePictures(panel);
    const old = [...side.children], scrolled = narrow() ? side.scrollTop : 0;
    side.hidden = false; side.append(panel); side.setAttribute('aria-label', label);
    if (narrow()) side.scrollTop = 0;
    for (const el of old) {
      el.classList.add('is-old'); el.inert = true;
      if (scrolled) el.style.translate = `0 ${-scrolled}px`; // the sheet is back at its top, the old page stays where it was
      if (over) el.querySelector('.mw-text')?.animate({ opacity: [1, 0] }, { duration: ms(80), fill: 'forwards' });
      el.animate({ opacity: [1, over && !scrolled ? 1 : 0] }, { duration: ms(over ? SWAP : 160), fill: 'forwards' }).finished.then(() => el.remove(), () => el.remove());
    }
    if (over) {
      panel.animate({ opacity: [0, 1] }, { duration: ms(SWAP), easing: 'ease' });
      const text = panel.querySelector('.mw-text'); // after the old text is gone: two texts over each other cannot be read
      text?.animate({ opacity: [0, 1] }, { duration: ms(SWAP - 70), delay: ms(70), easing: 'ease', fill: 'backwards' });
      text?.animate({ translate: ['0 8px', '0 0'] }, motion(320));
    }
    wire?.(panel);
    return panel;
  }
  /** The photos on their way over the window, in the order of the taps. */
  const flying = new Set();
  const fly = (src, start, goal, options) => {
    const photo = { src, way: flyPhoto(card, src, start, goal, options) };
    flying.add(photo);
    return photo.way.finished.catch(() => {}).then(() => { flying.delete(photo); });
  };
  const ground = () => { for (const { way } of flying) way.cancel(); };
  /** The photo of the page before lies in the stage of the new one until its own photo has landed on it. After quick taps the
   *  ones that are still on their way land first. */
  const keepPhoto = (panel, src, before) => {
    const image = new Image();
    image.className = 'blk-gal__was'; image.alt = ''; image.decoding = 'sync'; image.src = src;
    panel.querySelector('.blk-gal__stage').prepend(image);
    let last = -1; // two may land in the same moment: the later tap wins
    before.forEach(({ src: next, way }, i) => way.finished.then(() => { if (i > last) { last = i; image.src = next; } }, () => {}));
    return image;
  };
  const photoSrc = () => side.querySelector('.mw-page:not(.is-old) .blk-gal__img')?.getAttribute('src');
  /** What lies in the stage at this moment: the photo another one flies towards, else the picture one has turned to. */
  const seenSrc = () => {
    const open = side.querySelector('.mw-page:not(.is-old)'), strip = open?.querySelector('.blk-gal__strip'), under = open?.querySelector('.blk-gal__was');
    return (under || strip?.querySelectorAll('.blk-gal__img')[Math.round(strip.scrollLeft / strip.clientWidth) || 0])?.getAttribute('src') || photoSrc();
  };
  /** A photo starts only from where one can see it: not from a card the hand has moved out of the window. */
  const onMap = box => box && box.x + box.w > 0 && box.y + box.h > 0 && box.x < map.clientWidth && box.y < map.clientHeight;
  /** Shows the page of place `n`. Its small card becomes the page: the photo flies over, the pin stays marked. */
  function show(n, options = motion(TURN)) {
    if (n === at) return;
    const shown = at != null && !side.hidden, start = live.photo(n), { html, label, wire } = page(n);
    const before = shown && stage() && seenSrc(), onWay = [...flying];
    const panel = put(`${back ? `<button type="button" class="mw-back" data-back>${svg('chevl', 14)}${esc(all)}</button>` : ''}${html}`, label, wire, shown);
    const time = shown && !slide ? side.animate([], options) : move(true, options);
    if (!before) ground();
    const left = live.go(n, { time });
    if (at == null) { fromMap = ready; via = ready ? left : null; }
    at = n;
    const goal = !shown || (before && onMap(start)) ? stage() : null, src = goal && start && panel.querySelector('.blk-gal__img')?.getAttribute('src');
    if (src && !reducedMotion()) {
      const strip = panel.querySelector('.blk-gal__strip'), was = before ? keepPhoto(panel, before, onWay) : null;
      strip.classList.add('is-arriving');
      fly(src, start, goal, options).then(() => { strip.classList.remove('is-arriving'); was?.remove(); });
    } else ground(); // no photo comes for this page: none of another place lands on it
    side.focus({ preventScroll: true });
  }
  /** The photo flies back onto the small card of its place, which waits empty for it. */
  const giveBack = (n, src, start, goal, options) => {
    ground();
    if (!src || !start || !goal || reducedMotion()) return;
    const small = map.querySelector(`[data-card-of="${n}"]:not([hidden])`) || map.querySelector(`[data-pin="${n}"]`);
    small?.classList.add('is-waiting');
    side.querySelector('.blk-gal__strip')?.classList.add('is-arriving');
    fly(src, start, goal, options).then(() => small?.classList.remove('is-waiting'));
  };
  function showAll() {
    const n = at, start = stage(), src = photoSrc(), options = motion(TURN);
    if (n == null) return;
    const time = move(false, options);
    at = null;
    for (const el of side.children) el.classList.add('is-old'); // the map has all its room again
    live.go(null, { time, to: via });
    giveBack(n, src, start, live.photo(n, true), options);
    via = null;
    time.finished.then(() => { if (at == null && !leaving) { side.replaceChildren(); side.hidden = true; } }, () => {});
    (map.querySelector(`[data-card-of="${n}"]:not([hidden])`) || map).focus({ preventScroll: true });
  }

  // ---- in and out
  const clip = (box, size, r) => `inset(${Math.max(0, (size.h - box.h) / 2).toFixed(1)}px ${Math.max(0, (size.w - box.w) / 2).toFixed(1)}px round ${r}px)`;
  const toward = (box, own) => `translate(${(box.x + box.w / 2 - own.x - own.w / 2).toFixed(1)}px, ${(box.y + box.h / 2 - own.y - own.h / 2).toFixed(1)}px)`;
  const radius = el => parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
  function leave() {
    leaving = true;
    const small = source?.isConnected ? source : host?.isConnected ? host.querySelector('.mv[data-map-view]') : null, now = small && boxOf(small), done = () => live.stop();
    if (!now || !inSight(now) || reducedMotion()) { fadeOut(layer); done(); return null; }
    const options = motion(CLOSE), n = at, start = stage(), src = photoSrc(), own = { x: card.offsetLeft, y: card.offsetTop, w: card.offsetWidth, h: card.offsetHeight };
    const was = getComputedStyle(card), begin = { transform: was.transform, clipPath: was.clipPath === 'none' ? clip(own, own, radius(card)) : was.clipPath };
    const shade = getComputedStyle(layer).backgroundColor;
    card.classList.remove('is-open');
    for (const running of [...layer.getAnimations(), ...card.getAnimations()]) running.cancel();
    const time = card.animate([begin, { transform: toward(now, own), clipPath: clip(now, own, radius(small)) }], { ...options, fill: 'forwards' });
    layer.animate({ backgroundColor: [shade, 'transparent'] }, { ...options, fill: 'forwards' });
    if (!side.hidden) move(false, options);
    live.home(stillOf(small), time);
    if (n != null) giveBack(n, src, start, live.photo(n, true), options);
    return time.finished.then(done, done);
  }

  live = liveMap(map, { from, room });
  const own = { x: card.offsetLeft, y: card.offsetTop, w: card.offsetWidth, h: card.offsetHeight }, opening = motion(OPEN);
  let time = null;
  if (from && inSight(from.box) && !reducedMotion()) {
    time = card.animate([{ transform: toward(from.box, own), clipPath: clip(from.box, own, radius(source)) }, { transform: 'translate(0px, 0px)', clipPath: clip(own, own, radius(card)) }], opening);
    layer.animate({ backgroundColor: ['transparent', getComputedStyle(layer).backgroundColor] }, opening);
  } else if (!reducedMotion()) time = layer.animate({ opacity: [0, 1] }, motion(220));
  const open = () => { if (!leaving) card.classList.add('is-open'); };
  if (time) time.finished.then(open, () => {}); else open();
  if (first != null) show(first, opening); else {
    if (list) { put(`<h3 class="mw-name">${esc(title)}</h3>${list}`, title); side.classList.add('mw-side--list'); move(true, opening); }
    live.go(null, { time });
  }
  ready = true;

  card.tabIndex = -1; // a click on a button in WebKit focuses nothing: the keys still reach the window
  map.addEventListener('click', event => { const button = event.target.closest('[data-open]'); if (button && page) show(Number(button.dataset.open) + 1); });
  side.addEventListener('click', event => { if (event.target.closest('[data-back]')) showAll(); });
  card.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || at == null || !fromMap) return; // Escape goes back the way one came
    event.preventDefault(); event.stopPropagation();
    showAll();
  });
  return ctl;
}
