// HeroUI Drop Zone (ADR 19): drag-and-drop file upload with type filter, size limit and file list.
//   createDropZone({ label, description, onDrop, ... })  -> { el, area, input, list, open, setFiles, setDisabled, destroy }
//   dropZoneHtml({...}) / fileItemHtml(file) / fileFormatIconHtml(format, color)  markup for templates
//   bindFileDrop(target, { onDrop, accept, disabled })  drop behaviour for ANY element (the chat feed,
//     a composer): sets data-drop-target="true" while files hover, filters by accept, returns a cleanup.
//   matchesAccept(file, accept), formatFormat(name) helpers.
// File objects for the list: { id, name, size, format?, color?, status?: 'uploading'|'complete'|'failed',
//   progress? (0..100), meta? (text instead of the status line), error? (text) }.
import { svg } from './icons.js';
import { t } from './i18n.js';
import { pressStates, isKeyboardModality } from './popover.js';
import { esc, reducedMotion } from './ui.js';

// Gravity UI icons via core/icons.js.
const ICON_MAP = { 'cloud-upload': 'cloudUpload', 'circle-check': 'circleCheck', 'circle-x': 'circleX' };
const icon = (name, size = 16, attrs = '') => {
  const markup = svg(ICON_MAP[name] || name, size);
  return attrs ? markup.replace('<svg ', `<svg${attrs} `) : markup;
};
// Status marks: a filled circle with a cut-out check / cross (Gravity UI, MIT).
const statusMark = kind => svg(kind === 'complete' ? 'circleCheckFill' : 'circleXFill', 12);

// ------------------------------------------------------------------ helpers

const FORMAT_COLORS = {
  red: ['pdf', 'ppt', 'pptx', 'key'],
  green: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'heic', 'avif', 'bmp', 'ico', 'csv', 'xls', 'xlsx', 'numbers'],
  blue: ['doc', 'docx', 'txt', 'md', 'rtf', 'pages', 'odt', 'json', 'js', 'ts', 'tsx', 'rs', 'py', 'html', 'css'],
  purple: ['mp4', 'mov', 'webm', 'mkv', 'avi', 'mp3', 'wav', 'm4a', 'ogg', 'flac'],
  orange: ['zip', 'rar', '7z', 'tar', 'gz', 'tgz', 'dmg'],
};
/** 'Report.final.PDF' -> 'PDF' (max 4 letters, '' without an extension). */
export const formatFormat = name => { const m = /\.([a-z0-9]{1,8})$/i.exec(String(name || '')); return m ? m[1].slice(0, 4).toUpperCase() : ''; };
/** Badge colour for a format label: red | green | blue | purple | orange | gray. */
export const formatColor = format => Object.entries(FORMAT_COLORS).find(([, list]) => list.includes(String(format).toLowerCase()))?.[0] || 'gray';

const percent = value => t(`${value}\u00a0%`, `${value}%`);
const locale = () => (document.documentElement.lang === 'de' ? 'de-DE' : 'en-US');
/** Bytes -> '805 KB' / '2.4 MB' (German: '2,4 MB'). */
export function formatBytes(bytes) {
  if (bytes == null || !Number.isFinite(+bytes)) return '';
  const n = Math.max(0, +bytes), f = (value, digits) => new Intl.NumberFormat(locale(), { maximumFractionDigits: digits, minimumFractionDigits: digits }).format(value);
  if (n < 1024) return `${n} B`;
  if (n < 1024 ** 2) return `${f(Math.round(n / 1024), 0)} KB`;
  if (n < 1024 ** 3) return `${f(n / 1024 ** 2, 1)} MB`;
  return `${f(n / 1024 ** 3, 1)} GB`;
}

/** Whether `file` (File or { name, type }) matches an accept string like 'image/*,.pdf'. Empty accept matches all. */
export function matchesAccept(file, accept) {
  const tokens = String(accept || '').split(',').map(s => s.trim().toLowerCase()).filter(Boolean);
  if (!tokens.length) return true;
  const name = String(file?.name || '').toLowerCase(), type = String(file?.type || '').toLowerCase();
  return tokens.some(token => token.startsWith('.') ? name.endsWith(token) : token.endsWith('/*') ? type.startsWith(token.slice(0, -1)) : type === token);
}

const hasFiles = event => [...(event.dataTransfer?.types || [])].includes('Files');

/**
 * Drop behaviour for any element. Options: onDrop(accepted, rejected, event), accept, disabled (bool or
 * () => bool), onDragChange(active). While files hover, `target` carries data-drop-target="true".
 * Returns a cleanup.
 */
