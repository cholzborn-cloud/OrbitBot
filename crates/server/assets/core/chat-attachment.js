// HeroUI Chat Attachment (ADR 19): attachment previews in messages and in the composer, plus the
// composer file input (picker + drag and drop).
//   chatAttachmentHtml(file) / createChatAttachment(file)        one attachment (media thumbnail or file card)
//   chatAttachmentGroupHtml(files, opts) / createChatAttachmentGroup(opts)   the wrapping row
//   createChatAttachmentInput({ onFilesSelected, accept, multiple, disabled, directory })  hidden picker + bindTrigger / bindDropzone
//   groupPickedFolder(files), readDroppedItems(dataTransfer), prepareFolder(folder)  folders (ADR 27): picked, dropped, checked
//   inferChatAttachmentFileKind(mimeType, name), inferChatAttachmentMediaType(mimeType, name), formatChatAttachmentSize(bytes)
// File options: { id, name, size, mimeType, mediaType, src (preview URL), href + download (root becomes a
//   link), open (root becomes a button: onOpen / data attrs), removable, onRemove, pending, error, attrs }.
import { svg } from './icons.js';
import { t } from './i18n.js';
import { pressStates } from './popover.js';
import { closeButton, esc, loadingRing, reducedMotion } from './ui.js';
import { bindFileDrop, formatBytes, matchesAccept } from './drop-zone.js';

export const FOLDER_TYPE = 'inode/directory';

// Gravity UI file icons via core/icons.js.
const FILE_ICON_NAMES = {
  pdf: 'fileText',
  document: 'fileText',
  archive: 'fileArchive',
  spreadsheet: 'fileSheet',
  code: 'fileCode',
  audio: 'fileAudio',
  video: 'fileVideo',
  image: 'image',
  folder: 'folder',
  generic: 'file',
};
const fileIcon = kind => svg(FILE_ICON_NAMES[kind] || 'file', 20);
const SPINNER = `<span class="chat-attachment__spinner" data-slot="chat-attachment-spinner">${loadingRing(20)}</span>`;

const EXT = {
  pdf: ['pdf'],
  archive: ['zip', 'rar', '7z', 'tar', 'gz', 'tgz', 'bz2', 'xz', 'dmg'],
  spreadsheet: ['xls', 'xlsx', 'csv', 'tsv', 'numbers', 'ods'],
  document: ['doc', 'docx', 'txt', 'md', 'rtf', 'pages', 'odt', 'ppt', 'pptx', 'key'],
  code: ['js', 'mjs', 'ts', 'tsx', 'jsx', 'json', 'rs', 'py', 'rb', 'go', 'java', 'c', 'h', 'cpp', 'cs', 'swift', 'kt', 'sh', 'html', 'css', 'scss', 'yml', 'yaml', 'toml', 'xml', 'sql', 'php', 'vue', 'svelte'],
  audio: ['mp3', 'wav', 'm4a', 'aac', 'ogg', 'flac', 'opus'],
  video: ['mp4', 'mov', 'webm', 'mkv', 'avi', 'm4v'],
  image: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'avif', 'heic', 'bmp', 'ico'],
};
const extOf = name => (/\.([a-z0-9]+)$/i.exec(String(name || ''))?.[1] || '').toLowerCase();

/** The icon kind: folder | pdf | archive | spreadsheet | document | code | audio | video | image | generic. */
export function inferChatAttachmentFileKind(mimeType = '', name = '') {
  const type = String(mimeType || '').toLowerCase(), ext = extOf(name);
  if (type === FOLDER_TYPE) return 'folder';
  if (type === 'application/pdf') return 'pdf';
  if (/zip|compressed|x-tar|gzip|x-7z|x-rar|diskimage/.test(type)) return 'archive';
  if (/spreadsheet|ms-excel|text\/csv|tab-separated/.test(type)) return 'spreadsheet';
  if (/wordprocessing|msword|presentation|powerpoint|rtf|opendocument\.text/.test(type)) return 'document';
  for (const kind of ['audio', 'video', 'image']) if (type.startsWith(`${kind}/`)) return kind;
  const byExt = Object.entries(EXT).find(([, list]) => list.includes(ext))?.[0];
  if (byExt) return byExt;
  if (/javascript|typescript|json|xml|x-sh|x-python|x-rust/.test(type)) return 'code';
  if (type.startsWith('text/')) return 'document';
  return 'generic';
}

