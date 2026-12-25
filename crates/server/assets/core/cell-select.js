// HeroUI Pro Cell Select (ADR 19): a select styled as a settings cell. Label left, value right,
// chevrons, and a list box popover. The base class here is also the select of inline-select.js.
// It keeps the <orbit-dropdown> contract (core/ui.js), so call sites swap 1:1: `.value`, `.disabled`,
// `.options`, `setOptions(options, value)`, `.trigger`, `.focus()`, <option> children in markup and a
// bubbling `change` event that only fires on a real change. `label` stays the accessible name; the
// visible leading text of a cell is `cellLabel` (attribute `cell-label`).
// Keyboard (React Aria Select): Enter, Space, ArrowDown open on the chosen row, ArrowUp on the last;
// ArrowLeft / ArrowRight and type-ahead change a closed single select directly. In the list:
// arrows, Home, End, type-ahead, Enter / Space choose; Escape closes and focus returns to the trigger; Tab closes
// and moves on from the trigger's place in the page (Shift+Tab: back), like React Aria.
import { lang, t } from './i18n.js';
import { svg } from './icons.js';
import { isKeyboardModality, listNavigation, openPopover, pressStates } from './popover.js';
import { esc, searchField } from './ui.js';

/** HeroUI's default indicator, ChevronsExpandVertical (Gravity UI icons, MIT): two chevrons at the top and bottom edge. */
export const chevronsUpDown = (size = 12, className = '') => {
  const icon = svg('chevronsExpandVertical', size);
  return className ? icon.replace('<svg ', `<svg class="${className}" `) : icon;
};

/** One option: `[value, label]`, `'text'` or `{ value, label, description, disabled, ...extra }` (extra fields reach renderItem / renderValue). */
export const normalizeOption = option => {
  if (Array.isArray(option)) return { value: String(option[0]), label: String(option[1] ?? option[0]) };
  if (option && typeof option === 'object') return { ...option, value: String(option.value), label: String(option.label ?? option.value) };
  return { value: String(option), label: String(option) };
};

let ids = 0;
const PLACEMENTS = new Set(['top', 'bottom', 'left', 'right']);

/** The shared select element. Subclasses set `static kind` ('cell-select' / 'inline-select') and build their own trigger parts. */
export class SelectElement extends HTMLElement {
  static kind = 'select';
  static observedAttributes = ['disabled', 'label', 'cell-label', 'placeholder', 'variant', 'invalid', 'name'];
  #options = [];
  #values = [];
  #parsed = false;
  #config = {};
  #trigger = null;
  #value = null;
  #indicator = null;
  #popover = null;
  #nav = null;
  #unpress = null;
  #typed = '';
  #typedAt = 0;
  #spacePickAt = 0;
  #onListKey = null;
  #fields = null;

  get kind() { return this.constructor.kind; }
  get multiple() { return this.getAttribute('selection-mode') === 'multiple'; }