export function bindFileDrop(target, { onDrop, accept = '', disabled = false, onDragChange } = {}) {
  let depth = 0;
  const off = () => (typeof disabled === 'function' ? disabled() : disabled) || target.dataset.disabled === 'true';
  const set = active => {
    if (active === (target.dataset.dropTarget === 'true')) return;
    if (active) target.dataset.dropTarget = 'true'; else delete target.dataset.dropTarget;
    onDragChange?.(active);
  };
  const handlers = {
    dragenter(event) { if (!hasFiles(event) || off()) return; event.preventDefault(); depth += 1; set(true); },
    dragover(event) { if (!hasFiles(event) || off()) return; event.preventDefault(); event.dataTransfer.dropEffect = 'copy'; set(true); },
    dragleave(event) { if (!hasFiles(event)) return; depth = Math.max(0, depth - 1); if (!depth) set(false); },
    drop(event) {
      if (!hasFiles(event)) return;
      event.preventDefault(); depth = 0; set(false);
      if (off()) return;
      const files = [...(event.dataTransfer.files || [])];
      onDrop?.(files.filter(file => matchesAccept(file, accept)), files.filter(file => !matchesAccept(file, accept)), event);
    },
  };
  for (const [type, fn] of Object.entries(handlers)) target.addEventListener(type, fn);
  return () => { for (const [type, fn] of Object.entries(handlers)) target.removeEventListener(type, fn); set(false); };
}

/** A file let go beside every drop target: without this the browser leaves the page and opens the file. File inputs keep their own drop. */
export function ignoreStrayDrops(target = window) {
  for (const type of ['dragover', 'drop']) target.addEventListener(type, event => {
    if (event.defaultPrevented || !hasFiles(event) || event.target.closest?.('input[type="file"]')) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'none';
  });
}

// ------------------------------------------------------------------ markup

/** The file icon with a coloured format badge (32 x 40). */
export function fileFormatIconHtml(format, color) {
  const label = String(format || '').slice(0, 4).toUpperCase();
  return `<span class="drop-zone__file-format-icon" data-slot="drop-zone-file-format-icon" aria-hidden="true">${svg('file', 32)}${label ? `<span class="drop-zone__file-format-icon-badge" data-slot="drop-zone-file-format-icon-badge" data-color="${esc(color || formatColor(label))}">${esc(label)}</span>` : ''}</span>`;
}

function metaHtml(file, compact) {
  const size = file.size != null ? esc(formatBytes(file.size)) : '';
  const line = (status, inner) => `<span class="drop-zone__file-meta" data-slot="drop-zone-file-meta"${status ? ` data-status="${status}"` : ''}>${inner}</span>`;
  const sep = '<span class="separator separator--vertical" aria-hidden="true"></span>';
  if (file.meta != null) return line('', esc(file.meta));
  const progress = Math.round(file.progress ?? (file.status === 'complete' ? 100 : 0));
  if (file.status === 'complete') return line('', `${size}${size ? sep : ''}<span class="drop-zone__file-meta" data-status="complete">${statusMark('complete')}${compact ? percent(progress) : t('Fertig', 'Complete')}</span>`);
  if (file.status === 'uploading') return line('', `${size}${size ? sep : ''}${compact ? `${icon('cloud-upload', 12)}${percent(progress)}` : t('Wird hochgeladen …', 'Uploading …')}`);
  if (file.status === 'failed') {
    if (file.error) return `${line('', size)}${line('', esc(file.error))}`;
    return line('', `${size}${size ? sep : ''}<span class="drop-zone__file-meta" data-status="failed">${statusMark('failed')}${t('Fehlgeschlagen', 'Failed')}</span>`);
  }
  return line('', size);
}

/**
 * One file row. Options (second argument): compact (percent in the meta line, no progress bar),
 * retry ('button' | 'link' | false), removable (true).
 */
