// HeroUI Pro Model Selector (ADR 19): the model picker of the composer. A ghost trigger (logo,
// short name, chevron) opens a popover with optional search, models grouped by provider, an
// effort slider (per-model levels, Max / Ultra tones) and a detail card beside the list. It
// opens through core/popover.js, so it places, animates and closes like every other overlay.
//
// Model: { id, name, shortName?, provider?, group?, icon? (16 px SVG markup), badge?, description?,
//          intelligence? (1-5), speed? (1-5), contextWindow? (tokens), efforts?: [{ id, label,
//          description?, tone?: 'max' | 'ultra' }], defaultEffort?, isDisabled? }
import { closeButton, composing, esc } from './ui.js';
import { svg } from './icons.js';
import { t, lang } from './i18n.js';
import { openPopover, listNavigation, pressStates, isKeyboardModality } from './popover.js';

let uid = 0;
const CHEVRON = svg('chev', 16).replace('<svg ', '<svg class="model-selector__trigger-indicator" data-slot="model-selector-trigger-indicator" ');
const CHECK = svg('check', 16);

/** The visible copy; pass `labels` to replace any of it. */
export const modelSelectorLabels = () => ({
  trigger: t('Modell', 'Model'), title: t('Modelle', 'Models'), searchPlaceholder: t('Modelle suchen', 'Search models'),
  emptyTitle: query => t(`Keine Treffer für „${query}“`, `No results for "${query}"`), emptyHint: t('Versuch einen anderen Namen.', 'Try a different name.'),
  effort: t('Aufwand', 'Effort'), faster: t('Schneller', 'Faster'), smarter: t('Klüger', 'Smarter'),
  intelligence: t('Intelligenz', 'Intelligence'), speed: t('Tempo', 'Speed'), rating: (value, max) => t(`${value} von ${max}`, `${value} of ${max}`),
  contextWindow: t('Kontextfenster', 'context window'), clear: t('Suche leeren', 'Clear search'),
  loading: t('Modelle werden geladen …', 'Loading models…'), error: t('Die Modelle konnten nicht geladen werden.', 'The models could not be loaded.'),
});
const compact = (value, display = 'short') => new Intl.NumberFormat(lang === 'en' ? 'en' : 'de', { notation: 'compact', compactDisplay: display }).format(value);
const levelsOf = model => model?.efforts || [];
const disabledModel = model => !!(model?.isDisabled || model?.disabled);
/** The level a model uses for `wanted`: the same level when it has it, else its defaultEffort. */
export function resolveEffort(model, wanted) {
  const levels = levelsOf(model);
  if (!levels.length) return null;
  if (levels.some(level => level.id === wanted)) return wanted;
  return levels.some(level => level.id === model.defaultEffort) ? model.defaultEffort : levels[0].id;
}

/** The trigger's inner markup (logo, short name, chevron), for places that build buttons with template strings. */
export function modelSelectorTriggerHtml(model, { size = 'md', labels = {}, id = '', disabled = false } = {}) {
  const copy = { ...modelSelectorLabels(), ...labels };
  const name = model ? model.shortName || model.name : copy.trigger;
  return `<button type="button"${id ? ` id="${esc(id)}"` : ''} class="button button--ghost${size === 'sm' ? ' button--sm' : ''} model-selector__trigger" data-slot="model-selector-trigger" aria-haspopup="listbox" aria-expanded="false" aria-label="${esc(model ? `${copy.trigger}, ${model.name}` : copy.trigger)}"${disabled ? ' disabled data-disabled="true"' : ''}>`
    + (model?.icon ? `<span class="model-selector__trigger-icon" data-slot="model-selector-trigger-icon" aria-hidden="true">${model.icon}</span>` : '')
    + `<span class="model-selector__trigger-name" data-slot="model-selector-trigger-name">${esc(name)}</span>${CHEVRON}</button>`;
}

// HeroUI ScrollShadow: which edges of the list have more content behind them (top, bottom or both).
function scrollShadow(list) {
  const top = list.scrollTop > 1, bottom = list.scrollHeight - list.scrollTop - list.clientHeight > 1;
  list.dataset.topScroll = String(top && !bottom);
  list.dataset.bottomScroll = String(bottom && !top);
  list.dataset.topBottomScroll = String(top && bottom);
}

