// HeroUI Pro Radio Button Group (ADR 19): card-style single choice. Same engine as
// core/checkbox-button-group.js; the cards are <button role="radio"> with a roving tab stop:
// Tab enters on the chosen card, the arrow keys move and choose (WAI-ARIA APG radio group).
// Styles: core/radio-button-group.css.
import { buttonGroupHtml, mountButtonGroup } from './checkbox-button-group.js';

export { circleCheck } from './checkbox-button-group.js';

/**
 * Radio Button Group. Same options as createCheckboxButtonGroup, but value / defaultValue is one
 * value (string) and onChange(value, { item, value, event }) gets that value.
 * Returns { el, getValue, setValue, setItems, setDisabled, destroy }.
 */
export const createRadioButtonGroup = (options = {}) => {
  const template = document.createElement('template');
  template.innerHTML = buttonGroupHtml('radio', options);
  return mountButtonGroup('radio', template.content.firstElementChild, options);
};
/** The same group as an HTML string (template-string call sites); add the behaviour with mountRadioButtonGroup. */
export const radioButtonGroupHtml = (options = {}) => buttonGroupHtml('radio', options);
/** Adds the behaviour to markup from radioButtonGroupHtml. options: { onChange, items (only for render / Node content) }. */
export const mountRadioButtonGroup = (el, options = {}) => mountButtonGroup('radio', el, options);