export function fileItemHtml(file, { compact = false, retry = 'button', removable = true } = {}) {
  const format = file.format ?? formatFormat(file.name);
  const progress = Math.max(0, Math.min(100, Math.round(file.progress ?? (file.status === 'complete' ? 100 : 0))));
  const showBar = !compact && (file.status === 'uploading' || file.status === 'complete');
  const bar = showBar ? `<div class="drop-zone__file-progress" data-slot="drop-zone-file-progress" role="progressbar" aria-label="${t('Upload-Fortschritt', 'Upload progress')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${progress}" aria-valuetext="${progress}%"><div class="progress-bar__track" data-slot="drop-zone-file-progress-track"><div class="progress-bar__fill" data-slot="drop-zone-file-progress-fill" style="--progress:${progress}%"></div></div></div>` : '';
  const retryLabel = t('Erneut versuchen', 'Try again');
  const retryHtml = file.status !== 'failed' || !retry ? ''
    : retry === 'link' ? `<button type="button" class="drop-zone__file-retry-trigger" data-slot="drop-zone-file-retry-trigger" data-retry-file="${esc(file.id)}">${retryLabel}</button>`
    : `<button type="button" class="button button--sm button--danger-soft" data-slot="drop-zone-file-retry-trigger" data-retry-file="${esc(file.id)}"><span class="pressable-feedback__highlight" aria-hidden="true"></span>${retryLabel}</button>`;
  const remove = removable ? `<button type="button" class="drop-zone__file-remove-trigger" data-slot="drop-zone-file-remove-trigger" data-remove-file="${esc(file.id)}" aria-label="${esc(`${file.name} ${t('entfernen', 'remove')}`)}">${svg('trash', 16)}</button>` : '';
  return `<div class="drop-zone__file-item" data-slot="drop-zone-file-item" data-file-id="${esc(file.id)}"${file.status ? ` data-status="${esc(file.status)}"` : ''}>${fileFormatIconHtml(format, file.color)}<div class="drop-zone__file-info" data-slot="drop-zone-file-info"><span class="drop-zone__file-name" data-slot="drop-zone-file-name" title="${esc(file.name)}">${esc(file.name)}</span>${metaHtml(file, compact)}${bar}${retryHtml}</div>${remove}</div>`;
}

/**
 * The drop zone markup. Options: label, description, icon (trusted markup; default cloud-upload),
 * trigger (text | { content (trusted markup), className, variant: 'link' } | false), accept, multiple,
 * disabled, files ([]), compact, retry, area (false hides the area: list only), id.
 */
export function dropZoneHtml(options = {}) {
  const {
    label = t('Dateien hierher ziehen oder klicken, um sie auszuwählen', 'Drag files here or click to browse'), description = '',
    icon: iconMarkup, trigger = t('Dateien auswählen', 'Select files'), accept = '', multiple = false, disabled = false, files = [], area = true, id = '',
  } = options;
  const tr = trigger === false ? '' : typeof trigger === 'object'
    ? `<button type="button" class="${trigger.className ? esc(trigger.className) : 'drop-zone__trigger'}" data-slot="drop-zone-trigger"${trigger.variant ? ` data-variant="${esc(trigger.variant)}"` : ''}${disabled ? ' disabled' : ''}>${trigger.content ?? ''}</button>`
    : `<button type="button" class="drop-zone__trigger" data-slot="drop-zone-trigger"${disabled ? ' disabled' : ''}>${esc(trigger)}</button>`;
  const areaHtml = area ? `<div class="drop-zone__area" data-slot="drop-zone-area"${trigger === false ? ` role="button" tabindex="${disabled ? -1 : 0}" aria-label="${esc(label)}"` : ''}${disabled ? ' data-disabled="true" aria-disabled="true"' : ''}><span class="drop-zone__icon" data-slot="drop-zone-icon">${iconMarkup ?? icon('cloud-upload', 32)}</span><span class="drop-zone__label" data-slot="drop-zone-label">${esc(label)}</span>${description ? `<span class="drop-zone__description" data-slot="drop-zone-description">${esc(description)}</span>` : ''}${tr}</div>` : '';
  const input = `<input type="file" class="drop-zone__input" data-slot="drop-zone-input" tabindex="-1" aria-hidden="true"${accept ? ` accept="${esc(accept)}"` : ''}${multiple ? ' multiple' : ''}${disabled ? ' disabled' : ''}>`;
  return `<div class="drop-zone" data-slot="drop-zone"${id ? ` id="${esc(id)}"` : ''}>${areaHtml}${input}<div class="drop-zone__file-list" data-slot="drop-zone-file-list" role="list">${files.map(file => fileItemHtml(file, options)).join('')}</div></div>`;
}

// ------------------------------------------------------------------ element

/**
 * A live drop zone. Options as dropZoneHtml plus:
 *   maxSize (bytes), onDrop(files) for dropped AND picked files that pass accept + maxSize,
 *   onSelect(fileList) raw picker selection, onReject(files, reason: 'type' | 'size' | 'count'),
 *   onRemove(id), onRetry(id), onTrigger() (custom triggers: default opens the picker).
 * Returns { el, area, input, list, open(), setFiles(files), setDisabled(bool), destroy() }.
 */
