// File preview: one window for every kind of attachment (a picture, a PDF, a video, audio, text and code with colours, Markdown,
// CSV as a table, JSON, HTML as a running page). Office and iWork files get a card (and, in the Mac app, a thumbnail from macOS).
// The window opens through modal() (core/ui.js), so Escape, the focus trap and returning the focus are the dialog's own.
// Safety: nothing from a file runs in this page. Markdown goes through markdownHtml (it escapes), SVG only as <img>. HTML runs in a
// sealed-off frame without network, login or a way to this window (ADR 51, runPage below). No inline handlers or style attributes (the page's CSP forbids them).
import { esc, loadingLine, modal } from './ui.js';
import { svg } from './icons.js';
import { t } from './i18n.js';
import { codeBlockHtml, handleCodeBlockClick, highlight, isText } from './code-block.js';
import { markdownHtml } from './markdown.js';
import { openContextMenu } from './context-menu.js';
import { formatBytes } from './drop-zone.js';

export const TEXT_PREVIEW_BYTES = 1024 * 1024, HIGHLIGHT_BYTES = 200 * 1024; // a text file shows its first MB; colours up to 200 KB
export const CSV_MAX_ROWS = 1000, CSV_MAX_COLUMNS = 50;

const OFFICE = new Set(['docx', 'doc', 'xlsx', 'xls', 'pptx', 'ppt', 'pages', 'numbers', 'key', 'rtf', 'odt', 'ods', 'odp']);
const CODE = new Set(['txt', 'log', 'js', 'mjs', 'ts', 'tsx', 'jsx', 'rs', 'py', 'css', 'scss', 'sh', 'zsh', 'swift', 'java', 'c', 'h', 'cpp', 'go', 'rb', 'php', 'xml', 'yml', 'yaml', 'toml', 'ini', 'sql', 'diff', 'patch', 'vue', 'kt', 'env', 'conf']);
const IMAGE_EXT = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'heic', 'heif', 'svg', 'avif', 'bmp']);

export const extensionOf = name => (String(name).includes('.') ? String(name).split('.').pop().toLowerCase() : '');

/** The media type counts first, then the extension. */
export function previewKind(file) {
  const type = String(file?.mediaType || '').toLowerCase().split(';')[0].trim(), ext = extensionOf(file?.name);
  if (type === 'inode/directory') return 'none';
  if (/uri-list|x-url/.test(type) || ['url', 'webloc'].includes(ext)) return 'link';
  if (type.startsWith('image/') || IMAGE_EXT.has(ext)) return 'image';
  if (type === 'application/pdf' || (ext === 'pdf' && !type)) return 'pdf'; // the server only serves a PDF inline for this media type; with another one the file would download in the frame
  if (type.startsWith('video/') || ['mp4', 'mov', 'm4v', 'webm'].includes(ext)) return 'video';
  if (type.startsWith('audio/') || ['mp3', 'm4a', 'wav', 'ogg', 'aac', 'flac'].includes(ext)) return 'audio';
  if (type === 'text/markdown' || ext === 'md' || ext === 'markdown') return 'markdown';
  if (type === 'text/csv' || ext === 'csv') return 'csv';
  if (type === 'text/tab-separated-values' || ext === 'tsv') return 'tsv';
  if (type === 'application/json' || ext === 'json') return 'json';
  if (type === 'text/html' || type === 'application/xhtml+xml' || ext === 'html' || ext === 'htm') return 'html';
  if (OFFICE.has(ext) || /officedocument|msword|ms-excel|ms-powerpoint|opendocument|rtf|iwork/.test(type)) return 'office';
  if (type.startsWith('text/') || CODE.has(ext)) return 'text';
  return 'none';
}

/** Rows and cells of CSV or TSV text (RFC 4180: quoted fields, doubled quotes, line breaks inside quotes). At most CSV_MAX_ROWS rows and CSV_MAX_COLUMNS columns; `cut` says something was left out. */
export function csvRows(text, separator = ',') {
  const rows = [];
  let row = [], cell = '', quoted = false, cut = false;
  const endCell = () => { row.push(cell); cell = ''; };
  const endRow = () => {
    endCell();
    if (row.length > CSV_MAX_COLUMNS) { row = row.slice(0, CSV_MAX_COLUMNS); cut = true; }
    if (!(row.length === 1 && row[0] === '')) rows.push(row); // a blank line is no row
    row = [];
  };
  const source = String(text).replace(/^﻿/, '');
  for (let i = 0; i < source.length && rows.length <= CSV_MAX_ROWS; i++) {
    const ch = source[i];
    if (quoted) {
      if (ch === '"') { if (source[i + 1] === '"') { cell += '"'; i++; } else quoted = false; } else cell += ch;
    } else if (ch === '"' && cell === '') quoted = true;
    else if (ch === separator) endCell();
    else if (ch === '\n' || ch === '\r') { if (ch === '\r' && source[i + 1] === '\n') i++; endRow(); }
    else cell += ch;
  }
  if (rows.length <= CSV_MAX_ROWS && (cell !== '' || row.length)) endRow();
  if (rows.length > CSV_MAX_ROWS) { rows.length = CSV_MAX_ROWS; cut = true; }
  return { rows, cut };
}