/** HeroUI media type: image | video | audio | document | unknown. */
export function inferChatAttachmentMediaType(mimeType = '', name = '') {
  const kind = inferChatAttachmentFileKind(mimeType, name);
  if (kind === 'image' || kind === 'video' || kind === 'audio') return kind;
  if (kind === 'pdf' || kind === 'document' || kind === 'archive') return 'document';
  return 'unknown';
}

/** Bytes -> 'B' / 'KB' / 'MB' / 'GB' ('' without a size). */
export const formatChatAttachmentSize = bytes => (bytes == null ? '' : formatBytes(bytes));

const attrsHtml = attrs => Object.entries(attrs || {}).filter(([, v]) => v != null && v !== false).map(([k, v]) => (v === true ? ` ${esc(k)}` : ` ${esc(k)}="${esc(v)}"`)).join('');

/**
 * One attachment as markup. Media (image / video with `src`) renders a square thumbnail, everything
 * else a file card. Root element: <a> with `href`, <button> with `open: true`, else <div>.
 * `attrs` adds attributes to the root (e.g. { 'data-preview': id }), `removeAttrs` to the remove button
 * (e.g. { 'data-remove-file': localId }).
 */
export function chatAttachmentHtml(file = {}) {
  const { name = '', size, mimeType = '', src = '', href = '', download, open = false, removable = false, pending = false, error = '', meta = '', attrs, removeAttrs, removeLabel, nameAttrs } = file;
  const mediaType = file.mediaType || inferChatAttachmentMediaType(mimeType, name);
  const kind = inferChatAttachmentFileKind(mimeType, name);
  const variant = src && (mediaType === 'image' || mediaType === 'video') && !error ? 'media' : 'file';
  const tag = href && !removable ? 'a' : open && !removable ? 'button' : 'div';
  const preview = variant === 'media'
    ? (mediaType === 'video'
      ? `<video class="chat-attachment__preview-video" data-slot="chat-attachment-preview-video" src="${esc(src)}#t=0.1" muted playsinline preload="metadata"></video>`
      : `<img class="chat-attachment__preview-image" data-slot="chat-attachment-preview-image" src="${esc(src)}" alt="" loading="lazy" draggable="false">`)
    : `<span class="chat-attachment__icon" data-slot="chat-attachment-icon">${fileIcon(kind)}</span>`;
  const sizeText = error || meta || formatChatAttachmentSize(size); // `meta` is a ready line, e.g. a folder's "3 Dateien · 12 KB"
  const label = [name, sizeText].filter(Boolean).join(', ');
  const root = [
    ` class="chat-attachment" data-slot="chat-attachment" data-variant="${variant}" data-media-type="${esc(mediaType)}"`,
    pending ? ' data-pending="true" aria-busy="true"' : '', error ? ' data-invalid="true"' : '',
    tag === 'a' ? ` href="${esc(href)}"${download != null ? ` download="${esc(download === true ? name : download)}"` : ''}` : '',
    tag === 'button' ? ' type="button"' : '',
    tag === 'div' ? ' role="group"' : '',
    ` aria-label="${esc(label)}"`, ` title="${esc(error || name)}"`, attrsHtml(attrs),
  ].join('');
  const remove = removable ? closeButton({ label: removeLabel || `${name} ${t('entfernen', 'remove')}`, className: 'chat-attachment__remove', attrs: `data-slot="chat-attachment-remove"${attrsHtml(removeAttrs)}`, small: true }) : '';
  return `<${tag}${root}><span class="chat-attachment__preview" data-slot="chat-attachment-preview">${pending && variant === 'file' ? SPINNER : preview}${pending && variant === 'media' ? SPINNER : ''}</span><span class="chat-attachment__info" data-slot="chat-attachment-info">${nameAttrs ? `<button type="button" class="chat-attachment__name" data-slot="chat-attachment-name"${attrsHtml(nameAttrs)}>${esc(name)}</button>` : `<span class="chat-attachment__name" data-slot="chat-attachment-name">${esc(name)}</span>`}${sizeText ? `<span class="chat-attachment__size" data-slot="chat-attachment-size">${esc(sizeText)}</span>` : ''}</span>${remove}</${tag}>`;
}