export function createDropZone(options = {}) {
  const { maxSize, onDrop, onSelect, onReject, onRemove, onRetry, onTrigger, multiple = false, accept = '' } = options;
  const template = document.createElement('template');
  template.innerHTML = dropZoneHtml(options);
  const el = template.content.firstElementChild;
  const area = el.querySelector('.drop-zone__area'), input = el.querySelector('.drop-zone__input'), list = el.querySelector('.drop-zone__file-list');
  let disabled = !!options.disabled, files = [...(options.files || [])];
  const cleanups = [];

  const accepted = incoming => {
    let ok = incoming.filter(file => matchesAccept(file, accept));
    const wrongType = incoming.filter(file => !ok.includes(file));
    if (wrongType.length) onReject?.(wrongType, 'type');
    if (maxSize != null) {
      const big = ok.filter(file => file.size > maxSize);
      if (big.length) { onReject?.(big, 'size'); ok = ok.filter(file => !big.includes(file)); }
    }
    if (!multiple && ok.length > 1) { onReject?.(ok.slice(1), 'count'); ok = ok.slice(0, 1); }
    if (ok.length) onDrop?.(ok);
  };
  const open = () => { if (!disabled) input.click(); };

  input.addEventListener('change', () => { const picked = [...input.files]; onSelect?.(input.files); accepted(picked); input.value = ''; });
  if (area) {
    cleanups.push(bindFileDrop(area, { disabled: () => disabled, onDrop: (ok, wrong) => accepted([...ok, ...wrong]) }));
    for (const trigger of area.querySelectorAll('[data-slot="drop-zone-trigger"]')) {
      cleanups.push(pressStates(trigger));
      trigger.addEventListener('click', () => (onTrigger ? onTrigger() : open()));
    }
    if (area.getAttribute('role') === 'button') {
      const focus = () => { if (isKeyboardModality()) area.dataset.focusVisible = 'true'; };
      const blur = () => delete area.dataset.focusVisible;
      const key = event => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); open(); } };
      const click = () => open();
      area.addEventListener('focus', focus); area.addEventListener('blur', blur); area.addEventListener('keydown', key); area.addEventListener('click', click);
      cleanups.push(() => { area.removeEventListener('focus', focus); area.removeEventListener('blur', blur); area.removeEventListener('keydown', key); area.removeEventListener('click', click); });
    }
  }
  const onListClick = event => {
    const remove = event.target.closest('[data-remove-file]'), retry = event.target.closest('[data-retry-file]');
    if (remove) onRemove?.(remove.dataset.removeFile);
    if (retry) onRetry?.(retry.dataset.retryFile);
  };
  list.addEventListener('click', onListClick);
  cleanups.push(() => list.removeEventListener('click', onListClick));
  for (const row of list.children) cleanups.push(...[...row.querySelectorAll('button')].map(pressStates));

  /** Replaces the file list. Rows are matched by id: new rows animate in, gone rows animate out, others update in place. */
  function setFiles(next) {
    files = [...(next || [])];
    const reduced = reducedMotion() || !!el.closest('[data-reduce-motion="true"]');
    const existing = new Map([...list.children].filter(row => row.dataset.exiting !== 'true').map(row => [row.dataset.fileId, row]));
    const keep = new Set();
    let anchor = null;
    for (const file of files) {
      const id = String(file.id);
      keep.add(id);
      const fresh = document.createElement('template');
      fresh.innerHTML = fileItemHtml(file, options);
      const row = fresh.content.firstElementChild;
      for (const button of row.querySelectorAll('button')) pressStates(button);
      const old = existing.get(id);
      if (old) old.replaceWith(row);
      else if (!reduced) { row.dataset.entering = 'true'; row.addEventListener('animationend', () => delete row.dataset.entering, { once: true }); }
      if (!old) (anchor ? anchor.after(row) : list.prepend(row));
      anchor = row;
    }
    for (const [id, row] of existing) {
      if (keep.has(id)) continue;
      if (reduced) { row.remove(); continue; }
      row.dataset.exiting = 'true';
      const done = () => row.remove();
      row.addEventListener('animationend', done, { once: true });
      setTimeout(done, 250);
    }
  }

  function setDisabled(value) {
    disabled = !!value;
    input.disabled = disabled;
    if (area) {
      if (disabled) { area.dataset.disabled = 'true'; area.setAttribute('aria-disabled', 'true'); } else { delete area.dataset.disabled; area.removeAttribute('aria-disabled'); }
      if (area.getAttribute('role') === 'button') area.tabIndex = disabled ? -1 : 0;
      for (const trigger of area.querySelectorAll('[data-slot="drop-zone-trigger"]')) trigger.disabled = disabled;
    }
  }

  return { el, area, input, list, open, setFiles, setDisabled, get files() { return files; }, destroy() { for (const fn of cleanups) fn(); } };
}
