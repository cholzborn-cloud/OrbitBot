// HeroUI Emoji Reaction Button (ADR 19): a toggle pill with an emoji and its count.
// Anatomy: button.emoji-reaction-button > span.emoji-reaction-button__emoji + span.emoji-reaction-button__count.
// Toggle semantics as React Aria ToggleButton: aria-pressed + data-selected. Styles: core/emoji-reaction-button.css.
// Two ways in: emojiReactionButtonHtml() for template-string markup (works with zero JS: CSS covers hover,
// press and focus; the app handles clicks by delegation), createEmojiReactionButton() for a live element.
import { t } from './i18n.js';
import { pressStates } from './popover.js';
import { esc } from './ui.js';

const SIZES = new Set(['sm', 'md', 'lg']);

/** Default accessible name: "👍 · 5 reactions" (+ hint when it is your own). */
export const reactionLabel = (emoji, count, selected) => {
  const amount = count == null ? '' : ` · ${count} ${count === 1 ? t('Reaktion', 'reaction') : t('Reaktionen', 'reactions')}`;
  return `${emoji}${amount}${selected ? t(' · Eigene Reaktion entfernen', ' · Remove your reaction') : ''}`;
};

const attrString = attrs => Object.entries(attrs || {}).filter(([, value]) => value != null && value !== false)
  .map(([name, value]) => (value === true ? ` ${esc(name)}` : ` ${esc(name)}="${esc(value)}"`)).join('');

/**
 * Markup string. count: number or null (no count element). attrs: extra attributes, e.g. { 'data-reaction': '👍' }.
 * emojiReactionButtonHtml({ emoji: '👍', count: 5, selected: true, attrs: { 'data-reaction': '👍' } })
 */
export function emojiReactionButtonHtml({ emoji = '', count = null, selected = false, size = 'md', disabled = false, readOnly = false, label = '', className = '', attrs = {} } = {}) {
  const variant = SIZES.has(size) ? size : 'md';
  return `<button type="button" class="emoji-reaction-button emoji-reaction-button--${variant}${className ? ` ${esc(className)}` : ''}" data-slot="emoji-reaction-button" aria-pressed="${selected ? 'true' : 'false'}"${selected ? ' data-selected="true"' : ''}${readOnly ? ' data-readonly="true" aria-readonly="true"' : ''}${disabled ? ' disabled data-disabled="true"' : ''} aria-label="${esc(label || reactionLabel(emoji, count, selected))}"${attrString(attrs)}><span class="emoji-reaction-button__emoji" data-slot="emoji-reaction-button-emoji" aria-hidden="true">${esc(emoji)}</span>${count == null ? '' : `<span class="emoji-reaction-button__count" data-slot="emoji-reaction-button-count" aria-hidden="true">${esc(count)}</span>`}</button>`;
}

/**
 * Live toggle. Uncontrolled (defaultSelected): a press flips the state and, with countFollows (default),
 * moves the count by one. Controlled (selected given): a press only calls onChange(next); call setSelected().
 * Returns { el, isSelected, setSelected, setCount, setDisabled, setReadOnly, destroy }.
 */
export function createEmojiReactionButton(options = {}) {
  const { emoji = '', size = 'md', label = '', className = '', attrs = {}, onChange, countFollows = true } = options;
  const controlled = typeof options.selected === 'boolean';
  let selected = controlled ? options.selected : !!options.defaultSelected;
  let count = options.count ?? null, disabled = !!(options.isDisabled ?? options.disabled), readOnly = !!(options.isReadOnly ?? options.readOnly);
  const template = document.createElement('template');
  template.innerHTML = emojiReactionButtonHtml({ emoji, count, selected, size, disabled, readOnly, label, className, attrs });
  const el = template.content.firstElementChild;

  const render = () => {
    el.setAttribute('aria-pressed', String(selected));
    if (selected) el.dataset.selected = 'true'; else el.removeAttribute('data-selected');
    let counter = el.querySelector('.emoji-reaction-button__count');
    if (count == null) counter?.remove();
    else {
      if (!counter) { counter = document.createElement('span'); counter.className = 'emoji-reaction-button__count'; counter.dataset.slot = 'emoji-reaction-button-count'; counter.setAttribute('aria-hidden', 'true'); el.append(counter); }
      counter.textContent = String(count);
    }
    if (!label) el.setAttribute('aria-label', reactionLabel(emoji, count, selected));
    el.disabled = disabled;
    if (disabled) el.dataset.disabled = 'true'; else el.removeAttribute('data-disabled');
    if (readOnly) { el.dataset.readonly = 'true'; el.setAttribute('aria-readonly', 'true'); } else { el.removeAttribute('data-readonly'); el.removeAttribute('aria-readonly'); }
  };

  const onClick = event => {
    if (readOnly || disabled) { event.preventDefault(); return; }
    const next = !selected;
    if (!controlled) {
      if (countFollows && count != null) count = Math.max(0, count + (next ? 1 : -1));
      selected = next;
      render();
    }
    onChange?.(next);
  };
  // Read-only: pointer-events are off in CSS, but Enter/Space would still click.
  const onKey = event => { if (readOnly && (event.key === 'Enter' || event.key === ' ')) event.preventDefault(); };
  el.addEventListener('click', onClick);
  el.addEventListener('keydown', onKey);
  const stopStates = pressStates(el);

  return {
    el,
    isSelected: () => selected,
    setSelected(value) { selected = !!value; render(); },
    setCount(value) { count = value ?? null; render(); },
    setDisabled(value) { disabled = !!value; render(); },
    setReadOnly(value) { readOnly = !!value; render(); },
    destroy() { el.removeEventListener('click', onClick); el.removeEventListener('keydown', onKey); stopStates(); },
  };
}
