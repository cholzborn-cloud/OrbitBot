// The pictures of an entry, large, for the pages of places, hotels (core/map-window.js) and products (core/product-window.js):
// the gallery, and the photo that flies between its small card and the gallery.
import { esc, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { imageSrc } from './blocks.js';

/** Every picture of an entry once, the main one first. */
export const picturesOf = p => [...new Set([p.image, ...(p.images || [])].filter(value => imageSrc(value)))];
/** The pictures: one large strip to swipe, arrows, a counter and small pictures below. `box(value, class, options)` draws each in a box of its own (product-photo.js). */
export function gallery(p, box = null) {
  const all = picturesOf(p);
  if (!all.length) return '';
  const alt = i => t(`${p.name}, Bild ${i + 1} von ${all.length}`, `${p.name}, picture ${i + 1} of ${all.length}`);
  const many = all.length > 1;
  return `<div class="blk-gal"><div class="blk-gal__stage"><div class="blk-gal__strip"${many ? ` tabindex="0" role="group" aria-label="${t('Bilder', 'Pictures')}"` : ''}>${all.map((src, i) => (box ? box(src, 'blk-gal__slide', { alt: alt(i), lazy: false }) : `<img class="blk-gal__img" src="${esc(imageSrc(src))}" alt="${esc(alt(i))}" data-else="image" draggable="false"${i ? '' : ' decoding="sync"'}>`)).join('')}</div>${many
    ? `<button type="button" class="mv-round blk-gal__nav" data-step-pic="-1" aria-label="${t('Vorheriges Bild', 'Previous picture')}">${svg('chevl', 16)}</button><button type="button" class="mv-round blk-gal__nav blk-gal__nav--next" data-step-pic="1" aria-label="${t('Nächstes Bild', 'Next picture')}">${svg('chevr', 16)}</button><span class="blk-gal__count" aria-live="polite">1 / ${all.length}</span>` : ''}</div>${many
    ? `<div class="blk-gal__thumbs">${all.map((src, i) => `<button type="button" class="blk-gal__thumb" data-pic="${i}" aria-label="${esc(alt(i))}" aria-current="${i === 0}">${box ? box(src, 'blk-gal__small', { lazy: false }) : `<img src="${esc(imageSrc(src))}" alt="" data-else="image">`}</button>`).join('')}</div>` : ''}</div>`;
}
export function wireGallery(root) {
  const strip = root.querySelector('.blk-gal__strip'), thumbs = [...root.querySelectorAll('.blk-gal__thumb')];
  if (!thumbs.length) return;
  // Until a small picture is there its place is grey: an empty white box looks like a missing picture.
  for (const thumb of thumbs) {
    const image = thumb.querySelector('img');
    if (image.complete) continue;
    const there = () => thumb.classList.remove('is-loading');
    thumb.classList.add('is-loading');
    image.addEventListener('load', there, { once: true }); image.addEventListener('error', there, { once: true });
  }
  let at = 0, goal = null;
  const mark = i => {
    at = i;
    root.querySelector('.blk-gal__count').textContent = `${i + 1} / ${thumbs.length}`;
    thumbs.forEach((thumb, k) => thumb.setAttribute('aria-current', String(k === i)));
    const [prev, next] = root.querySelectorAll('[data-step-pic]');
    prev.disabled = i === 0; next.disabled = i === thumbs.length - 1;
  };
  const go = i => {
    goal = Math.max(0, Math.min(thumbs.length - 1, i));
    mark(goal);
    strip.scrollTo({ left: goal * strip.clientWidth, behavior: reducedMotion() ? 'auto' : 'smooth' });
  };
  // A swipe sets the mark; on the way to a chosen picture the ones in between do not count.
  strip.addEventListener('scroll', () => {
    const i = Math.round(strip.scrollLeft / strip.clientWidth);
    if (goal != null) { if (Math.abs(strip.scrollLeft - goal * strip.clientWidth) < 2) goal = null; } else if (i !== at) mark(i);
  }, { passive: true });
  strip.addEventListener('pointerdown', () => { goal = null; });
  strip.addEventListener('keydown', event => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (step) { event.preventDefault(); go(at + step); }
  });
  root.addEventListener('click', event => {
    const button = event.target.closest('[data-step-pic], [data-pic]');
    if (button) go(button.dataset.pic != null ? Number(button.dataset.pic) : at + Number(button.dataset.stepPic));
  });
  mark(0);
}
/** One row of facts: icon, label, text (HTML). */
export const fact = (icon, label, body) => (body ? `<div class="blk-fact"><span class="blk-fact__icon" aria-hidden="true">${svg(icon, 16)}</span><div><span class="blk-label">${label}</span>${body}</div></div>` : '');

/** A photo on its way between two boxes of the window ({ x, y, w, h, r }). It is drawn once, in the larger size. */
export function flyPhoto(card, src, from, to, options) {
  const big = from.w > to.w ? from : to, small = big === to ? from : to;
  const fly = document.createElement('div'), image = new Image();
  fly.className = 'mw-fly'; fly.setAttribute('aria-hidden', 'true');
  Object.assign(fly.style, { left: `${big.x}px`, top: `${big.y}px`, width: `${big.w}px`, height: `${big.h}px` });
  image.alt = ''; image.decoding = 'sync'; image.src = src;
  fly.append(image); card.append(fly);
  const scale = Math.max(small.w / big.w, small.h / big.h), cutX = (big.w - small.w / scale) / 2, cutY = (big.h - small.h / scale) / 2;
  const large = { transform: 'translate(0px, 0px) scale(1)', clipPath: `inset(0px 0px round ${big.r}px)` };
  const little = { transform: `translate(${small.x - big.x - cutX * scale}px, ${small.y - big.y - cutY * scale}px) scale(${scale})`, clipPath: `inset(${cutY}px ${cutX}px round ${small.r / scale}px)` };
  const way = fly.animate(big === to ? [little, large] : [large, little], { ...options, fill: 'forwards' });
  // It lies exactly on the real picture now and fades away over it.
  way.finished.then(() => fly.animate({ opacity: [1, 0] }, { duration: ms(120), fill: 'forwards' }).finished).then(() => fly.remove(), () => fly.remove());
  return way;
}