// A stable pseudo-random spread for the Ultra sparks.
function sparksHtml(layer, count, stars, seed) {
  let state = seed;
  const random = () => { state = (state * 9301 + 49297) % 233280; return state / 233280; };
  let html = '';
  for (let i = 0; i < count; i++) {
    const life = layer === 'inner' ? 1.4 + random() * 1.2 : 2.2 + random() * 1.8;
    const style = `--_x:${(0.05 + random() * 0.9).toFixed(3)};--_v:${random().toFixed(3)};--_side:${i % 2 ? 1 : -1};--_life:${life.toFixed(2)};--_delay:${(random() * life).toFixed(2)}`;
    html += `<span class="model-selector__effort-spark" data-css="${style}"${i < stars ? ' data-star' : ''}></span>`;
  }
  return `<div class="model-selector__effort-sparks" data-layer="${layer}" aria-hidden="true">${html}</div>`;
}

/**
 * Creates a model selector. Options: models, value | defaultValue, effort | defaultEffort,
 * onChange(id, model), onEffortChange(effort, model), labels, search (false), title (null hides it),
 * detail (true, or (model, defaultHtml) => html | null), effortEnds (undefined: Faster / Smarter,
 * null: none, or markup), itemMeta(model) => html, header / footer (node or markup above the
 * list / between list and effort, e.g. program tabs or a note), groupBy(model), foldable (group
 * titles that fold, e.g. ['Older models']), placement ('top end'), offset (8), size ('md' | 'sm'),
 * disabled, loading, error, showOuterSparks (true), trigger (an existing button to open from,
 * its content is left alone), inline (render the open panel in place, no trigger), ariaLabel.
 * Returns { el, trigger, open(), close(), isOpen(), setModels(), setValue(), setEffort(),
 * setLoading(), setError(), setDisabled(), value, effort, destroy() }.
 */