/** JSON text with indentation; a text that does not parse (an invalid or cut-off file) stays as it is. */
export function prettyJson(text) {
  try { return JSON.stringify(JSON.parse(text), null, 2); } catch { return String(text); }
}

const urlOf = file => `/api/attachments/${encodeURIComponent(file.id)}`;
/** The one size label of the app ('17,7 MB' in German, '17.7 MB' in English): chat bubble, preview and file panel agree. */
export const fileSizeLabel = formatBytes;
const note = text => `<p class="chat-link fp-note">${esc(text)}</p>`;

/** A card with a short sentence and the file's name instead of a preview (office files in the browser, a picture or PDF that does not load). */
function cardHtml(file, sentence, extra = '') {
  return `<div class="fp-card">${fileThumbnailHtml(file)}<b>${esc(file.name)}</b><span>${esc(sentence)}</span>${extra}</div>`;
}
const noPreviewCard = file => cardHtml(file, t('Für dieses Dateiformat gibt es hier keine Vorschau. Lade die Datei herunter und öffne sie auf deinem Gerät.', 'This file type has no preview here. Download it and open it on your device.'));

/** The text of a file, also of one that is not UTF-8: Excel on Windows saves CSV as Windows-1252, other programs as UTF-16
 *  with a mark at the start. `buffer` may be cut off in the middle of a letter. */
export function decodeText(buffer) {
  const bytes = new Uint8Array(buffer), mark = bytes[0] << 8 | bytes[1];
  if (mark === 0xfffe || mark === 0xfeff) return new TextDecoder(mark === 0xfffe ? 'utf-16le' : 'utf-16be').decode(bytes, { stream: true });
  try { return new TextDecoder('utf-8', { fatal: true }).decode(bytes, { stream: true }); }
  catch { return new TextDecoder('windows-1252').decode(bytes); }
}

// Bound the read even if a proxy ignores Range.
async function prefix(url, limit, signal) {
  const response = await fetch(url, { headers: { Range: `bytes=0-${limit - 1}` }, signal });
  if (!response.ok) throw new Error(String(response.status));
  const reader = response.body.getReader(), parts = [];
  let remaining = limit;
  try {
    while (remaining > 0) {
      const { done, value } = await reader.read();
      if (done) break;
      parts.push(value.subarray(0, remaining));
      remaining -= value.length;
    }
  } finally { reader.cancel().catch(() => {}); }
  return new Blob(parts);
}
const languageOf = (file, kind) => file.mediaType === 'text/x-diff' ? 'diff' : kind === 'html' ? 'html' : kind === 'json' ? 'json' : extensionOf(file.name);

function tableRows(text, kind) {
  const first = text.split('\n', 1)[0];
  return csvRows(text, kind === 'tsv' ? '\t' : first.split(';').length > first.split(',').length ? ';' : ',');
}

// Shortcuts are data. Never navigate or fetch a site to build its thumbnail.
function shortcut(text) {
  const value = text.match(/^\s*(?:URL\s*=\s*)?(https?:\/\/[^\s<>]+)/im)?.[1]
    || text.match(/<key>URL<\/key>\s*<string>(https?:\/\/[^<>]+)<\/string>/i)?.[1]?.replaceAll('&amp;', '&');
  try {
    const url = new URL(value);
    if (!url.username && !url.password) return url;
  } catch {}
  return null;
}

function fileStyle(file, kind, ext) {
  if (file.mediaType === 'inode/directory') return ['folder', 'folder'];
  if (kind === 'pdf' || ext === 'pdf') return ['pdf', 'fileText'];
  if (/^(csv|tsv|xlsx?|numbers|ods)$/.test(ext) || /spreadsheet|ms-excel/.test(file.mediaType)) return ['sheet', 'fileSheet'];
  if (/^(pptx?|odp|key)$/.test(ext) || /presentation|powerpoint/.test(file.mediaType)) return ['slides', 'fileChart'];
  if (/^(zip|rar|tar|gz|tgz|7z|bz2|xz|zst)$/.test(ext) || /zip|archive|compressed/.test(file.mediaType)) return ['archive', 'fileArchive'];
  if (kind === 'office') return ['document', 'fileType'];
  if (kind === 'link') return ['link', 'link'];
  if (kind === 'audio') return ['audio', 'fileAudio'];
  if (kind === 'video') return ['video', 'fileVideo'];
  if (kind === 'image') return ['image', 'image'];
  if (kind === 'markdown' || ['txt', 'log'].includes(ext)) return ['document', 'fileText'];
  return kind === 'none' ? ['file', 'file'] : ['code', 'fileCode'];
}

/** A sized-by-parent, noninteractive thumbnail. It works as a type icon even before hydration or on failure. */
export function fileThumbnailHtml(file) {
  const kind = previewKind(file), ext = extensionOf(file.name);
  const [style, icon] = fileStyle(file, kind, ext);
  const label = style === 'folder' ? '' : (ext || (kind === 'pdf' ? 'pdf' : '')).slice(0, 7).toUpperCase();
  return `<span class="fp-thumb" data-type="${style}" data-thumbnail="${esc(file.id)}" aria-hidden="true"><span class="fp-card-icon">${svg(icon, 32)}${label ? `<i>${esc(label)}</i>` : ''}</span></span>`;
}

