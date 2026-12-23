// A product photo, the same everywhere: on the card, in its window and in the cart. Shops photograph on white with a lot of
// white around the product. Here the empty rim goes: the product is found in its photo, fills its box whatever shape that has,
// and stands on pure white, also when the shop's ground is light grey (the maintainer, 2026-12-22). A photo of a scene fills
// the box as it is.
// CSS does the placing (blocks.css .prod-ph) from five numbers this file measures once per picture.
import { esc, ms } from './ui.js';
import { imageSrc } from './blocks.js';

const looks = new Map(); // src → { scene, ar, w, cx, cy, bw, bh, lift }
const SIZE = 72;

/** Measures a loaded picture: where the product lies in it (fractions of the picture), and how much lighter its ground must get to be white. */
export function measure(image) {
  const { naturalWidth: w, naturalHeight: h } = image, scene = { scene: true, ar: w / h || 1, w };
  if (!w || !h) return scene;
  const k = SIZE / Math.max(w, h), cols = Math.max(1, Math.round(w * k)), rows = Math.max(1, Math.round(h * k));
  const canvas = document.createElement('canvas');
  canvas.width = cols; canvas.height = rows;
  const pen = canvas.getContext('2d', { willReadFrequently: true });
  if (!pen) return scene;
  pen.drawImage(image, 0, 0, cols, rows);
  let data;
  try { ({ data } = pen.getImageData(0, 0, cols, rows)); } catch { return scene; } // a picture the page may not read
  /** Red, green and blue of a pixel; what is see-through counts as white. */
  const at = (x, y) => { const i = (y * cols + x) * 4, a = data[i + 3] / 255; return [0, 1, 2].map(c => data[i + c] * a + 255 * (1 - a)); };
  const edge = [];
  for (let x = 0; x < cols; x++) edge.push(at(x, 0), at(x, rows - 1));
  for (let y = 1; y < rows - 1; y++) edge.push(at(0, y), at(cols - 1, y));
  const ground = [0, 1, 2].map(c => edge.map(p => p[c]).sort((a, b) => a - b)[edge.length >> 1]);
  const off = p => Math.max(...p.map((v, c) => Math.abs(v - ground[c])));
  // Only a light, even ground can go. The product may touch the edge, so a part of it may differ.
  if (Math.min(...ground) < 222 || edge.filter(p => off(p) < 16).length < edge.length * .7) return scene;
  let [x0, y0, x1, y1] = [cols, rows, -1, -1];
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    if (off(at(x, y)) < 20) continue;
    x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y);
  }
  if (x1 < 0) return { ...scene, scene: false, cx: .5, cy: .5, bw: 1, bh: 1, lift: 1 };
  return { scene: false, ar: w / h, w, cx: (x0 + x1 + 1) / 2 / cols, cy: (y0 + y1 + 1) / 2 / rows, bw: (x1 - x0 + 1) / cols, bh: (y1 - y0 + 1) / rows, lift: Math.min(1.16, 255 / Math.min(...ground)) };
}

/** The box of a photo. `fallback` (HTML) stands there when there is none, or when it cannot be loaded. */
export function photo(value, cls, { alt = '', fallback = '', lazy = true } = {}) {
  const src = imageSrc(value);
  return src ? `<span class="prod-ph ${cls}"><img class="prod-ph__img" src="${esc(src)}" alt="${esc(alt)}" draggable="false"${lazy ? ' loading="lazy" decoding="async"' : ' decoding="sync"'}>${fallback ? `<span class="prod-ph__else" aria-hidden="true" hidden>${fallback}</span>` : ''}</span>`
    : `<span class="prod-ph blk-noimg ${cls}" aria-hidden="true">${fallback}</span>`;
}

