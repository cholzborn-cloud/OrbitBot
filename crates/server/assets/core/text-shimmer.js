// HeroUI Text Shimmer (ADR 19): animated label for streaming, thinking and loading text.
// Anatomy: .text-shimmer > .text-shimmer__text (readable) + .text-shimmer__highlight (inert copy that
// masks the sweeping highlight to the glyphs). Colour is currentColor, so it follows the parent.
// Styles: core/text-shimmer.css. Always change the text with setText(): both layers must match.
import { esc } from './ui.js';

/** Markup string: textShimmerHtml('Thinking…', { className: 'muted' }). */
export function textShimmerHtml(text, { className = '', spread = '' } = {}) {
  const style = spread ? ` style="--spread: ${esc(spread)}"` : '';
  return `<span class="text-shimmer${className ? ` ${esc(className)}` : ''}" data-slot="text-shimmer"${style}><span class="text-shimmer__text" data-slot="text-shimmer-text">${esc(text)}</span><span class="text-shimmer__highlight" data-slot="text-shimmer-highlight" aria-hidden="true" inert>${esc(text)}</span></span>`;
}

/** Element: createTextShimmer({ text, className, spread }) → <span class="text-shimmer">. */
export function createTextShimmer({ text = '', className = '', spread = '' } = {}) {
  const template = document.createElement('template');
  template.innerHTML = textShimmerHtml(text, { className, spread });
  return template.content.firstElementChild;
}

/** Replaces the text of a shimmer (both layers). Returns false when `el` is not a shimmer. */
export function setText(el, text) {
  const readable = el?.querySelector?.(':scope > .text-shimmer__text'), copy = el?.querySelector?.(':scope > .text-shimmer__highlight');
  if (!readable || !copy) return false;
  readable.textContent = text;
  copy.textContent = text;
  return true;
}