function textThumbnail(text, kind, file) {
  const page = document.createElement('span');
  page.className = 'fp-paper';
  if (kind === 'link') {
    const url = shortcut(text);
    if (!url) return null;
    page.className = 'fp-site';
    page.innerHTML = `${svg('globe', 24)}<b>${esc(url.hostname)}</b>`;
  } else if (kind === 'csv' || kind === 'tsv') {
    const { rows } = tableRows(text, kind);
    page.innerHTML = `<table>${rows.slice(0, 9).map(row => `<tr>${row.slice(0, 4).map(cell => `<td>${esc(cell)}</td>`).join('')}</tr>`).join('')}</table>`;
  } else if (kind === 'markdown') {
    page.innerHTML = markdownHtml(text.slice(0, 1024), { paths: false, copy: false });
    page.querySelectorAll('button, input, .code-block__header').forEach(control => control.remove());
    page.querySelectorAll('a, [tabindex]').forEach(node => node.replaceWith(...node.childNodes));
  } else {
    const shown = kind === 'json' ? prettyJson(text) : text;
    page.innerHTML = `<pre class="code-block">${highlight(shown.slice(0, 1024), languageOf(file, kind))}</pre>`;
  }
  return page.textContent.trim() ? page : null;
}

async function waveform(blob) {
  const audio = new OfflineAudioContext(1, 1, 8000);
  const samples = (await audio.decodeAudioData(await blob.arrayBuffer())).getChannelData(0);
  const bars = 48, step = samples.length / bars;
  const peaks = Array.from({ length: bars }, (_, i) => {
    let peak = 0;
    for (let j = Math.floor(i * step); j < Math.floor((i + 1) * step); j++) peak = Math.max(peak, Math.abs(samples[j]));
    return peak;
  });
  const max = Math.max(.001, ...peaks);
  const wave = document.createElement('span');
  wave.className = 'fp-wave';
  wave.innerHTML = `<svg viewBox="0 0 144 64" fill="currentColor">${peaks.map((peak, i) => {
    const h = Math.max(2, Math.round(60 * peak / max));
    return `<rect x="${3 * i}" y="${32 - h / 2}" width="2" height="${h}" rx="1"/>`;
  }).join('')}</svg>`;
  return wave;
}

// Capture one frame and release the decoder. Never leave a player running in each tile.
async function videoFrame(url, signal) {
  const video = document.createElement('video');
  video.muted = true; video.playsInline = true; video.preload = 'metadata';
  try {
    await new Promise((resolve, reject) => {
      signal.addEventListener('abort', reject, { once: true });
      video.onerror = reject;
      video.onloadedmetadata = () => { video.currentTime = Math.min(.1, video.duration / 2) || 0; };
      video.onseeked = resolve;
      video.src = url;
    });
    const canvas = document.createElement('canvas');
    const scale = Math.min(1, 360 / Math.max(video.videoWidth, video.videoHeight));
    canvas.width = Math.round(video.videoWidth * scale); canvas.height = Math.round(video.videoHeight * scale);
    canvas.getContext('2d').drawImage(video, 0, 0, canvas.width, canvas.height);
    return canvas;
  } finally { video.removeAttribute('src'); video.load(); }
}

async function makeThumbnail(file, native, signal) {
  const kind = previewKind(file), url = urlOf(file), mb = 1024 * 1024;
  if (kind === 'none' || file.size === 0) return null;
  if (['text', 'markdown', 'html', 'json', 'csv', 'tsv', 'link'].includes(kind)) {
    const blob = await prefix(url, 4096, signal);
    return textThumbnail(decodeText(await blob.arrayBuffer()), kind, file);
  }
  if (!(file.size > 0 && file.size <= 8 * mb)) return null;
  if (kind === 'video') return videoFrame(url, signal);
  if (kind === 'audio') return file.size <= mb ? waveform(await prefix(url, mb, signal)) : null;
  if (kind === 'office' && (!native || !OFFICE.has(extensionOf(file.name)))) return null;
  if (kind === 'pdf') {
    if (native && extensionOf(file.name) === 'pdf') {
      try {
        const page = new Image();
        page.alt = '';
        page.src = await thumbnailOf(native, file);
        await page.decode();
        return page;
      } catch { /* Older Mac builds use the browser viewer below. */ }
    }
    // The browser has no cheap page picture: an <iframe> viewer reloads whenever the list is
    // rebuilt and cannot be shared, so the PDF type icon stays.
    return null;
  }
  const image = new Image();
  image.alt = '';
  image.src = kind === 'office' ? await thumbnailOf(native, file) : url;
  signal.addEventListener('abort', () => image.removeAttribute('src'), { once: true });
  await image.decode();
  return image;
}