  /** Reads the <option> children once (also before the element is in the page). */
  #parse() {
    if (this.#parsed) return;
    this.#parsed = true;
    const options = [...this.children].filter(child => child.tagName === 'OPTION');
    this.#options = options.map(option => ({
      value: option.getAttribute('value') ?? option.textContent,
      label: option.textContent,
      ...(option.dataset.search ? { search: option.dataset.search } : {}),
      ...(option.dataset.description ? { description: option.dataset.description } : {}),
      ...(option.hasAttribute('disabled') ? { disabled: true } : {}),
    }));
    const chosen = options.filter(option => option.hasAttribute('selected')).map(option => option.getAttribute('value') ?? option.textContent);
    this.#values = this.multiple ? chosen : chosen.slice(0, 1);
    this.#fallback();
  }

  /** Like a <select>: without a chosen value the first option counts, unless a placeholder or multiple selection allows "nothing". */
  #fallback() {
    this.#values = this.#values.filter(value => this.#options.some(option => option.value === value));
    if (!this.#values.length && !this.multiple && !this.hasAttribute('placeholder') && this.#options.length) this.#values = [this.#options[0].value];
  }

  /**
   * JS-only hooks: onChange(value, element), renderValue(selected[], element) → HTML, renderItem(option) → HTML,
   * indicator (HTML or false), controlled (true: a choice only reports through onChange / `change`, the owner sets
   * `.value`), locale (of the "A and B" list of a multiple select; default: the app language), triggerAttrs (extra
   * attributes on the trigger), popoverClassName (extra class on the popover).
   */
  configure(config = {}) {
    const built = !!this.#trigger;
    Object.assign(this.#config, config);
    this.#build();
    if (built && 'indicator' in config) this.#buildIndicator();
    for (const [name, value] of Object.entries(config.triggerAttrs || {})) if (value != null && value !== false) this.#trigger.setAttribute(name, value === true ? '' : value);
    this.#sync();
    return this;
  }

  connectedCallback() { this.#build(); }

  /** Builds the trigger once: on connect, or right away for create*() so `.trigger` exists before the element is in the page. */
  #build() {
    this.#parse();
    this.classList.add('select', 'select--primary', this.kind);
    this.dataset.slot = this.kind;
    if (this.#trigger) return;
    const k = this.kind, id = `${k}-${++ids}`;
    this.#trigger = document.createElement('button');
    this.#trigger.type = 'button';
    this.#trigger.id = `${id}-trigger`;
    this.#trigger.className = `select__trigger ${k}__trigger`;
    this.#trigger.dataset.slot = `${k}-trigger`;
    this.#trigger.setAttribute('aria-haspopup', 'listbox');
    this.#trigger.setAttribute('aria-expanded', 'false');
    this.#value = document.createElement('span');
    this.#value.id = `${id}-value`;
    this.#value.className = `select__value ${k}__value`;
    this.#value.dataset.slot = `${k}-value`;
    this.#trigger.setAttribute('aria-labelledby', `${this.#trigger.id} ${this.#value.id}`);
    this.buildTrigger(this.#trigger, this.#value);
    this.#buildIndicator();
    this.#trigger.addEventListener('click', event => {
      // Space chooses a row on keydown; its keyup would "click" the refocused trigger and reopen the list.
      if (!this.#popover && event.detail === 0 && Date.now() - this.#spacePickAt < 300) return;
      if (this.#popover) this.close(); else this.open('selected');
    });
    this.#trigger.addEventListener('keydown', event => this.#onTriggerKey(event));
    this.#unpress = pressStates(this.#trigger);
    this.replaceChildren(this.#trigger);
    for (const name of SelectElement.observedAttributes) this.attributeChangedCallback(name);
    this.#sync();
  }

  disconnectedCallback() { this.close(false); }

  /** Subclass hook: put the parts into the trigger (the value span is given). */
  buildTrigger(trigger, value) { trigger.append(value); }

  #buildIndicator() {
    this.#indicator?.remove();
    const custom = this.#config.indicator;
    if (custom === false) { this.#indicator = null; return; }
    const holder = document.createElement('template');
    holder.innerHTML = (custom ?? chevronsUpDown(12)).trim();
    this.#indicator = holder.content.firstElementChild;
    if (!this.#indicator) return;
    this.#indicator.classList.add('select__indicator', `${this.kind}__indicator`);
    this.#indicator.dataset.slot = 'select-indicator';
    this.#indicator.setAttribute('aria-hidden', 'true');
    if (this.#popover) this.#indicator.dataset.open = 'true';
    this.#trigger.append(this.#indicator);
  }

  attributeChangedCallback(name) {
    if (!this.#trigger) return;
    if (name === 'disabled') {
      const off = this.hasAttribute('disabled');
      this.#trigger.disabled = off;
      this.toggleAttribute('data-disabled', off);
      if (off) this.close(false);
      this.#syncFields();
    } else if (name === 'label' || name === 'cell-label') {
      const text = this.getAttribute('label') || this.getAttribute('cell-label');
      if (text) this.#trigger.setAttribute('aria-label', text); else this.#trigger.removeAttribute('aria-label');
      this.labelChanged?.(this.getAttribute('cell-label') || '');
    } else if (name === 'invalid') {
      const bad = this.hasAttribute('invalid');
      if (bad) this.dataset.invalid = 'true'; else delete this.dataset.invalid;
      if (bad) this.#trigger.setAttribute('aria-invalid', 'true'); else this.#trigger.removeAttribute('aria-invalid');
    } else if (name === 'variant') this.variantChanged?.(this.getAttribute('variant') || 'default');
    else if (name === 'placeholder') { this.#fallback(); this.#sync(); }
    else if (name === 'name') this.#sync();
  }

  get value() { this.#parse(); return this.multiple ? [...this.#values] : (this.#values[0] ?? ''); }
  set value(next) {
    this.#parse();
    const list = (Array.isArray(next) ? next : next == null || next === '' ? [] : [next]).map(String);
    this.#values = list.filter(value => this.#options.some(option => option.value === value));
    if (!this.multiple) this.#values = this.#values.slice(0, 1);
    this.#sync();
  }
  /** The chosen values as an array (single and multiple). */
  get values() { this.#parse(); return [...this.#values]; }
  set values(list) { this.value = this.multiple ? list : list?.[0]; }
  get selectedOptions() { this.#parse(); return this.#options.filter(option => this.#values.includes(option.value)); }
  get disabled() { return this.hasAttribute('disabled'); }
  set disabled(on) { this.toggleAttribute('disabled', !!on); }
  get options() { this.#parse(); return this.#options.map(option => ({ ...option })); }
  get trigger() { return this.#trigger; }
  get isOpen() { return !!this.#popover; }

  /** Replaces the choices and the chosen value (the first choice when `value` is not among them, like a <select>). */
  setOptions(options, value) {
    this.#parsed = true;
    this.#options = (options || []).map(normalizeOption);
    this.#values = (Array.isArray(value) ? value : value == null ? [] : [value]).map(String);
    if (!this.multiple) this.#values = this.#values.slice(0, 1);
    this.#fallback();
    this.#sync();
    if (this.#popover) this.#renderList();
  }

  focus(options) { this.#trigger?.focus(options); }

  #sync() {
    if (!this.#value) return;
    const chosen = this.selectedOptions;
    const empty = !chosen.length;
    if (this.#config.renderValue && !empty) this.#value.innerHTML = this.#config.renderValue(chosen, this);
    else if (empty) this.#value.textContent = this.getAttribute('placeholder') || t('Auswählen', 'Select an item');
    else this.#value.textContent = chosen.length === 1 ? chosen[0].label : new Intl.ListFormat(this.#config.locale || lang, { type: 'conjunction' }).format(chosen.map(option => option.label));
    if (empty) this.#value.dataset.placeholder = 'true'; else delete this.#value.dataset.placeholder;
    this.#markRows();
    this.#syncFields();
  }

  /** With a `name`, hidden inputs carry the chosen values into a surrounding <form> (one per value, like <select multiple>). */
  /** Marks the rows of an open list as chosen or not (without rebuilding them, so focus stays on its row). */
  #markRows() {
    for (const item of this.#popover?.el.querySelectorAll('.list-box-item') || []) {
      const on = this.#values.includes(this.#options[Number(item.dataset.index)]?.value);
      item.setAttribute('aria-selected', String(on));
      if (on) item.dataset.selected = 'true'; else item.removeAttribute('data-selected');
    }
  }

  #syncFields() {
    const name = this.getAttribute('name');
    if (!name) { this.#fields?.remove(); this.#fields = null; return; }
    if (!this.#fields) { this.#fields = document.createElement('span'); this.#fields.hidden = true; this.#fields.dataset.slot = 'select-fields'; }
    if (this.#fields.parentNode !== this) this.append(this.#fields);
    this.#fields.replaceChildren(...this.#values.map(value => Object.assign(document.createElement('input'), { type: 'hidden', name, value, disabled: this.disabled })));
  }

  #itemHtml(option, index) {
    const selected = this.#values.includes(option.value);
    const body = this.#config.renderItem ? this.#config.renderItem(option, this)
      : option.description ? `<span class="list-box-item__content"><span data-slot="label">${esc(option.label)}</span><span data-slot="description">${esc(option.description)}</span></span>`
        : `<span data-slot="label">${esc(option.label)}</span>`;
    return `<div class="list-box-item" data-slot="list-box-item" role="option" id="${this.#trigger.id}-option-${index}" data-index="${index}" data-value="${esc(option.value)}" aria-selected="${selected}"${selected ? ' data-selected="true"' : ''}${option.disabled ? ' data-disabled="true" aria-disabled="true"' : ''}>${body}<span class="list-box-item__indicator" data-slot="list-box-item-indicator" aria-hidden="true">${svg('check', 16)}</span></div>`;
  }

  #renderList() {
    const list = this.#popover.el.querySelector('.list-box');
    list.innerHTML = this.#options.map((option, index) => this.#itemHtml(option, index)).join('');
    for (const item of list.children) item.tabIndex = -1;
  }

  /** Opens the list. `focus`: 'selected' (default) | 'first' | 'last'. */
  open(focus = 'selected') {
    if (this.disabled || this.#popover || !this.#trigger || !this.#options.length) return;
    const list = document.createElement('div');
    list.className = 'list-box';
    list.dataset.slot = 'list-box';
    list.setAttribute('role', 'listbox');
    list.id = `${this.#trigger.id}-list`;
    const name = this.getAttribute('label') || this.getAttribute('cell-label');
    if (name) list.setAttribute('aria-label', name); else list.setAttribute('aria-labelledby', this.#trigger.id);
    if (this.multiple) list.setAttribute('aria-multiselectable', 'true');
    const raw = (this.getAttribute('placement') || 'bottom end').split(/\s+/);
    const placement = PLACEMENTS.has(raw[0]) ? raw[0] : 'bottom';
    const align = raw[1] === 'start' || raw[1] === 'end' ? raw[1] : 'center';
    this.#popover = openPopover(list, this.#trigger, {
      placement, align, matchWidth: this.kind === 'cell-select', role: '', closeOnTab: false,
      className: `select__popover ${this.kind}__popover${this.#config.popoverClassName ? ` ${this.#config.popoverClassName}` : ''}`,
      keepOthers: !!this.closest('.popover'),
      onClose: () => this.#closed(),
    });
    this.#popover.el.dataset.slot = `${this.kind}-popover`;
    this.#renderList();
    this.#popover.update();
    this.#trigger.setAttribute('aria-controls', list.id);
    for (const element of [this, this.#trigger, this.#indicator]) if (element) element.dataset.open = 'true';
    this.#nav = listNavigation(list, { itemSelector: '.list-box-item', focusOnHover: !this.hasAttribute('search'), onAction: (item, event) => this.#pick(item, event) });
    // Tab: close and put focus back on the trigger before the browser's own Tab step, so it continues from there.
    this.#onListKey = event => { if (event.key === 'Tab' && !event.defaultPrevented) this.close(); };
    list.addEventListener('keydown', this.#onListKey);
    if (this.hasAttribute('search')) {
      this.#addSearch(list);
      return;
    }
    const keyboard = isKeyboardModality();
    const rows = [...list.querySelectorAll('.list-box-item:not([data-disabled="true"])')];
    if (focus === 'last') this.#nav.focus(rows.at(-1), keyboard);
    else if (focus === 'first') this.#nav.focus(rows[0], keyboard);
    else this.#nav.focusFirst(keyboard);
  }

  #addSearch(list) {
    const pop = this.#popover;
    const matches = () => [...list.querySelectorAll('[role="option"]:not([hidden], [data-disabled="true"])')];
    const empty = document.createElement('div');
    empty.className = 'select__empty';
    empty.setAttribute('role', 'status');
    empty.hidden = true;
    empty.textContent = t('Keine Treffer', 'No results');
    const field = searchField({
      placeholder: this.getAttribute('search'),
      onInput: value => {
        const query = value.trim().toLocaleLowerCase();
        for (const row of list.children) {
          const option = this.#options[row.dataset.index];
          row.hidden = ![option.label, option.value, option.search].some(text => text?.toLocaleLowerCase().includes(query));
        }
        empty.hidden = !!matches().length;
        pop.update();
      },
    });
    const input = field.querySelector('input');
    input.setAttribute('aria-controls', list.id);
    field.querySelector('button').tabIndex = -1;
    field.addEventListener('keydown', event => {
      if (event.isComposing) return;
      if (event.key === 'Tab') { this.close(); return; }
      const rows = matches();
      if (!rows.length) return;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        this.#nav.focus(event.key === 'ArrowDown' ? rows[0] : rows.at(-1), true);
      } else if (event.key === 'Enter' && event.target === input && input.value.trim()) {
        event.preventDefault();
        this.#pick(rows[0], event);
      }
    });
    list.addEventListener('keydown', event => {
      if (event.key === 'ArrowUp' && event.target === matches()[0]) {
        event.preventDefault();
        event.stopImmediatePropagation();
        input.focus();
      }
    }, true);
    pop.el.classList.add('select__popover--search');
    list.before(field);
    list.after(empty);
    pop.update();
    input.focus({ preventScroll: true });
  }

  /** Closes the list; focus returns to the trigger unless `restoreFocus` is false. */
  close(restoreFocus = true) { this.#popover?.close(restoreFocus); }

  #closed() {
    if (this.#onListKey) this.#popover?.el.querySelector('.list-box')?.removeEventListener('keydown', this.#onListKey);
    this.#onListKey = null;
    this.#nav?.destroy();
    this.#nav = null;
    this.#popover = null;
    this.#trigger?.removeAttribute('aria-controls');
    for (const element of [this, this.#trigger, this.#indicator]) element?.removeAttribute('data-open');
  }

  #pick(item, event) {
    const option = this.#options[Number(item.dataset.index)];
    if (!option || option.disabled) return;
    if (!this.multiple) {
      if (event?.key === ' ') this.#spacePickAt = Date.now();
      this.close();
      this.#commit([option.value]);
      return;
    }
    const next = this.#values.includes(option.value) ? this.#values.filter(value => value !== option.value) : [...this.#values, option.value];
    this.#commit(this.#options.filter(entry => next.includes(entry.value)).map(entry => entry.value));
    this.#popover?.update();
  }

  #commit(next) {
    const changed = next.length !== this.#values.length || next.some((value, index) => value !== this.#values[index]);
    if (!changed) return;
    // Controlled: report the wish only (`.value` is still the old one); the owner sets `.value` to accept it.
    const wanted = this.multiple ? [...next] : (next[0] ?? '');
    if (this.#config.controlled) {
      this.dispatchEvent(new CustomEvent('change', { bubbles: true, detail: { value: wanted } }));
      this.#config.onChange?.(wanted, this);
      return;
    }
    this.#values = next;
    this.#sync();
    this.dispatchEvent(new Event('change', { bubbles: true }));
    this.#config.onChange?.(this.value, this);
  }

  #onTriggerKey(event) {
    if (this.disabled || this.#popover) return;
    const { key } = event;
    if (key === 'ArrowDown' || key === 'ArrowUp') {
      event.preventDefault();
      event.stopPropagation();
      this.open(key === 'ArrowUp' && !this.#values.length ? 'last' : 'selected');
      return;
    }
    if (this.multiple || this.hasAttribute('search')) return;
    const enabled = this.#options.filter(option => !option.disabled);
    if (!enabled.length) return;
    const index = enabled.findIndex(option => option.value === this.#values[0]);
    if (key === 'ArrowLeft' || key === 'ArrowRight') {
      event.preventDefault();
      const target = enabled[key === 'ArrowRight' ? Math.min(enabled.length - 1, index + 1) : Math.max(0, index - 1)];
      if (target) this.#commit([target.value]);
    } else if (key.length === 1 && key !== ' ' && !event.metaKey && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      event.stopPropagation();
      const now = Date.now();
      if (now - this.#typedAt > 700) this.#typed = '';
      this.#typedAt = now;
      this.#typed += key.toLocaleLowerCase();
      const start = Math.max(0, index) + (this.#typed.length === 1 ? 1 : 0);
      const target = [...enabled.slice(start), ...enabled.slice(0, start)].find(option => option.label.trim().toLocaleLowerCase().startsWith(this.#typed));
      if (target) this.#commit([target.value]);
    }
  }

  /** Closes the list, removes listeners and the element. */
  destroy() {
    this.close(false);
    this.#unpress?.();
    this.remove();
  }
}

/** <orbit-cell-select>: the cell trigger is label, value, indicator; `variant` default | secondary. */
class CellSelectElement extends SelectElement {
  static kind = 'cell-select';
  #label = null;
  buildTrigger(trigger, value) {
    this.#label = document.createElement('span');
    this.#label.className = 'cell-select__label';
    this.#label.dataset.slot = 'cell-select-label';
    this.#label.id = `${trigger.id.replace(/-trigger$/, '')}-label`;
    trigger.append(this.#label, value);
  }
  labelChanged(text) {
    if (!this.#label) return;
    this.#label.textContent = text;
    this.#label.hidden = !text;
  }
  variantChanged(variant) {
    const trigger = this.trigger;
    trigger.classList.remove('cell-select__trigger--default', 'cell-select__trigger--secondary');
    trigger.classList.add(`cell-select__trigger--${variant === 'secondary' ? 'secondary' : 'default'}`);
  }
}
if (!customElements.get('orbit-cell-select')) customElements.define('orbit-cell-select', CellSelectElement);

/** Shared markup builder of both selects (attributes are escaped, options become <option> children). */
export function selectMarkup(tag, { id = '', options = [], value = '', label = '', cellLabel = '', className = '', disabled = false, variant = '', placeholder = '', placement = '', search = '', multiple = false, invalid = false, name = '' } = {}) {
  const chosen = new Set((Array.isArray(value) ? value : [value]).map(String));
  const attrs = [
    id && `id="${esc(id)}"`, className && `class="${esc(className)}"`, label && `label="${esc(label)}"`, cellLabel && `cell-label="${esc(cellLabel)}"`,
    variant && `variant="${esc(variant)}"`, placeholder && `placeholder="${esc(placeholder)}"`, placement && `placement="${esc(placement)}"`,
    search && `search="${esc(search)}"`, multiple && 'selection-mode="multiple"', disabled && 'disabled', invalid && 'invalid', name && `name="${esc(name)}"`,
  ].filter(Boolean).join(' ');
  const rows = options.map(normalizeOption).map(option => `<option value="${esc(option.value)}"${chosen.has(option.value) ? ' selected' : ''}${option.search ? ` data-search="${esc(option.search)}"` : ''}${option.description ? ` data-description="${esc(option.description)}"` : ''}${option.disabled ? ' disabled' : ''}>${esc(option.label)}</option>`).join('');
  return `<${tag}${attrs ? ` ${attrs}` : ''}>${rows}</${tag}>`;
}

/** Shared element builder: markup, then the JS-only hooks. */
export function buildSelect(tag, options = {}) {
  const holder = document.createElement('template');
  holder.innerHTML = selectMarkup(tag, options);
  const element = document.importNode(holder.content.firstElementChild, true);
  element.setOptions(options.options || [], options.value); // keeps the extra option fields (markup only carries value, label, description)
  const { onChange, renderValue, renderItem, indicator, controlled, locale, triggerAttrs, popoverClassName } = options;
  element.configure({ onChange, renderValue, renderItem, controlled, locale, triggerAttrs, popoverClassName, ...('indicator' in options ? { indicator } : {}) });
  return element;
}

/**
 * Markup of a cell select for templates. Options as in dropdownHtml(): id, options, value, label (accessible name),
 * className, disabled; plus cellLabel (visible leading text), variant ('default' | 'secondary'), placeholder,
 * placement (default bottom end), search (placeholder), multiple, invalid, name (form field: hidden inputs carry the value).
 */
export const cellSelectHtml = (options = {}) => selectMarkup('orbit-cell-select', options);

/**
 * A cell select element (<orbit-cell-select>). Same options as cellSelectHtml() plus onChange(value, element),
 * renderValue(selectedOptions, element) → HTML, renderItem(option, element) → HTML, indicator (HTML, or false for none),
 * controlled, locale, triggerAttrs and popoverClassName (see SelectElement.configure).
 */
export const createCellSelect = (options = {}) => buildSelect('orbit-cell-select', options);
