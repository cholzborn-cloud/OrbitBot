// HeroUI Pro Chat Source (ADR 19), rebuilt as a plain ES module: citation chips for a link or a
// file next to an answer, a hover preview for links, and ChatSources, a disclosure that folds many
// sources behind a trigger with stacked favicons and a count, with an optional "+N more" chip.
// Anatomy (HeroUI): .chat-source[data-source-type] > .chat-source__trigger(-link) > icon + .chat-source__title;
// .chat-sources > heading > .chat-sources__trigger + .chat-sources__content > __content-body > .chat-sources__list.
// Markup comes from the *Html functions; bindChatSources(root) wires every chip and group inside
// root (also ones added later), so template-string screens and createChatSource(s) share one path.
import { esc } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { openPopover, isKeyboardModality } from './popover.js';

// Gravity UI icons: fileText for documents, chev for the group trigger.
const icon = (name, cls) => svg(name, 16).replace('<svg ', `<svg class="${cls}" `);

/** Only https links become link chips (the app's rule for links in answers). */
export const safeHref = href => { try { const url = new URL(href); return url.protocol === 'https:' ? url.href : ''; } catch { return ''; } };
/** "heroui.com" for "https://www.heroui.com/docs". */
export const domainOf = href => { try { return new URL(href).hostname.replace(/^www\./, ''); } catch { return ''; } };

const firstLetter = text => [...String(text || '')].find(ch => /[\p{L}\p{N}]/u.test(ch))?.toLocaleUpperCase() || '?';
const titleOf = source => source.title || domainOf(safeHref(source.href)) || t('Quelle', 'Source');
const typeOf = source => source.sourceType || (safeHref(source.href) ? 'url' : 'document');

/** The 16 px logo: favicon image, custom markup (`icon`), document icon, or the first letter. */
export function chatSourceIconHtml(source = {}) {
  if (source.icon) return `<span class="chat-source__icon" data-slot="chat-source-icon" aria-hidden="true">${source.icon}</span>`;
  if (typeOf(source) === 'document') return icon('fileText', 'chat-source__document-icon');
  if (source.globe && !source.faviconUrl) return icon('globe', 'chat-source__document-icon'); // a link in the chat: the globe
  if (source.faviconUrl) return `<img class="chat-source__icon" data-slot="chat-source-icon" src="${esc(source.faviconUrl)}" alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer" data-letter="${esc(firstLetter(titleOf(source)))}">`;
  return `<span class="chat-source__icon-fallback" data-slot="chat-source-icon-fallback" aria-hidden="true">${esc(firstLetter(titleOf(source)))}</span>`;
}

/**
 * One source chip as HTML. Source: { href, title, description, faviconUrl, icon (markup),
 * sourceType: 'url' | 'document', globe (globe icon without a favicon), enablePreview, label (custom chip content markup) }.
 * A link opens in a new tab; a link with a title or description gets the hover preview.
 */
export function chatSourceHtml(source = {}) {
  const href = safeHref(source.href), type = typeOf(source), title = titleOf(source);
  const preview = type === 'url' && href && (source.enablePreview ?? !!(source.title || source.description));
  const data = preview ? ` data-preview="true"${source.title ? ` data-title="${esc(source.title)}"` : ''}${source.description ? ` data-description="${esc(source.description)}"` : ''}` : '';
  const inner = source.label ?? `${chatSourceIconHtml(source)}<span class="chat-source__title" data-slot="chat-source-title">${esc(title)}</span>`;
  const trigger = type === 'url' && href
    ? `<a class="chat-source__trigger chat-source__trigger-link" data-slot="chat-source-trigger" href="${esc(href)}" target="_blank" rel="noopener noreferrer">${inner}</a>`
    : `<span class="chat-source__trigger chat-source__trigger-link" data-slot="chat-source-trigger">${inner}</span>`;
  return `<span class="chat-source" data-slot="chat-source" data-source-type="${type}"${data}>${trigger}</span>`;
}

/** The hover preview content (default HeroUI layout: logo + domain, title, description). */
export function chatSourcePreviewHtml({ href, title, description, faviconUrl, icon } = {}) {
  const link = safeHref(href), domain = domainOf(link);
  return `<a class="chat-source__preview-link" data-slot="chat-source-preview-link" href="${esc(link)}" target="_blank" rel="noopener noreferrer" tabindex="-1">`
    + `<span class="chat-source__preview-header">${chatSourceIconHtml({ href, title, faviconUrl, icon })}<span class="chat-source__preview-domain">${esc(domain)}</span></span>`
    + (title ? `<span class="chat-source__preview-title">${esc(title)}</span>` : '')
    + (description ? `<span class="chat-source__preview-description">${esc(description)}</span>` : '')
    + '</a>';
}