function place(box, look) {
  const set = (name, value) => box.style.setProperty(name, value);
  box.classList.toggle('is-scene', look.scene);
  if (look.scene) return;
  for (const [name, value] of [['--ar', look.ar], ['--nat', look.w], ['--cx', look.cx], ['--cy', look.cy], ['--bw', look.bw], ['--bh', look.bh], ['--lift', look.lift]]) set(name, value.toFixed(4));
}
/** Measures and places every product photo below `root`; one that still loads follows when it is here. */
export function dressPhotos(root) {
  for (const box of root.querySelectorAll('.prod-ph:not(.is-dressed)')) {
    const image = box.querySelector('.prod-ph__img');
    if (!image) { box.classList.add('is-dressed'); continue; }
    const src = image.getAttribute('src'), dress = () => {
      if (!looks.has(src)) looks.set(src, measure(image));
      place(box, looks.get(src)); box.classList.add('is-dressed');
    };
    if (looks.has(src) || (image.complete && image.naturalWidth)) dress();
    else {
      image.addEventListener('load', dress, { once: true });
      image.addEventListener('error', () => { // the picture is gone: what stands for it
        const other = box.querySelector('.prod-ph__else');
        image.remove(); box.classList.add('is-dressed', 'blk-noimg');
        if (other) other.hidden = false; else box.append(image.alt);
      }, { once: true });
    }
  }
}

/** A photo box as it is drawn now: its place, its round corners, and where the whole picture lies. Null when there is no picture. */
export function snapPhoto(box) {
  const image = box?.querySelector('.prod-ph__img'), src = image?.getAttribute('src');
  if (!src || !looks.has(src)) return null;
  const r = box.getBoundingClientRect(), look = looks.get(src), style = getComputedStyle(box);
  let { left: x, top: y, width: w, height: h } = image.getBoundingClientRect();
  if (look.scene) { // object-fit: cover, as the box it really covers
    w = Math.max(r.width, r.height * look.ar); h = w / look.ar; x = r.left + (r.width - w) / 2; y = r.top + (r.height - h) / 2;
  }
  return { src, x: r.left, y: r.top, w: r.width, h: r.height, r: parseFloat(style.borderTopLeftRadius) || 0, lift: look.lift || 1, scene: look.scene, pic: { x, y, w, h } };
}
/** Whether enough of a box is in the window for a photo to fly there. */
export const inSight = snap => !!snap && snap.w > 0 && snap.y + snap.h > 40 && snap.y < innerHeight - 40 && snap.x + snap.w > 20 && snap.x < innerWidth - 20;

/**
 * A photo on its way between two boxes of any shape (see snapPhoto): the opening, the white ground and the product each go from
 * one to the other, so at both ends it lies exactly on what is drawn there. `layer` covers the whole window.
 */
export function flyProduct(layer, from, to, options) {
  const fly = document.createElement('div'), ground = document.createElement('div'), image = new Image();
  fly.className = `prod-fly${from.scene ? ' is-scene' : ''}`; fly.setAttribute('aria-hidden', 'true');
  ground.className = 'prod-fly__ground'; image.className = 'prod-fly__img'; image.alt = ''; image.decoding = 'sync'; image.src = from.src;
  fly.style.setProperty('--lift', from.lift);
  const frame = layer.getBoundingClientRect(), hole = a => `inset(${a.y - frame.top}px ${frame.right - a.x - a.w}px ${frame.bottom - a.y - a.h}px ${a.x - frame.left}px round ${a.r}px)`;
  /** Drawn once in the larger size, then only moved and scaled. */
  const move = (el, a, b) => {
    const big = a.w * a.h > b.w * b.h ? a : b;
    Object.assign(el.style, { width: `${big.w}px`, height: `${big.h}px` });
    el.animate({ transform: [a, b].map(q => `translate(${q.x - frame.left}px, ${q.y - frame.top}px) scale(${q.w / big.w}, ${q.h / big.h})`) }, { ...options, fill: 'both' });
  };
  fly.append(ground, image); layer.append(fly);
  move(ground, from, to); move(image, from.pic, to.pic);
  const way = fly.animate({ clipPath: [hole(from), hole(to)] }, { ...options, fill: 'both' });
  way.finished.then(() => fly.animate({ opacity: [1, 0] }, { duration: ms(90), fill: 'forwards' }).finished).then(() => fly.remove(), () => fly.remove());
  return way;
}