export function createModelSelector(options = {}) {
  const labels = { ...modelSelectorLabels(), ...options.labels };
  if (options.ariaLabel) labels.trigger = options.ariaLabel;
  const { search = false, foldable = [], inline = false, showOuterSparks = true, offset = 8 } = options;
  const groupBy = options.groupBy || (model => model.group ?? model.provider ?? '');
  const [placement, align] = String(options.placement || 'top end').split(' ');
  const id = `ms${++uid}`;
  let models = options.models || [];
  let loading = !!options.loading, error = options.error || null, disabled = !!options.disabled;
  const find = key => models.find(model => model.id === key);
  let value = options.value ?? options.defaultValue ?? models.find(model => !disabledModel(model))?.id ?? null;
  let wantedEffort = options.effort ?? options.defaultEffort ?? null;
  let effort = resolveEffort(find(value), wantedEffort);
  if (wantedEffort === null) wantedEffort = effort;
  let query = '', entry = null, panel = null, nav = null, active = null, detailFor = null, hideTimer = 0;
  const folds = new Map();
  const cleanups = [];

  // ---------------------------------------------------------------- trigger
  let el, trigger = options.trigger || null;
  if (inline) {
    el = document.createElement('div');
    el.className = 'popover model-selector__popover';
    el.dataset.static = 'true';
  } else if (trigger) {
    el = trigger;
    trigger.setAttribute('aria-haspopup', 'listbox');
    trigger.setAttribute('aria-expanded', 'false');
  } else {
    el = document.createElement('div');
    el.className = 'model-selector';
    el.dataset.slot = 'model-selector';
    el.innerHTML = modelSelectorTriggerHtml(find(value), { size: options.size, labels });
    trigger = el.firstElementChild;
    cleanups.push(pressStates(trigger));
  }
  const renderTrigger = () => {
    if (!trigger || options.trigger) return;
    const fresh = document.createElement('template');
    fresh.innerHTML = modelSelectorTriggerHtml(find(value), { size: options.size, labels, disabled });
    const next = fresh.content.firstElementChild;
    trigger.innerHTML = next.innerHTML;
    trigger.setAttribute('aria-label', next.getAttribute('aria-label'));
  };
  const setDisabled = on => {
    disabled = !!on;
    if (!trigger || inline) return;
    trigger.disabled = disabled;
    if (disabled) { el.dataset.disabled = 'true'; trigger.dataset.disabled = 'true'; } else { delete el.dataset.disabled; delete trigger.dataset.disabled; }
  };
  if (!inline) setDisabled(disabled);
  if (trigger) {
    const onClick = () => (entry ? close() : open());
    const onKey = event => { if ((event.key === 'ArrowDown' || event.key === 'ArrowUp') && !entry) { event.preventDefault(); open(true); } };
    trigger.addEventListener('click', onClick);
    trigger.addEventListener('keydown', onKey);
    cleanups.push(() => { trigger.removeEventListener('click', onClick); trigger.removeEventListener('keydown', onKey); });
  }

  // ---------------------------------------------------------------- list
  const spoken = model => [
    model.badge, model.description,
    model.intelligence ? `${labels.intelligence} ${labels.rating(model.intelligence, 5)}` : '',
    model.speed ? `${labels.speed} ${labels.rating(model.speed, 5)}` : '',
    model.contextWindow ? `${compact(model.contextWindow, 'long')} ${labels.contextWindow}` : '',
    options.itemMeta ? String(options.itemMeta(model) || '').replace(/<[^>]*>/g, '') : '',
  ].filter(Boolean).join('. ');

  function rowHtml(model, index, hidden) {
    const selected = model.id === value, off = disabledModel(model);
    const meta = options.itemMeta?.(model);
    const description = spoken(model);
    return `<div class="list-box-item model-selector__item" role="option" id="${id}-o${index}" data-key="${esc(model.id)}" data-slot="model-selector-item" tabindex="-1" aria-selected="${selected}"${selected ? ' data-selected="true"' : ''}${off ? ' aria-disabled="true" data-disabled="true"' : ''}${description ? ` aria-describedby="${id}-d${index}"` : ''}${hidden ? ' hidden' : ''}>`
      + `<span class="model-selector__item-icon" aria-hidden="true">${model.icon || ''}</span>`
      + `<span class="model-selector__item-name" data-slot="label">${esc(model.name)}</span>`
      + (model.badge ? `<span class="chip chip--soft chip--accent" aria-hidden="true"><span class="chip__label">${esc(model.badge)}</span></span>` : '')
      + (meta ? `<span class="model-selector__item-meta" aria-hidden="true">${meta}</span>` : '')
      + `<span class="list-box-item__indicator" aria-hidden="true">${CHECK}</span>`
      + (description ? `<span class="model-selector__item-description" id="${id}-d${index}">${esc(description)}</span>` : '')
      + '</div>';
  }
  const emptyHtml = (title, hint = '', attr = '') => `<div class="model-selector__empty" data-slot="model-selector-empty"${attr}><span class="model-selector__empty-title">${esc(title)}</span>${hint ? `<span class="model-selector__empty-hint">${esc(hint)}</span>` : ''}</div>`;

  function listHtml() {
    if (loading) return emptyHtml(labels.loading, '', ' data-loading');
    if (error) return emptyHtml(typeof error === 'string' ? error : labels.error);
    const needle = query.trim().toLocaleLowerCase();
    const shown = models.filter(model => !needle || [model.name, model.shortName, model.provider].filter(Boolean).join(' ').toLocaleLowerCase().includes(needle));
    if (!shown.length) return needle ? emptyHtml(labels.emptyTitle(query.trim()), labels.emptyHint) : '';
    const groups = new Map();
    for (const model of shown) { const key = groupBy(model) || ''; if (!groups.has(key)) groups.set(key, []); groups.get(key).push(model); }
    let index = 0;
    return [...groups].map(([title, list], g) => {
      const fold = !needle && foldable.includes(title);
      const open_ = !fold || (folds.get(title) ?? list.some(model => model.id === value));
      const head = title ? `<div class="model-selector__group-title" id="${id}-g${g}" role="presentation" data-slot="model-selector-group-title">${fold ? `<button type="button" aria-expanded="${open_}" data-fold="${esc(title)}">${svg('chevr', 12)}<span>${esc(title)}</span></button>` : esc(title)}</div>` : '';
      return `<div class="model-selector__group" role="group"${title ? ` aria-labelledby="${id}-g${g}"` : ''} data-slot="model-selector-group">${head}${list.map(model => rowHtml(model, index++, !open_)).join('')}</div>`;
    }).join('');
  }

  // ---------------------------------------------------------------- effort
  function effortHtml(model) {
    const levels = levelsOf(model);
    if (levels.length < 2) return '';
    const ends = options.effortEnds === undefined ? `<span>${esc(labels.faster)}</span><span>${esc(labels.smarter)}</span>` : options.effortEnds;
    const ultra = levels.some(level => level.tone === 'ultra' || level.tone === 'max'); // Max and Ultra both get the glow and sparks
    const ticks = levels.map((_, i) => `<span class="slider__step" data-css="left:${(i / (levels.length - 1)) * 100}%"></span>`).join('');
    const hints = levels.map(level => (level.description ? `<span class="model-selector__effort-hint-text" data-level="${esc(level.id)}">${esc(level.description)}</span>` : '')).join('');
    return `<div class="model-selector__effort" data-slot="model-selector-effort" data-orientation="horizontal">`
      + `<div class="model-selector__effort-header"><span class="model-selector__effort-label" id="${id}-el">${esc(labels.effort)}</span><span class="model-selector__effort-value" aria-hidden="true"></span></div>`
      + '<div class="model-selector__effort-body"><div class="model-selector__effort-track" data-slot="slider-track">'
      + (ultra ? `<div class="model-selector__effort-glow" aria-hidden="true"></div>${showOuterSparks ? sparksHtml('outer', 14, 4, 7) : ''}` : '')
      + `<div class="model-selector__effort-rail"><div class="model-selector__effort-fill"><div class="model-selector__effort-sheen" aria-hidden="true"></div>${ultra ? sparksHtml('inner', 8, 2, 3) : ''}</div>`
      + `<div class="model-selector__effort-ticks" aria-hidden="true">${ticks}</div>`
      + `<div class="model-selector__effort-thumb" role="slider" tabindex="0" aria-orientation="horizontal" aria-labelledby="${id}-el" aria-valuemin="0" aria-valuemax="${levels.length - 1}"${ends ? ` aria-describedby="${id}-ends"` : ''}></div>`
      + '</div></div>'
      + (ends ? `<div class="model-selector__effort-ends" id="${id}-ends">${ends}</div>` : '')
      + '</div>'
      + `<div class="model-selector__effort-hint"><div class="model-selector__effort-hint-content"><div class="model-selector__effort-hint-body">${svg('info', 14).replace('<svg', '<svg class="model-selector__effort-hint-icon"')}<div class="model-selector__effort-hint-stack">${hints}</div></div></div></div>`
      + '</div>';
  }
  function syncEffort() {
    const section = panel?.querySelector('.model-selector__effort');
    if (!section) return;
    const model = find(value), levels = levelsOf(model);
    const index = Math.max(0, levels.findIndex(level => level.id === effort));
    const level = levels[index];
    const position = levels.length > 1 ? (index / (levels.length - 1)) * 100 : 0;
    section.dataset.effort = level.id;
    if (level.tone) section.dataset.tone = level.tone; else delete section.dataset.tone;
    section.style.setProperty('--model-selector-effort-position', `${position}%`);
    section.querySelector('.model-selector__effort-value').textContent = level.label;
    section.querySelectorAll('.slider__step').forEach((step, i) => { if (i <= index) step.dataset.filled = 'true'; else delete step.dataset.filled; });
    const description = level.description || '';
    const thumb = section.querySelector('.model-selector__effort-thumb');
    thumb.setAttribute('aria-valuenow', String(index));
    thumb.setAttribute('aria-valuetext', !description ? level.label : description.toLocaleLowerCase().includes(level.label.toLocaleLowerCase()) ? description : `${level.label}, ${description}`);
    const hint = section.querySelector('.model-selector__effort-hint');
    if (description) { delete hint.dataset.empty; hint.removeAttribute('aria-hidden'); } else { hint.dataset.empty = 'true'; hint.setAttribute('aria-hidden', 'true'); }
    hint.querySelectorAll('.model-selector__effort-hint-text').forEach(text => { if (text.dataset.level === level.id) text.dataset.active = ''; else delete text.dataset.active; });
  }
  function stepTo(index) {
    const model = find(value), levels = levelsOf(model);
    const next = levels[Math.max(0, Math.min(levels.length - 1, index))];
    if (!next || next.id === effort) return;
    effort = wantedEffort = next.id;
    syncEffort();
    options.onEffortChange?.(effort, model);
  }
  function wireEffort() {
    const section = panel.querySelector('.model-selector__effort');
    if (!section) return;
    const track = section.querySelector('.model-selector__effort-track'), rail = section.querySelector('.model-selector__effort-rail'), thumb = section.querySelector('.model-selector__effort-thumb');
    const levels = () => levelsOf(find(value));
    const indexAt = x => { const rect = rail.getBoundingClientRect(); const share = Math.max(0, Math.min(1, (x - rect.left) / (rect.width || 1))); return Math.round(share * (levels().length - 1)); };
    track.addEventListener('pointerdown', event => {
      if (event.button > 0) return;
      event.preventDefault();
      track.setPointerCapture?.(event.pointerId);
      thumb.dataset.dragging = 'true';
      thumb.focus({ preventScroll: true });
      stepTo(indexAt(event.clientX));
      const move = moveEvent => stepTo(indexAt(moveEvent.clientX));
      const up = () => { delete thumb.dataset.dragging; track.removeEventListener('pointermove', move); track.removeEventListener('pointerup', up); track.removeEventListener('pointercancel', up); };
      track.addEventListener('pointermove', move);
      track.addEventListener('pointerup', up);
      track.addEventListener('pointercancel', up);
    });
    thumb.addEventListener('keydown', event => {
      const index = levels().findIndex(level => level.id === effort);
      const rtl = getComputedStyle(section).direction === 'rtl';
      const steps = { ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1, ArrowUp: 1, ArrowDown: -1, PageUp: 1, PageDown: -1 };
      let target = null;
      if (event.key in steps) target = index + steps[event.key];
      else if (event.key === 'Home') target = 0;
      else if (event.key === 'End') target = levels().length - 1;
      if (target === null) return;
      event.preventDefault();
      stepTo(target);
    });
    thumb.addEventListener('focus', () => { if (isKeyboardModality()) thumb.dataset.focusVisible = 'true'; });
    thumb.addEventListener('blur', () => delete thumb.dataset.focusVisible);
    syncEffort();
  }

  // ---------------------------------------------------------------- detail card
  function detailHtml(model) {
    const ratings = [['intelligence', model.intelligence], ['speed', model.speed]].filter(([, rating]) => rating);
    const dots = rating => Array.from({ length: 5 }, (_, i) => `<span class="model-selector__detail-dot"${i < rating ? ' data-filled' : ''}></span>`).join('');
    const body = model.description || ratings.length || model.contextWindow
      ? `<div class="model-selector__detail-header"><div class="model-selector__detail-title"><span class="model-selector__detail-icon">${model.icon || ''}</span><span class="model-selector__detail-name">${esc(model.name)}</span></div>${model.description ? `<p class="model-selector__detail-description">${esc(model.description)}</p>` : ''}</div>`
        + (ratings.length || model.contextWindow ? `<div class="model-selector__detail-ratings">${ratings.map(([key, rating]) => `<div class="model-selector__detail-rating"><span>${esc(labels[key])}</span><span class="model-selector__detail-dots">${dots(rating)}</span></div>`).join('')}${model.contextWindow ? `<p class="model-selector__detail-context"><strong>${esc(compact(model.contextWindow))}</strong> ${esc(labels.contextWindow)}</p>` : ''}</div>` : '')
      : null;
    return typeof options.detail === 'function' ? options.detail(model, body) : body;
  }
  function showDetail(row) {
    const card = panel?.querySelector('.model-selector__detail');
    if (!card || !row) return;
    clearTimeout(hideTimer);
    const model = find(row.dataset.key);
    const html = model && detailHtml(model);
    if (!html) { hideDetail(true); return; }
    const visible = card.hasAttribute('data-visible');
    if (detailFor !== model.id || !visible) {
      const body = document.createElement('div');
      body.className = 'model-selector__detail-body';
      body.innerHTML = html;
      card.querySelector('.model-selector__detail-body').replaceWith(body);
      detailFor = model.id;
    }
    const box = (inline ? el : entry.el).getBoundingClientRect(), rowBox = row.getBoundingClientRect();
    const need = card.offsetWidth + 8 + 8;
    const rtl = getComputedStyle(card).direction === 'rtl';
    const endRoom = rtl ? box.left : innerWidth - box.right, startRoom = rtl ? innerWidth - box.right : box.left;
    card.dataset.side = endRoom >= need ? 'end' : startRoom >= need ? 'start' : 'none';
    card.style.setProperty('--model-selector-detail-y', `${rowBox.top - box.top}px`);
    card.style.setProperty('--model-selector-detail-min-y', `${-box.top}px`);
    card.style.setProperty('--model-selector-detail-max-y', `${innerHeight - box.top - card.offsetHeight}px`);
    if (visible) card.dataset.glide = ''; else delete card.dataset.glide;
    card.dataset.visible = '';
  }
  function hideDetail(now = false) {
    const card = panel?.querySelector('.model-selector__detail');
    if (!card) return;
    clearTimeout(hideTimer);
    const hide = () => { delete card.dataset.visible; delete card.dataset.glide; };
    if (now) hide(); else hideTimer = setTimeout(hide, 120);
  }

  // ---------------------------------------------------------------- panel
  const node = value_ => {
    if (!value_) return null;
    if (value_ instanceof Node) return value_;
    const wrap = document.createElement('div');
    wrap.innerHTML = value_;
    return wrap.childElementCount === 1 ? wrap.firstElementChild : wrap;
  };
  function buildPanel(target) {
    const frag = document.createDocumentFragment();
    const header = node(typeof options.header === 'function' ? options.header() : options.header);
    if (header) frag.append(header);
    if (search) {
      const field = document.createElement('div');
      // HeroUI ModelSelector.Search: variant 'secondary' and fullWidth by default (search: { variant, fullWidth }).
      const searchOptions = typeof search === 'object' ? search : {};
      field.className = `model-selector__search search-field search-field--${searchOptions.variant === 'primary' ? 'primary' : 'secondary'}${searchOptions.fullWidth === false ? '' : ' search-field--full-width'}`;
      field.dataset.slot = 'model-selector-search';
      field.dataset.empty = 'true';
      field.innerHTML = `<div class="search-field__group">${svg('search', 16).replace('<svg', '<svg class="search-field__search-icon" data-slot="search-field-search-icon"')}<input class="search-field__input" type="search" role="combobox" aria-autocomplete="list" aria-expanded="true" aria-controls="${id}-list" aria-label="${esc(labels.searchPlaceholder)}" placeholder="${esc(labels.searchPlaceholder)}" autocomplete="off" spellcheck="false">${closeButton({ label: labels.clear, small: true, className: 'search-field__clear-button', attrs: 'data-slot="search-field-clear-button" tabindex="-1"' })}</div><span class="model-selector__search-status" role="status" aria-live="polite"></span>`;
      frag.append(field);
    }
    const title = options.title === undefined ? labels.title : options.title;
    if (title !== null) frag.append(Object.assign(document.createElement('div'), { className: 'model-selector__title', id: `${id}-title`, textContent: title }));
    const list = document.createElement('div');
    list.className = 'list-box model-selector__list';
    list.id = `${id}-list`;
    list.setAttribute('role', 'listbox');
    list.dataset.slot = 'model-selector-list';
    if (title !== null) list.setAttribute('aria-labelledby', `${id}-title`); else list.setAttribute('aria-label', labels.title);
    if (search) list.dataset.searchable = '';
    frag.append(list);
    const footer = node(typeof options.footer === 'function' ? options.footer() : options.footer);
    if (footer) frag.append(footer);
    const effortSlot = document.createElement('div');
    effortSlot.style.display = 'contents';
    effortSlot.dataset.effortSlot = '';
    frag.append(effortSlot);
    if (options.detail !== false) {
      const card = document.createElement('div');
      card.className = 'model-selector__detail';
      card.dataset.slot = 'model-selector-detail';
      card.setAttribute('aria-hidden', 'true');
      card.innerHTML = '<div class="model-selector__detail-body"></div>';
      card.addEventListener('pointerenter', () => clearTimeout(hideTimer));
      card.addEventListener('pointerleave', () => hideDetail());
      frag.append(card);
    }
    target.append(frag);
    panel = target;
    renderList();
    renderEffort();
    wirePanel();
  }
  function renderList() {
    const list = panel?.querySelector('.model-selector__list');
    if (!list) return;
    list.innerHTML = listHtml();
    active = null;
    const status = panel.querySelector('.model-selector__search-status');
    if (status) status.textContent = query.trim() && !list.querySelector('.model-selector__item') ? labels.emptyTitle(query.trim()) : '';
    scrollShadow(list);
  }
  function renderEffort() {
    const slot_ = panel?.querySelector('[data-effort-slot]');
    if (!slot_) return;
    slot_.innerHTML = effortHtml(find(value));
    // The app's CSP blocks style attributes in markup; CSSOM is allowed.
    for (const el of slot_.querySelectorAll('[data-css]')) { el.style.cssText = el.dataset.css; el.removeAttribute('data-css'); }
    wireEffort();
  }
  const rows = () => [...panel.querySelectorAll('.model-selector__item')].filter(row => !row.hidden && row.dataset.disabled !== 'true');
  function setActive(row, keyboard) { // search mode: virtual focus, the field keeps real focus
    const input = panel.querySelector('.search-field__input');
    for (const other of panel.querySelectorAll('.model-selector__item[data-focused]')) { other.removeAttribute('data-focused'); other.removeAttribute('data-focus-visible'); }
    active = row;
    if (!row) { input?.removeAttribute('aria-activedescendant'); return; }
    row.dataset.focused = 'true';
    if (keyboard) { row.dataset.focusVisible = 'true'; row.scrollIntoView?.({ block: 'nearest' }); }
    input?.setAttribute('aria-activedescendant', row.id);
    showDetail(row);
  }
  function wirePanel() {
    const list = panel.querySelector('.model-selector__list');
    list.addEventListener('scroll', () => scrollShadow(list), { passive: true });
    list.addEventListener('click', event => {
      const fold = event.target.closest('[data-fold]');
      if (fold) {
        const open_ = fold.getAttribute('aria-expanded') !== 'true';
        folds.set(fold.dataset.fold, open_);
        fold.setAttribute('aria-expanded', String(open_));
        fold.closest('.model-selector__group').querySelectorAll('.model-selector__item').forEach(row => { row.hidden = !open_; });
        return;
      }
      if (search) { const row = event.target.closest('.model-selector__item'); if (row) choose(row); }
    });
    list.addEventListener('pointermove', event => {
      const row = event.target.closest('.model-selector__item');
      if (!row || row.dataset.disabled === 'true') return;
      if (search) { if (row !== active) setActive(row, false); } else showDetail(row);
    });
    list.addEventListener('pointerleave', () => hideDetail());
    if (search) {
      const field = panel.querySelector('.model-selector__search'), input = field.querySelector('input');
      input.addEventListener('input', () => {
        query = input.value;
        field.dataset.empty = String(!query);
        renderList();
        setActive(query ? rows()[0] || null : null, false);
        if (!query) hideDetail(true);
      });
      input.addEventListener('keydown', event => {
        if (composing(event)) return;
        const list_ = rows(), index = list_.indexOf(active);
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
          event.preventDefault();
          if (!list_.length) return;
          setActive(list_[event.key === 'ArrowDown' ? Math.min(list_.length - 1, index + 1) : index < 0 ? list_.length - 1 : Math.max(0, index - 1)], true);
        } else if (event.key === 'Enter' && active) { event.preventDefault(); choose(active); }
      });
      field.querySelector('.search-field__clear-button').addEventListener('click', () => { input.value = ''; input.dispatchEvent(new Event('input')); input.focus(); });
    } else {
      nav = listNavigation(list, { itemSelector: '.model-selector__item', onAction: row => choose(row) });
      list.addEventListener('focusin', event => { const row = event.target.closest('.model-selector__item'); if (row?.dataset.focusVisible === 'true') showDetail(row); });
    }
  }
  function focusInitial(keyboard) {
    if (search) { panel.querySelector('.search-field__input').focus({ preventScroll: true }); return; }
    nav?.focusFirst(keyboard);
  }

  // ---------------------------------------------------------------- open / choose
  function choose(row) {
    if (!row || row.dataset.disabled === 'true') return;
    const model = find(row.dataset.key);
    if (!model) return;
    const changed = model.id !== value;
    applyValue(model.id);
    if (!inline) close();
    else if (changed) { renderList(); renderEffort(); if (!search) nav?.focusFirst(false); }
    if (changed) options.onChange?.(model.id, model);
    if (changed && lastFallback) options.onEffortChange?.(effort, model);
  }
  let lastFallback = false;
  function applyValue(next) {
    value = next;
    const before = effort;
    effort = resolveEffort(find(value), wantedEffort);
    lastFallback = effort !== before && effort !== null;
    renderTrigger();
  }

  function open(keyboard = isKeyboardModality()) {
    if (entry || disabled || inline) return;
    query = '';
    // Tab walks from the list to the effort slider; popover.js would close on Tab, so take it first.
    const onTab = event => { if (event.key === 'Tab' && entry?.el.contains(document.activeElement)) event.stopImmediatePropagation(); };
    addEventListener('keydown', onTab, true);
    entry = openPopover('', trigger, {
      placement, align, offset, className: 'model-selector__popover', role: 'dialog', label: labels.title, keepOthers: !!options.keepOthers,
      onClose: () => {
        removeEventListener('keydown', onTab, true);
        clearTimeout(hideTimer);
        nav?.destroy(); nav = null;
        entry = null; panel = null; active = null; detailFor = null; query = '';
        options.onOpenChange?.(false);
      },
    });
    const pop = entry.el;
    buildPanel(pop);
    entry.update();
    // Keep the side it opened on: anchored at its bottom edge when above, so the effort hint grows upwards.
    if (pop.dataset.placement === 'top') { pop.style.bottom = `${innerHeight - parseFloat(pop.style.top) - pop.offsetHeight}px`; pop.style.top = 'auto'; }
    pop.addEventListener('focusout', event => {
      const next = event.relatedTarget;
      if (next && !pop.contains(next) && next !== trigger) entry?.close(false);
    });
    focusInitial(keyboard);
    options.onOpenChange?.(true);
  }
  function close() { entry?.close(true); }

  if (inline) buildPanel(el);

  return {
    el, trigger,
    open: () => open(), close,
    isOpen: () => !!entry || inline,
    get value() { return value; },
    get effort() { return effort; },
    setModels(next) {
      models = next || [];
      if (!find(value)) value = options.value ?? models.find(model => !disabledModel(model))?.id ?? null;
      effort = resolveEffort(find(value), wantedEffort);
      renderTrigger(); renderList(); renderEffort();
    },
    setValue(next) {
      if (next === value) return;
      applyValue(next);
      renderList(); renderEffort();
      if (lastFallback) options.onEffortChange?.(effort, find(value));
    },
    setEffort(next) { wantedEffort = next; effort = resolveEffort(find(value), next); syncEffort(); },
    setLoading(on) { loading = !!on; renderList(); },
    setError(message) { error = message || null; renderList(); },
    setDisabled,
    destroy() { entry?.close(false); for (const fn of cleanups) fn(); if (!options.trigger) el.remove(); },
  };
}