const defaultToggle = ({ hiddenCount, showAll }) => showAll
  ? t('Weniger anzeigen', 'Show less')
  : `+${hiddenCount} ${t('weitere', 'more')}<span class="chat-sources__sr"> ${t('Quellen', 'sources')}</span>`;
const sourcesLabel = count => count === 1 ? t('1 Quelle', '1 source') : t(`${count} Quellen`, `${count} sources`);

/** Stacked favicons of the first three sources plus "N sources" (the HeroUI grouped demo). */
export function chatSourcesTriggerHtml(sources = []) {
  const icons = sources.slice(0, 3).map(source => `<span class="chat-sources__favicon">${chatSourceIconHtml(source)}</span>`).join('');
  return `${icons ? `<span class="chat-sources__favicons" aria-hidden="true">${icons}</span>` : ''}<span>${esc(sourcesLabel(sources.length))}</span>`;
}

/** The list of chips; maxVisible shows the first N and a "+N more" / "Show less" chip (both kept mounted). */
export function chatSourcesListHtml(sources = [], { maxVisible, showAll = false, renderToggle = defaultToggle } = {}) {
  const limit = maxVisible == null ? Infinity : Math.max(0, Math.floor(maxVisible));
  const hiddenCount = Math.max(0, sources.length - limit);
  const chips = sources.map((source, index) => {
    const html = chatSourceHtml(source);
    return index >= limit && !showAll ? html.replace('<span class="chat-source"', '<span hidden class="chat-source"') : html;
  }).join('');
  const toggle = hiddenCount ? `<button type="button" class="chat-sources__toggle" data-slot="chat-sources-toggle" aria-expanded="${showAll}">${renderToggle({ hiddenCount, showAll })}</button>` : '';
  return `<div class="chat-sources__list" data-slot="chat-sources-list"${limit !== Infinity ? ` data-max-visible="${limit}"` : ''}${showAll ? ' data-show-all="true"' : ''}>${chips}${toggle}</div>`;
}

let uid = 0;
/**
 * The grouped disclosure as HTML. Options: sources, trigger (markup; default stacked favicons +
 * count), expanded (default false), headingLevel (3), maxVisible, showAll, renderToggle.
 */
export function chatSourcesHtml({ sources = [], trigger, expanded = false, headingLevel = 3, maxVisible, showAll = false, renderToggle } = {}) {
  const id = `chat-sources-${++uid}`, level = Math.min(6, Math.max(1, headingLevel));
  return `<div class="chat-sources" data-slot="chat-sources"${expanded ? ' data-expanded="true"' : ''}>`
    + `<h${level} class="chat-sources__heading" data-slot="chat-sources-heading"><button type="button" class="chat-sources__trigger" data-slot="chat-sources-trigger" id="${id}-trigger" aria-expanded="${expanded}" aria-controls="${id}">`
    + `<span class="chat-sources__trigger-label">${trigger ?? chatSourcesTriggerHtml(sources)}</span>${icon('chev', 'chat-sources__indicator')}</button></h${level}>`
    + `<div class="chat-sources__content" data-slot="chat-sources-content" id="${id}" role="region" aria-labelledby="${id}-trigger"${expanded ? '' : ' inert'}>`
    + `<div class="chat-sources__content-body">${chatSourcesListHtml(sources, { maxVisible, showAll, renderToggle })}</div></div></div>`;
}

// ------------------------------------------------------------------ behaviour

const OPEN_DELAY = 400, CLOSE_DELAY = 150;

/** Opens or closes a group's panel; the chevron turns and the panel slides (core/chat-source.css). */
export function setSourcesExpanded(group, expanded) {
  const trigger = group.querySelector('.chat-sources__trigger'), content = group.querySelector('.chat-sources__content');
  if (expanded) group.dataset.expanded = 'true'; else delete group.dataset.expanded;
  trigger?.setAttribute('aria-expanded', String(expanded));
  content?.toggleAttribute('inert', !expanded);
}