const fromHtml = markup => { const tpl = document.createElement('template'); tpl.innerHTML = markup; return tpl.content.firstElementChild; };

/** One attachment element. Extra options: onRemove(file, event), onOpen(file, event). Returns the element (with .destroy()). */
export function createChatAttachment(file = {}) {
  const el = fromHtml(chatAttachmentHtml({ ...file, open: file.open || !!file.onOpen }));
  const cleanups = [];
  const remove = el.querySelector('.chat-attachment__remove');
  if (remove) {
    cleanups.push(pressStates(remove));
    const onClick = event => { event.stopPropagation(); file.onRemove?.(file, event); };
    remove.addEventListener('click', onClick);
    cleanups.push(() => remove.removeEventListener('click', onClick));
  }
  if (el.tagName !== 'DIV') cleanups.push(pressStates(el));
  if (file.onOpen) { const onClick = event => file.onOpen(file, event); el.addEventListener('click', onClick); cleanups.push(() => el.removeEventListener('click', onClick)); }
  el.destroy = () => { for (const fn of cleanups) fn(); };
  return el;
}

/** The group markup: a wrapping row of attachments. Options: label (aria-label). */
export const chatAttachmentGroupHtml = (files = [], { label = t('Anhänge', 'Attachments') } = {}) =>
  `<div class="chat-attachment-group" data-slot="chat-attachment-group" role="list" aria-label="${esc(label)}">${files.map(file => chatAttachmentHtml(file).replace(/^<(\w+)/, '<$1 role="listitem"').replace(/ role="group"/, '')).join('')}</div>`;

/**
 * A live group. Options: items (file options; each needs a stable `id`), label, onRemove(file), onOpen(file).
 * New items pop in once; setItems() keeps unchanged rows. Returns { el, setItems(items), destroy() }.
 */
export function createChatAttachmentGroup({ items = [], label = t('Anhänge', 'Attachments'), onRemove, onOpen } = {}) {
  const el = fromHtml(chatAttachmentGroupHtml([], { label }));
  const rows = new Map();
  const keyOf = item => JSON.stringify([item.name, item.size, item.src, item.pending, item.error, item.mimeType, item.meta]);
  function setItems(next = []) {
    const reduced = reducedMotion() || !!el.closest('[data-reduce-motion="true"]');
    const seen = new Set();
    let anchor = null;
    for (const item of next) {
      const id = String(item.id ?? item.name);
      seen.add(id);
      const old = rows.get(id);
      let row = old?.el;
      if (!old || old.key !== keyOf(item)) {
        row = createChatAttachment({ ...item, removable: item.removable ?? !!onRemove, onRemove: item.onRemove || onRemove, onOpen: item.onOpen || onOpen });
        row.setAttribute('role', 'listitem');
        if (old) { old.el.destroy(); old.el.replaceWith(row); }
        else if (el.isConnected && !reduced) { row.dataset.entering = 'true'; row.addEventListener('animationend', () => delete row.dataset.entering, { once: true }); }
        rows.set(id, { el: row, key: keyOf(item) });
      }
      if (anchor ? anchor.nextElementSibling !== row : el.firstElementChild !== row) (anchor ? anchor.after(row) : el.prepend(row));
      anchor = row;
    }
    for (const [id, row] of rows) if (!seen.has(id)) { row.el.destroy(); row.el.remove(); rows.delete(id); }
  }
  setItems(items);
  return { el, setItems, destroy() { for (const row of rows.values()) row.el.destroy(); rows.clear(); } };
}

/**
 * The composer file input: a hidden <input type=file> plus helpers to wire any trigger and any drop area.
 * Options: onFilesSelected(files), accept, multiple (true), disabled, onReject(files), directory (a folder picker:
 * `webkitdirectory`; the files carry `webkitRelativePath`).
 * Returns { input, open(), bindTrigger(el), bindDropzone(el), setDisabled(bool), destroy() }.
 * Append `input` anywhere in the document (it is display: none).
 */
