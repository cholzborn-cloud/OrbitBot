// HeroUI Pro Inline Select (ADR 19): a ghost select that blends into surrounding text (headers,
// composer, pickers). Value plus chevrons; the list box opens through core/popover.js. Same element
// contract and keyboard as the cell select (core/cell-select.js): `.value`, `.disabled`, `.options`,
// `setOptions()`, `.trigger`, `.focus()`, a bubbling `change` event, <option> children in markup.
import { buildSelect, SelectElement, selectMarkup } from './cell-select.js';

/** <orbit-inline-select>: the trigger is value plus indicator. */
class InlineSelectElement extends SelectElement {
  static kind = 'inline-select';
}
if (!customElements.get('orbit-inline-select')) customElements.define('orbit-inline-select', InlineSelectElement);

/**
 * Markup of an inline select for templates: id, options, value, label (accessible name), className, disabled,
 * placeholder, placement ('bottom end' default, e.g. 'top start'), multiple, invalid.
 */
export const inlineSelectHtml = (options = {}) => selectMarkup('orbit-inline-select', options);

/**
 * An inline select element (<orbit-inline-select>). Same options as inlineSelectHtml() plus onChange(value, element),
 * renderValue(selectedOptions, element) → HTML, renderItem(option, element) → HTML and indicator (HTML, or false for none).
 */
export const createInlineSelect = (options = {}) => buildSelect('orbit-inline-select', options);