/** Shows every source or only the first maxVisible; visible chips stay mounted (focus and previews stay). */
export function setSourcesShowAll(list, showAll, renderToggle = defaultToggle) {
  const limit = Number(list.dataset.maxVisible), chips = [...list.querySelectorAll(':scope > .chat-source')];
  const toggle = list.querySelector(':scope > .chat-sources__toggle');
  chips.forEach((chip, index) => { chip.hidden = !showAll && index >= limit; });
  if (showAll) list.dataset.showAll = 'true'; else delete list.dataset.showAll;
  if (toggle) { toggle.setAttribute('aria-expanded', String(showAll)); toggle.innerHTML = renderToggle({ hiddenCount: Math.max(0, chips.length - limit), showAll }); }
}

/**
 * Wires every chip and group inside `root`: hover / focus previews, the group trigger, the
 * "+N more" chip and favicon fallbacks. Per-group callbacks live on group._chatSources
 * ({ onExpandedChange, onShowAllChange, renderToggle, controlledExpanded, controlledShowAll }).
 * Returns a cleanup that also closes an open preview.
 */
export function bindChatSources(root) {
  let current = null, openTimer = 0, closeTimer = 0;
  const closePreview = () => { clearTimeout(openTimer); clearTimeout(closeTimer); current?.entry.close(false); current = null; };
  const scheduleClose = () => { clearTimeout(openTimer); clearTimeout(closeTimer); closeTimer = setTimeout(closePreview, CLOSE_DELAY); };
  const openPreview = source => {
    if (current?.source === source) { clearTimeout(closeTimer); return; }
    closePreview();
    const trigger = source.querySelector('.chat-source__trigger');
    const icon = source.querySelector('.chat-source__icon, .chat-source__icon-fallback');
    const data = { href: trigger.getAttribute('href'), title: source.dataset.title, description: source.dataset.description, faviconUrl: icon?.tagName === 'IMG' ? icon.getAttribute('src') : '', icon: icon?.matches('span.chat-source__icon') ? icon.innerHTML : '' };
    const content = document.createElement('div');
    content.innerHTML = chatSourcePreviewHtml(data);
    // The proxy anchor keeps openPopover from writing aria-expanded onto the link.
    const entry = openPopover(content.firstElementChild, { getBoundingClientRect: () => trigger.getBoundingClientRect() }, { className: 'chat-source__preview', role: '', keepOthers: true, placement: 'bottom', align: 'start', onClose: () => { if (current?.entry === entry) current = null; } });
    entry.el.dataset.slot = 'chat-source-preview';
    entry.el.addEventListener('pointerenter', () => clearTimeout(closeTimer));
    entry.el.addEventListener('pointerleave', scheduleClose);
    current = { source, entry };
  };
  const previewOf = target => { const source = target?.closest?.('.chat-source[data-preview="true"]'); return source && root.contains(source) ? source : null; };
  const onOver = event => {
    const source = previewOf(event.target);
    if (!source || event.pointerType === 'touch') return;
    clearTimeout(closeTimer);
    if (current?.source === source) return;
    clearTimeout(openTimer);
    openTimer = setTimeout(() => openPreview(source), OPEN_DELAY);
  };
  const onOut = event => { const source = previewOf(event.target); if (source && !source.contains(event.relatedTarget)) scheduleClose(); };
  const onFocusIn = event => {
    const source = previewOf(event.target);
    const trigger = event.target.closest?.('.chat-source__trigger, .chat-sources__trigger, .chat-sources__toggle');
    if (trigger && root.contains(trigger)) trigger.dataset.focusVisible = String(isKeyboardModality());
    if (source && isKeyboardModality()) openPreview(source);
  };
  const onFocusOut = event => {
    event.target.removeAttribute?.('data-focus-visible');
    if (previewOf(event.target)) scheduleClose();
  };
  const onClick = event => {
    const trigger = event.target.closest('.chat-sources__trigger');
    const group = trigger?.closest('.chat-sources');
    if (group && root.contains(group)) {
      const next = group.dataset.expanded !== 'true', config = group._chatSources || {};
      if (!config.controlledExpanded) setSourcesExpanded(group, next);
      config.onExpandedChange?.(next);
      return;
    }
    const toggle = event.target.closest('.chat-sources__toggle');
    const list = toggle?.closest('.chat-sources__list');
    if (list && root.contains(list)) {
      const next = list.dataset.showAll !== 'true', config = list.closest('.chat-sources, [data-chat-sources-list]')?._chatSources || list._chatSources || {};
      if (!config.controlledShowAll) setSourcesShowAll(list, next, config.renderToggle);
      config.onShowAllChange?.(next);
    }
  };
  // A favicon that fails to load becomes the first-letter fallback (error events do not bubble).
  const onError = event => {
    const img = event.target;
    if (img.tagName !== 'IMG' || !img.matches('.chat-source__icon') || !root.contains(img)) return;
    img.outerHTML = `<span class="chat-source__icon-fallback" data-slot="chat-source-icon-fallback" aria-hidden="true">${esc(img.dataset.letter || '?')}</span>`;
  };
  const onKey = event => { if (event.key === 'Escape' && current) closePreview(); };
  const handlers = [['pointerover', onOver], ['pointerout', onOut], ['focusin', onFocusIn], ['focusout', onFocusOut], ['click', onClick], ['keydown', onKey]];
  for (const [type, fn] of handlers) root.addEventListener(type, fn);
  root.addEventListener('error', onError, true);
  return () => {
    closePreview();
    for (const [type, fn] of handlers) root.removeEventListener(type, fn);
    root.removeEventListener('error', onError, true);
  };
}