// One thumbnail per file for the whole page: a re-render or a second list (chat and Files) reuses the
// finished picture or the running job instead of starting again. At most three jobs run at once across
// all lists. A job is never cancelled because a list was rebuilt (a Mac thumbnail cannot be cancelled
// anyway); only its 12 s limit ends it. A failed job or one without a picture is forgotten, so a later
// render tries again; a deleted file is forgotten (forgetThumbnails), and at most 200 stay, least
// recently used first out.
const THUMBNAILS_KEPT = 200;
const thumbnails = new Map(); // key -> Promise<{ node, badge } | null>, oldest use first
const slots = { active: 0, waiting: [] };
const thumbnailKey = (file, native) => `${file.id}:${file.size}:${native ? 'mac' : 'web'}`;
function inSlot(work) {
  return new Promise((resolve, reject) => {
    const run = () => {
      slots.active++;
      work().then(resolve, reject).finally(() => { slots.active--; slots.waiting.shift()?.(); });
    };
    if (slots.active < 3) run(); else slots.waiting.push(run);
  });
}
/** Drops the thumbnails of a deleted file (the event `attachmentDeleted`). */
export function forgetThumbnails(fileId) {
  for (const key of thumbnails.keys()) if (key.startsWith(`${fileId}:`)) thumbnails.delete(key);
}
function thumbnailFor(file, native) {
  const key = thumbnailKey(file, native);
  if (thumbnails.has(key)) { // used again: it moves to the end of the line
    const known = thumbnails.get(key);
    thumbnails.delete(key); thumbnails.set(key, known);
  } else {
    const job = inSlot(async () => {
      const control = new AbortController(), timer = setTimeout(() => control.abort(), 12000);
      try {
        const node = await makeThumbnail(file, native, control.signal);
        if (control.signal.aborted) throw new Error('timeout');
        return node && { node, badge: node.matches('canvas') ? svg('play', 12) : '' };
      } finally { clearTimeout(timer); }
    });
    const forget = () => { if (thumbnails.get(key) === job) thumbnails.delete(key); };
    job.then(result => { if (!result) forget(); }, forget);
    thumbnails.set(key, job);
    while (thumbnails.size > THUMBNAILS_KEPT) thumbnails.delete(thumbnails.keys().next().value);
  }
  return thumbnails.get(key);
}
/** A copy for one tile: nodes cannot sit in two lists, and a canvas copies its pixels only by drawing. */
function copyOf(node) {
  if (!node.matches('canvas')) return node.cloneNode(true);
  const canvas = document.createElement('canvas');
  canvas.width = node.width; canvas.height = node.height;
  canvas.getContext('2d').drawImage(node, 0, 0);
  return canvas;
}

/** Hydrate visible fileThumbnailHtml nodes from the shared cache. Call the result on teardown. */
export function observeFileThumbnails(root, files, { native = null } = {}) {
  const byId = new Map(files.map(file => [String(file.id), file]));
  let live = true;
  const observer = new IntersectionObserver(entries => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      observer.unobserve(target);
      const file = byId.get(target.dataset.thumbnail);
      if (!file || target.dataset.ready) continue;
      thumbnailFor(file, native).then(result => {
        if (!result || !live || !target.isConnected || target.dataset.ready) return;
        target.replaceChildren(copyOf(result.node));
        if (result.badge) target.insertAdjacentHTML('beforeend', `<span class="fp-corner">${result.badge}</span>`);
        target.dataset.ready = 'true';
      }, () => { /* The type icon stays; the next render tries again. */ });
    }
  }, { root: root.closest('.right'), rootMargin: '80px' });
  root.querySelectorAll('.fp-thumb[data-thumbnail]:not([data-ready])').forEach(node => observer.observe(node));
  return () => { live = false; observer.disconnect(); };
}

/** A picture or a PDF fetches its bytes by itself: until `here` settles the box says that it loads (after a moment, so a quick one does not flicker). */
function loadsIn(box, node, here) {
  const line = document.createElement('div');
  line.className = 'fp-wait';
  line.innerHTML = loadingLine();
  const show = setTimeout(() => { if (node.isConnected) box.prepend(line); }, 150);
  const done = () => { clearTimeout(show); line.remove(); };
  here.then(done, done);
}

const STARTS = 5, STARTS_IN = 10000, ANSWER_MS = 5000; // a game may start itself again (location.reload()), a page may not keep running away
/**
 * Runs the HTML file in `box`. The frame has no `allow-same-origin`: its page is a stranger to this one, with no cookies, API or
 * window of ours, and the policy on the server's answer (preview.rs) gives it no network and sends no form. All that comes out of it are the words
 * 'escape' and 'missing' (something it wanted is not in the file). A page that led itself elsewhere is started again, a few times.
 */