export function createChatAttachmentInput({ onFilesSelected, accept = '', multiple = true, disabled = false, onReject, onEmpty, directory = false } = {}) {
  const input = document.createElement('input');
  input.type = 'file';
  input.className = 'chat-attachment-input__file-input';
  input.dataset.slot = 'chat-attachment-input';
  if (accept) input.accept = accept;
  input.multiple = multiple;
  if (directory) input.webkitdirectory = true;
  input.tabIndex = -1;
  let off = !!disabled;
  const cleanups = [];
  const deliver = files => {
    const list = [...files];
    const ok = list.filter(file => matchesAccept(file, accept)), wrong = list.filter(file => !ok.includes(file));
    if (wrong.length) onReject?.(wrong);
    const picked = multiple ? ok : ok.slice(0, 1);
    if (picked.length) onFilesSelected?.(picked); else if (!list.length) onEmpty?.();
  };
  const onChange = () => { deliver(input.files); input.value = ''; };
  input.addEventListener('change', onChange);
  cleanups.push(() => { input.removeEventListener('change', onChange); input.remove(); });
  const open = () => { if (!off) input.click(); };
  return {
    input, open,
    bindTrigger(trigger) {
      trigger.setAttribute('aria-haspopup', 'dialog');
      const onClick = event => { event.preventDefault(); open(); };
      trigger.addEventListener('click', onClick);
      const unpress = pressStates(trigger);
      const undo = () => { trigger.removeEventListener('click', onClick); unpress(); };
      cleanups.push(undo);
      return undo;
    },
    bindDropzone(target) {
      const undo = bindFileDrop(target, { disabled: () => off, onDrop: (ok, wrong) => deliver([...ok, ...wrong]) });
      cleanups.push(undo);
      return undo;
    },
    setDisabled(value) { off = !!value; input.disabled = off; },
    destroy() { for (const fn of cleanups.splice(0)) fn(); },
  };
}

// ------------------------------------------------------------------ folders (ADR 27)

export const FOLDER_LIMITS = { files: 1000, bytes: 500 * 1024 ** 2, file: 25 * 1024 ** 2, depth: 32, segment: 200, name: 255, path: 1024 };
/** Left out of a folder: version history, dependencies, system litter and the .env files that hold credentials. */
export const SKIP = ['.git', 'node_modules', '.DS_Store', '__MACOSX', 'Thumbs.db', '.env'];
const skippedSegment = segment => SKIP.includes(segment) || segment.startsWith('.env.');
/** Whether a path inside a folder ('src/.git/config') holds a part that is left out. */
export const isSkippedPath = path => String(path).split('/').some(skippedSegment);
/** A plain relative path the server accepts (see docs/api.md, Attachments). */
export function isPlainPath(path) {
  const parts = String(path).split('/');
  return !!path && new TextEncoder().encode(path).length <= FOLDER_LIMITS.path && parts.length <= FOLDER_LIMITS.depth
    && parts.every(part => part && part !== '.' && part !== '..' && [...part].length <= FOLDER_LIMITS.segment && new TextEncoder().encode(part).length <= FOLDER_LIMITS.name && ![...part].some(char => char === '\\' || char.codePointAt(0) < 32 || (char.codePointAt(0) >= 127 && char.codePointAt(0) < 160)))
    && !/^[A-Za-z]:$/.test(parts[0]);
}

/**
 * The files of a folder picker (`webkitdirectory`) as folders: [{ name, entries: [{ path, file }] }]. `path` is
 * relative to the folder, `name` the first part of `webkitRelativePath`. Files of other shape (no relative path) are ignored.
 */
export function groupPickedFolder(files) {
  const folders = new Map();
  for (const file of files || []) {
    const [name, ...rest] = String(file.webkitRelativePath || '').split('/');
    if (!name || !rest.length) continue;
    if (!folders.has(name)) folders.set(name, { name, entries: [] });
    folders.get(name).entries.push({ path: rest.join('/'), file });
  }
  return [...folders.values()];
}