const fromHtml = html => { const holder = document.createElement('div'); holder.innerHTML = html; return holder.firstElementChild; };

/** One live chip. Options as chatSourceHtml. Returns { el, destroy }. */
export function createChatSource(source = {}) {
  const el = fromHtml(chatSourceHtml(source));
  const unbind = bindChatSources(el);
  return { el, destroy() { unbind(); el.remove(); } };
}

/**
 * A live list of chips without the disclosure (the HeroUI "Show more" demo). Options: sources,
 * maxVisible, defaultShowAll, showAll (controlled), onShowAllChange, renderToggle.
 * Returns { el, setSources, setShowAll, destroy }.
 */
export function createChatSourcesList(options = {}) {
  const { maxVisible, renderToggle = defaultToggle } = options;
  let showAll = options.showAll ?? options.defaultShowAll ?? false, sources = options.sources || [];
  const el = document.createElement('div');
  el.dataset.chatSourcesList = '';
  el.style.display = 'contents';
  el._chatSources = { renderToggle, controlledShowAll: options.showAll != null, onShowAllChange: next => { if (options.showAll == null) showAll = next; options.onShowAllChange?.(next); } };
  const render = () => { el.innerHTML = chatSourcesListHtml(sources, { maxVisible, showAll, renderToggle }); };
  render();
  const unbind = bindChatSources(el);
  return {
    el,
    setSources(next) { sources = next || []; render(); },
    setShowAll(next) { showAll = !!next; const list = el.querySelector('.chat-sources__list'); if (list) setSourcesShowAll(list, showAll, renderToggle); },
    destroy() { unbind(); el.remove(); },
  };
}

/**
 * A live ChatSources group. Options: sources, trigger (markup), headingLevel, defaultExpanded,
 * isExpanded (controlled), onExpandedChange, maxVisible, defaultShowAll, showAll (controlled),
 * onShowAllChange, renderToggle. Returns { el, setSources, setExpanded, setShowAll, destroy }.
 */
export function createChatSources(options = {}) {
  const { renderToggle = defaultToggle } = options;
  let expanded = options.isExpanded ?? options.defaultExpanded ?? false;
  let showAll = options.showAll ?? options.defaultShowAll ?? false;
  let sources = options.sources || [];
  const config = {
    renderToggle, controlledExpanded: options.isExpanded != null, controlledShowAll: options.showAll != null,
    onExpandedChange: next => { if (options.isExpanded == null) expanded = next; options.onExpandedChange?.(next); },
    onShowAllChange: next => { if (options.showAll == null) showAll = next; options.onShowAllChange?.(next); },
  };
  const build = () => { const node = fromHtml(chatSourcesHtml({ ...options, sources, expanded, showAll, renderToggle })); node._chatSources = config; return node; };
  let el = build();
  let unbind = bindChatSources(el);
  return {
    get el() { return el; },
    setSources(next) { sources = next || []; const node = build(); unbind(); el.replaceWith(node); el = node; unbind = bindChatSources(el); },
    setExpanded(next) { expanded = !!next; setSourcesExpanded(el, expanded); },
    setShowAll(next) { showAll = !!next; const list = el.querySelector('.chat-sources__list'); if (list) setSourcesShowAll(list, showAll, renderToggle); },
    destroy() { unbind(); el.remove(); },
  };
}