function runPage(box, file, { onEscape, onMissing } = {}) {
  let frame, port, timer, starts = [], silent = 0;
  const giveUp = sentence => {
    stop();
    box.className = 'chat-preview fp-none';
    box.innerHTML = cardHtml(file, sentence);
  };
  const start = () => {
    clearTimeout(timer);
    port?.close(); port = null;
    const now = Date.now();
    starts = [...starts.filter(at => now - at < STARTS_IN), now];
    if (starts.length > STARTS || silent > 1) { giveUp(t('Diese Seite will immer wieder woanders hin. Die Vorschau hat sie angehalten.', 'This page keeps trying to go elsewhere. The preview stopped it.')); return; }
    const focused = !frame || document.activeElement === frame;
    const fresh = document.createElement('iframe');
    fresh.className = 'fp-frame';
    fresh.title = file.name;
    fresh.setAttribute('sandbox', 'allow-forms allow-scripts allow-pointer-lock');
    fresh.src = `${urlOf(file)}/preview`;
    fresh.addEventListener('load', () => {
      if (frame !== fresh) return;
      if (focused && box.closest('.dialog')?.contains(document.activeElement) !== false) fresh.focus({ preventScroll: true }); // keys go to the game at once
      clearTimeout(timer);
      port?.postMessage('there?');
      timer = setTimeout(() => { if (frame === fresh && fresh.isConnected) { silent++; start(); } }, ANSWER_MS); // the browser's own error page, or a page that hangs
    });
    if (frame) frame.replaceWith(fresh); else box.replaceChildren(fresh);
    frame = fresh;
  };
  const hear = event => {
    if (!frame || event.source !== frame.contentWindow) return;
    if (event.data === 'orbitbot-preview-left') { start(); return; }
    if (event.data !== 'orbitbot-preview' || !event.ports[0]) return;
    port?.close();
    clearTimeout(timer);
    port = event.ports[0];
    port.onmessage = ({ data }) => {
      if (data === 'here') clearTimeout(timer);
      else if (data === 'escape') onEscape?.();
      else if (data === 'missing') onMissing?.();
    };
  };
  const stop = () => {
    clearTimeout(timer);
    removeEventListener('message', hear);
    port?.close(); port = null;
    frame?.remove(); frame = null;
  };
  addEventListener('message', hear);
  start();
  const first = prefix(urlOf(file), 1);
  loadsIn(box, frame, first);
  first.catch(() => { if (frame) giveUp(t('Die Datei wurde nicht geladen.', 'The file was not loaded.')); }); // the frame would show the server's raw answer
  return { stop, focus: () => { frame?.focus({ preventScroll: true }); return !!frame; } };
}

/**
 * Fills `box` (the .chat-preview element) with the preview of `file`. `thumbnail` (the Mac app only) is an async function that
 * returns a data: URL of the macOS thumbnail, or throws. `page` hears of an HTML file (runPage); its `running` gets the page's
 * controls, and who opened it calls `stop`. Resolves when done; errors turn into a card, never into an exception.
 */
export async function fillPreview(box, file, { thumbnail, page = {} } = {}) {
  const kind = previewKind(file), url = urlOf(file);
  box.className = `chat-preview fp-${kind}`;
  box.removeAttribute('aria-busy');
  const name = esc(file.name);
  if (kind === 'image') {
    box.innerHTML = `<img src="${url}" alt="${name}">`;
    const picture = box.querySelector('img');
    loadsIn(box, picture, new Promise(done => { picture.addEventListener('load', done, { once: true }); picture.addEventListener('error', done, { once: true }); }));
    box.querySelector('img').addEventListener('error', () => { box.innerHTML = cardHtml(file, t('Dieses Bild kann hier nicht angezeigt werden. Lade es herunter.', 'This picture cannot be shown here. Download it.')); box.className = 'chat-preview fp-none'; });
    return;
  }
  if (kind === 'audio' || kind === 'video') {
    box.innerHTML = `<${kind} controls preload="metadata" src="${url}" aria-label="${name}"></${kind}>`;
    box.firstElementChild.addEventListener('error', () => { box.innerHTML = cardHtml(file, t('Die Datei lässt sich hier nicht abspielen.', 'This file cannot be played here.')); });
    return;
  }
  if (kind === 'pdf') {
    // Not in the Mac app: a new tab there is the browser, which is not signed in; "Öffnen mit" stands above.
    box.innerHTML = `<iframe class="fp-frame" src="${url}" title="${name}"></iframe>${thumbnail ? '' : `<p class="chat-link fp-note">${t('Siehst du das PDF nicht?', 'Do you not see the PDF?')} <a href="${url}" target="_blank" rel="noopener">${t('In neuem Tab öffnen', 'Open in a new tab')}</a></p>`}`;
    const frame = box.querySelector('iframe'), first = prefix(url, 1);
    // After a click into the PDF the keys go to the frame's own document: Escape still closes the window. A viewer that
    // lets nobody in (Chrome's) keeps its keys.
    frame.addEventListener('load', () => {
      try {
        frame.contentWindow.addEventListener('keydown', event => {
          if (event.key !== 'Escape' || event.defaultPrevented) return;
          event.preventDefault();
          frame.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        });
      } catch {}
    });
    loadsIn(box, frame, first); // no browser says "load" for a PDF in a frame: the first byte from the server ends the wait
    // A file that is gone or not reachable: the frame would show the server's raw answer.
    first.catch(() => { if (frame.isConnected) { box.innerHTML = cardHtml(file, t('Die Datei wurde nicht geladen.', 'The file was not loaded.')); box.className = 'chat-preview fp-none'; } });
    return;
  }
  if (kind === 'html') { page.running = runPage(box, file, page); return; }
  if (kind === 'office') {
    if (thumbnail && OFFICE.has(extensionOf(file.name))) { // the Mac app judges by extension only: no fetch for a file it would refuse
      box.setAttribute('aria-busy', 'true');
      box.innerHTML = loadingLine();
      try {
        const source = await thumbnail();
        box.innerHTML = `<img src="${source}" alt="${name}">`;
        box.className = 'chat-preview fp-image fp-thumbnail';
      } catch (error) { // the Mac app's own message (a password on the server, too big, gone) tells more than the general sentence
        box.innerHTML = typeof error === 'string' && error ? cardHtml(file, /[.!?…]$/.test(error.trim()) ? error.trim() : `${error.trim()}.`) : noPreviewCard(file);
        box.className = 'chat-preview fp-none';
      }
      box.removeAttribute('aria-busy');
      return;
    }
    box.innerHTML = noPreviewCard(file);
    return;
  }
  if (kind === 'none') { box.innerHTML = noPreviewCard(file); return; }
  box.setAttribute('aria-busy', 'true');
  box.innerHTML = loadingLine();
  try {
    const text = decodeText(await (await prefix(url, TEXT_PREVIEW_BYTES)).arrayBuffer()), cutNote = file.size > TEXT_PREVIEW_BYTES ? note(t('Nur der Anfang (1 MB) ist zu sehen. Die ganze Datei lädst du herunter.', 'Only the first 1 MB is shown. Download the file to see all of it.')) : '';
    if (kind === 'link') {
      const site = shortcut(text);
      box.innerHTML = site ? cardHtml(file, site.href, `<a class="btn" target="_blank" rel="noopener noreferrer" href="${esc(site.href)}">${t('Link öffnen', 'Open link')} ${svg('external', 14)}</a>`) : noPreviewCard(file);
    } else if (kind === 'markdown') box.innerHTML = `<div class="fp-markdown">${markdownHtml(text)}</div>${cutNote}`;
    else if (kind === 'csv' || kind === 'tsv') {
      const { rows, cut } = tableRows(text, kind), [head = [], ...body] = rows;
      box.innerHTML = `<div class="fp-table-wrap" tabindex="0" role="region" aria-label="${name}"><table class="fp-table"><thead><tr>${head.map(cell => `<th scope="col">${esc(cell)}</th>`).join('')}</tr></thead><tbody>${body.map(row => `<tr>${row.map(cell => `<td>${esc(cell)}</td>`).join('')}</tr>`).join('')}</tbody></table></div>${cut ? note(t(`Nur die ersten ${CSV_MAX_ROWS} Zeilen und ${CSV_MAX_COLUMNS} Spalten sind zu sehen. Die ganze Datei lädst du herunter.`, `Only the first ${CSV_MAX_ROWS} rows and ${CSV_MAX_COLUMNS} columns are shown. Download the file to see all of it.`)) : cutNote}`;
    } else {
      const language = languageOf(file, kind), shown = kind === 'json' && file.size <= TEXT_PREVIEW_BYTES ? prettyJson(text) : text;
      const colours = shown.length > HIGHLIGHT_BYTES && language !== 'diff' ? '' : language; // a diff only colours whole lines: cheap at any size
      box.innerHTML = `${codeBlockHtml({ code: shown, language: colours, label: language || t('Text', 'Text'), prose: extensionOf(file.name) === 'txt' && isText(shown, language) })}${cutNote}`;
      box.addEventListener('click', event => handleCodeBlockClick(event, () => {})); // the copy button of the code block
    }
  } catch {
    box.innerHTML = note(t('Die Vorschau konnte nicht geladen werden.', 'The preview could not be loaded.'));
  }
  box.removeAttribute('aria-busy');
}