const readBatch = reader => new Promise((resolve, reject) => reader.readEntries(resolve, reject));
const fileOf = entry => new Promise((resolve, reject) => entry.file(resolve, reject));
// readEntries gives at most about 100 entries per call (Chrome, Safari): ask again until a call comes back empty.
// Litter is left out while walking (a node_modules with ten thousand files is never read) and the walk stops at one
// file more than a folder may hold: prepareFolder then reports "too many" without the rest being read.
// What cannot be read (a subfolder of another user, a file that is gone) is left out and counted; the rest still arrives.
async function walk(directory, prefix, into, left) {
  const reader = directory.createReader(), next = () => readBatch(reader).catch(() => { left.count += 1; return []; });
  for (let batch = await next(); batch.length; batch = await next()) {
    for (const entry of batch) {
      if (into.length > FOLDER_LIMITS.files) { left.stopped = true; return; }
      if (skippedSegment(entry.name)) { left.count += 1; continue; }
      if (entry.isDirectory) await walk(entry, `${prefix}${entry.name}/`, into, left);
      else if (entry.isFile) {
        const file = await fileOf(entry).catch(() => null);
        if (file) into.push({ path: `${prefix}${entry.name}`, file }); else left.count += 1;
      }
    }
  }
}

/**
 * What a drop carries: { files, folders }. The entries must be taken from the DataTransfer synchronously (it is empty
 * after the first `await`), so call this inside the drop handler. A folder in `dataTransfer.files` is a fake 0-byte file;
 * it is replaced by the folder read through `webkitGetAsEntry`. Without that API only the plain files are returned.
 */
export async function readDroppedItems(dataTransfer) {
  const items = [...(dataTransfer?.items || [])].filter(item => item.kind === 'file');
  const taken = items.map(item => ({ entry: item.webkitGetAsEntry?.() || null, file: item.getAsFile?.() || null }));
  if (!taken.length) return { files: [...(dataTransfer?.files || [])], folders: [] };
  const files = [], folders = [];
  for (const { entry, file } of taken) {
    if (entry?.isDirectory) {
      const found = [], left = { count: 0 };
      await walk(entry, '', found, left);
      folders.push({ name: entry.name, entries: found, skipped: left.count, stopped: left.stopped });
    } else if (file) files.push(file);
  }
  return { files, folders };
}

/**
 * Checks a folder before it is sent. Returns { name, entries (the files to send), size, skipped (left out as litter, secrets,
 * odd paths or unreadable), tooBig (files over 25 MB), error ('' or a German sentence: nothing to send, over 1000 files, over 500 MB) }.
 */
export function prepareFolder(folder) {
  const name = folder.name;
  const all = folder.entries || [];
  const kept = all.filter(({ path }) => !isSkippedPath(path) && isPlainPath(path));
  const big = kept.filter(({ file }) => file.size > FOLDER_LIMITS.file);
  const entries = kept.filter(({ file }) => file.size <= FOLDER_LIMITS.file);
  const size = entries.reduce((sum, { file }) => sum + file.size, 0);
  let error = '';
  if (!entries.length && !folder.stopped) error = t(`Im Ordner „${name}“ ist keine Datei, die gesendet werden kann.`, `The folder “${name}” has no file that can be sent.`);
  else if (folder.stopped || entries.length > FOLDER_LIMITS.files) error = t(`Der Ordner „${name}“ hat mehr als ${FOLDER_LIMITS.files} Dateien. Wähle einen kleineren Ordner.`, `The folder “${name}” has more than ${FOLDER_LIMITS.files} files. Choose a smaller folder.`);
  else if (size > FOLDER_LIMITS.bytes) error = t(`Der Ordner „${name}“ ist größer als 500 MB. Wähle einen kleineren Ordner.`, `The folder “${name}” is larger than 500 MB. Choose a smaller folder.`);
  return { name, entries, size, skipped: all.length - kept.length + (folder.skipped || 0), tooBig: big.length, error };
}

/** The line under a folder's name: "12 Dateien · 3,4 MB". */
export const folderMeta = (files, size) => [t(`${files} ${files === 1 ? 'Datei' : 'Dateien'}`, `${files} ${files === 1 ? 'file' : 'files'}`), formatChatAttachmentSize(size)].filter(Boolean).join(' · ');