const arrowSkip = 'input, textarea, select, [contenteditable="true"], .cp-track, [role="slider"], video, audio, .code-block, .fp-table-wrap, .popover';

/**
 * Opens the preview window. `files` are the files to leaf through (left and right arrow keys, or the two buttons), `index` the first one.
 * `native` (the Mac app only): { invoke } runs an app command. It adds "Öffnen mit" and the macOS thumbnail for office files.
 */
export function openFilePreview({ files, index = 0, native = null } = {}) {
  const list = (files || []).filter(Boolean);
  if (!list.length) return null;
  let at = Math.min(Math.max(index, 0), list.length - 1), menu = null, gone = false, page = {}, turn = 0; // `turn` counts what changed under a slow "Öffnen mit"
  const many = list.length > 1;
  const foot = `<span class="fp-caption"><span data-fp-name></span><span data-fp-size></span><span data-fp-missing role="status"></span></span>${many ? `<span class="fp-pager"><button type="button" class="round glass" data-fp="prev" aria-label="${t('Vorherige Datei', 'Previous file')}">${svg('chevl', 16)}</button><span class="chat-link" data-fp-count aria-live="polite"></span><button type="button" class="round glass" data-fp="next" aria-label="${t('Nächste Datei', 'Next file')}">${svg('chevr', 16)}</button></span>` : ''}`;
  // A slim bar: the kind's icon and the name at the left, "Öffnen mit", download and close at the right. Under the content the
  // full name with the size, and the two buttons to leaf through the files.
  // A page (HTML) can also start again and fill the screen; an iPhone has no full screen for pages, the preview fills it already.
  const pageButton = (name, icon, label) => `<button type="button" class="fp-download" data-fp-page="${name}" aria-label="${label}" title="${label}" hidden>${svg(icon, 16)}</button>`;
  const fullOn = () => document.fullscreenElement || document.webkitFullscreenElement;
  const canFill = document.fullscreenEnabled || document.webkitFullscreenEnabled;
  const head = `<span class="fp-actions">${pageButton('restart', 'reload', t('Neu laden', 'Reload'))}${canFill ? pageButton('full', 'expand', t('Vollbild', 'Full screen')) : ''}${native ? `<button type="button" class="btn" data-fp="open-with" aria-haspopup="menu" aria-expanded="false">${t('Öffnen mit', 'Open with')} ${svg('chevd', 14)}</button>` : ''}<a class="fp-download" data-fp-download aria-label="${t('Herunterladen', 'Download')}" title="${t('Herunterladen', 'Download')}">${svg('cloudDownload', 16)}</a></span>`;
  const dialog = modal({ title: list[at].name, layerClass: 'chat-modal fp-layer', className: 'chat-media-dialog fp-dialog', body: '<div class="chat-preview" aria-busy="true"></div>', foot, onClose: () => { gone = true; menu?.close?.(); page.running?.stop(); document.removeEventListener('fullscreenchange', filled); document.removeEventListener('webkitfullscreenchange', filled); } });
  const { card, layer } = dialog;
  card.querySelector('.dialog-header [data-close]')?.insertAdjacentHTML('beforebegin', head);
  card.querySelector('.dialog-header h2')?.insertAdjacentHTML('beforebegin', '<span class="fp-kind" aria-hidden="true"></span>');
  let box = card.querySelector('.chat-preview');
  // The whole window goes full screen, not the page alone: the bar with the close button stays, and no page can pass for another app.
  let leftFull = -Infinity;
  const leaveFull = () => (document.exitFullscreen || document.webkitExitFullscreen).call(document);
  function filled() {
    const on = !!fullOn(), button = card.querySelector('[data-fp-page="full"]');
    if (!on) leftFull = performance.now();
    menu?.close?.(); // it was placed for the other size, and not every window says resize here
    if (!button) return;
    button.title = on ? t('Vollbild beenden', 'Leave full screen') : t('Vollbild', 'Full screen');
    button.setAttribute('aria-label', button.title);
  }
  document.addEventListener('fullscreenchange', filled); document.addEventListener('webkitfullscreenchange', filled);
  // Escape in full screen only ends that. Browsers differ in who hears the key, before or after the change.
  const endsFull = () => { if (fullOn()) { leaveFull(); return true; } return performance.now() - leftFull < 400; };
  layer.addEventListener('keydown', event => { if (event.key === 'Escape' && endsFull()) { event.preventDefault(); event.stopImmediatePropagation(); } }, true);
  const title = card.querySelector('h2');
  const render = () => {
    const file = list[at];
    title.textContent = file.name; title.title = file.name;
    card.classList.toggle('chat-text-dialog', ['text', 'markdown', 'csv', 'tsv', 'json'].includes(previewKind(file)));
    card.querySelector('[data-fp-size]').textContent = fileSizeLabel(file.size || 0);
    card.querySelector('[data-fp-name]').textContent = file.name;
    card.querySelector('.fp-kind').innerHTML = svg(fileStyle(file, previewKind(file), extensionOf(file.name))[1], 16);
    const link = card.querySelector('[data-fp-download]');
    link.href = urlOf(file); link.setAttribute('download', file.name);
    const count = card.querySelector('[data-fp-count]'); if (count) count.textContent = `${at + 1} / ${list.length}`;
    const isPage = previewKind(file) === 'html';
    for (const button of card.querySelectorAll('[data-fp-page]')) button.hidden = !isPage;
    card.querySelector('[data-fp-missing]').textContent = '';
    page.running?.stop();
    const mine = {
      onEscape: () => { if (!gone && page === mine && !endsFull()) dialog.close(false); },
      onMissing: () => { if (page === mine) card.querySelector('[data-fp-missing]').textContent = t('Ein Teil fehlt: Die Vorschau lädt nichts aus dem Internet und keine anderen Dateien.', 'A part is missing: the preview loads nothing from the internet and no other files.'); },
    };
    page = mine;
    const hadFocus = box.contains(document.activeElement);
    const fresh = document.createElement('div'); // a new box per file: a slow load of the file before cannot write into this one, and old listeners go away
    fresh.className = 'chat-preview'; fresh.setAttribute('aria-busy', 'true');
    box.replaceWith(fresh); box = fresh;
    if (hadFocus) card.focus({ preventScroll: true });
    fillPreview(fresh, file, { page, ...(native ? { thumbnail: () => thumbnailOf(native, file) } : {}) });
  };
  const go = step => { menu?.close?.(); turn++; card.querySelector('[data-fp="open-with"]')?.removeAttribute('aria-busy'); // a slow "Öffnen mit" of the file before must not block this one
    at = (at + step + list.length) % list.length; render(); };
  layer.addEventListener('keydown', event => {
    if (!many || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    if (event.target.closest?.(arrowSkip)) return;
    event.preventDefault();
    if (page.running?.focus()) return; // the arrows steer the game; the two buttons below leaf on
    go(event.key === 'ArrowRight' ? 1 : -1);
  });
  layer.addEventListener('click', event => {
    const action = event.target.closest('[data-fp-page]')?.dataset.fpPage;
    if (action === 'restart') render();
    else if (action === 'full') {
      if (fullOn()) leaveFull(); else Promise.resolve((card.requestFullscreen || card.webkitRequestFullscreen).call(card)).catch(() => {});
      page.running?.focus();
    }
  });
  layer.addEventListener('click', async event => {
    const button = event.target.closest('[data-fp]');
    if (!button || !layer.contains(button)) return;
    if (button.dataset.fp === 'prev') go(-1);
    else if (button.dataset.fp === 'next') go(1);
    else if (button.dataset.fp === 'open-with') {
      if (button.getAttribute('aria-busy') === 'true') return; // a second click while the file is still being fetched
      const again = menu?.open; // a second press on the button closes the menu, like every menu button in the app
      menu?.close?.(); menu = null;
      if (again) return;
      const file = list[at], mine = ++turn;
      button.setAttribute('aria-busy', 'true');
      const slow = setTimeout(() => { if (mine === turn) button.dataset.slow = 'true'; }, 400); // dim only when it takes noticeably long
      const current = () => !gone && mine === turn && list[at] === file; // still the same file in the same open window
      const opened = await openWithMenu(button, native, file, current, appsOf(file));
      clearTimeout(slow);
      if (mine === turn) { button.removeAttribute('aria-busy'); delete button.dataset.slow; }
      if (current()) menu = opened; else opened?.close?.();
    }
  });
  // The Mac app fetches the file and its apps once per file, already when the pointer or the focus reaches "Öffnen mit":
  // the menu then opens at once instead of after a wait.
  const apps = new Map();
  const appsOf = file => {
    if (!apps.has(file.id)) {
      const asked = native.invoke('file_open_with_apps', { id: String(file.id) });
      asked.catch(() => apps.delete(file.id)); // a failure is asked again on the next try
      apps.set(file.id, asked);
    }
    return apps.get(file.id);
  };
  if (native) for (const type of ['pointerenter', 'focusin']) card.querySelector('[data-fp="open-with"]')?.addEventListener(type, () => appsOf(list[at]));
  card.tabIndex = -1;
  render();
  if (!layer.contains(document.activeElement)) card.focus({ preventScroll: true }); // the arrow keys are heard inside the window
  return dialog;
}

/** The macOS thumbnail of a file as a data: URL (the page's CSP allows data: for pictures, not blob:). */
async function thumbnailOf(native, file) {
  const bytes = await native.invoke('file_thumbnail', { id: String(file.id) });
  const blob = new Blob([bytes instanceof ArrayBuffer ? bytes : new Uint8Array(bytes)], { type: 'image/png' });
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.addEventListener('load', () => resolve(String(reader.result)));
    reader.addEventListener('error', () => reject(reader.error));
    reader.readAsDataURL(blob);
  });
}

/** The app's own message (a German sentence from the Rust side) when there is one, else the general text. */
const reason = (error, fallback) => typeof error === 'string' && error.trim() ? error : fallback;

/** "Öffnen mit ▾": the apps macOS knows for this file (the default one first), then "Im Finder zeigen". Only ids and paths from the app's own list go back. */
async function openWithMenu(button, native, file, current = () => true, asked = native.invoke('file_open_with_apps', { id: String(file.id) })) {
  const mark = open => button.setAttribute('aria-expanded', String(open));
  let answer;
  try { answer = await asked; }
  catch (error) { if (current()) native.toast?.(reason(error, t('Die Datei konnte nicht für „Öffnen mit“ geladen werden.', 'The file could not be prepared for "Open with".')), true); console.warn(error); return null; }
  if (!current()) return null; // the window closed or the file changed while the app fetched it: no menu for the wrong file
  const apps = Array.isArray(answer?.apps) ? answer.apps : [];
  // Only apps that are really installed come from the Mac app, each with its own icon (a PNG data: URL checked on the Rust side).
  const appIcon = app => /^data:image\/png;base64,[A-Za-z0-9+/=]+$/.test(app.icon || '') ? `<img class="fp-app-icon" src="${app.icon}" alt="" width="16" height="16">` : 'file';
  const items = [
    ...apps.map((app, i) => ({ id: `app:${i}`, icon: appIcon(app), label: app.default ? `${app.name} ${t('(Standard)', '(default)')}` : app.name })),
    ...(apps.length ? [{ type: 'separator' }] : []),
    { id: 'finder', icon: 'folder', label: t('Im Finder zeigen', 'Show in Finder') },
  ];
  // The note is a section title, not a greyed-out row that looks clickable but does not react.
  if (!apps.length) items.unshift({ type: 'section', title: answer?.blocked ? t('Diese Dateiart öffnest du nur im Finder.', 'Open this kind of file in Finder only.') : t('Keine passende App gefunden', 'No matching app found'), items: [] });
  items.push({ type: 'section', title: t('Änderungen landen in einer Kopie auf diesem Mac.', 'Changes go to a copy on this Mac.'), items: [] });
  mark(true);
  return openContextMenu(button, {
    items, label: t('Öffnen mit', 'Open with'), placement: 'top end',
    onClose: () => mark(false),
    onAction: async key => {
      const app = key === 'finder' ? 'finder' : apps[Number(String(key).slice(4))]?.path;
      if (!app) return;
      try { await native.invoke('file_open_with', { id: String(file.id), app }); }
      catch (error) { native.toast?.(reason(error, t('Die Datei konnte nicht geöffnet werden.', 'The file could not be opened.')), true); console.warn(error); }
    },
  });
}
