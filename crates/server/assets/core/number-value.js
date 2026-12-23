// HeroUI Pro Number Value (ADR 19): a locale-aware number (Intl.NumberFormat) with an optional
// prefix and suffix. The locale follows the app language (core/i18n.js: de-DE or en-GB) unless
// `locale` is given. Styles: core/number-value.css.
import { esc } from './ui.js';
import { lang } from './i18n.js';

/** The app's number locale: de-DE, or en-GB when the app is in English. */
export const appLocale = () => (lang === 'en' ? 'en-GB' : 'de-DE');
const FORMAT_KEYS = ['style', 'currency', 'unit', 'notation', 'signDisplay', 'minimumFractionDigits', 'maximumFractionDigits'];
const cache = new Map();

/**
 * Formats `value` like NumberValue. options: style ('decimal' | 'currency' | 'percent' | 'unit'), currency, unit,
 * notation ('standard' | 'compact' | 'scientific' | 'engineering'), signDisplay, minimumFractionDigits,
 * maximumFractionDigits, locale, formatOptions (passed to Intl.NumberFormat, wins over the single props),
 * fallback (text for null / undefined / NaN, default '—'), format(value, locale) (own formatter, e.g. "17,3 Mio.").
 */
export function formatNumber(value, options = {}) {
  const { locale = appLocale(), formatOptions, fallback = '—', format } = options;
  const number = typeof value === 'string' && value.trim() !== '' ? Number(value) : value;
  if (number == null || typeof number !== 'number' || Number.isNaN(number)) return fallback;
  if (format) return format(number, locale);
  const own = Object.fromEntries(FORMAT_KEYS.filter(key => options[key] !== undefined).map(key => [key, options[key]]));
  const settings = { ...own, ...formatOptions };
  const key = `${locale}|${JSON.stringify(settings)}`;
  if (!cache.has(key)) cache.set(key, new Intl.NumberFormat(locale, settings));
  return cache.get(key).format(number);
}

const part = (slot, text, html) => (html ?? (text != null && text !== '' ? esc(text) : null)) == null ? ''
  : `<span class="number-value__${slot}" data-slot="number-value-${slot}">${html ?? esc(text)}</span>`;

/**
 * HTML string of a NumberValue: <span class="number-value"> with __prefix, __value and __suffix.
 * options: value plus the formatNumber options, prefix / suffix (text, escaped) or prefixHtml / suffixHtml (trusted markup),
 * className, label (aria-label, e.g. when the suffix is an icon).
 */
export function numberValueHtml(options = {}) {
  const { value, prefix, suffix, prefixHtml, suffixHtml, className = '', label = '' } = options;
  return `<span class="number-value${className ? ` ${esc(className)}` : ''}" data-slot="number-value"${label ? ` aria-label="${esc(label)}"` : ''}>${part('prefix', prefix, prefixHtml)}<span class="number-value__value" data-slot="number-value-value">${esc(formatNumber(value, options))}</span>${part('suffix', suffix, suffixHtml)}</span>`;
}

/**
 * NumberValue element. Same options as numberValueHtml, plus render(formatted, value) → markup | Node
 * (HeroUI's render-function children: replaces the value part). Returns { el, setValue, setOptions, destroy }.
 */
export function createNumberValue(options = {}) {
  let opts = { ...options };
  const template = document.createElement('template');
  template.innerHTML = numberValueHtml(opts);
  const el = template.content.firstElementChild;
  const draw = () => {
    const slot = el.querySelector('.number-value__value');
    const formatted = formatNumber(opts.value, opts);
    el.dataset.value = opts.value ?? '';
    if (!opts.render) { slot.textContent = formatted; return; }
    const own = opts.render(formatted, opts.value);
    if (own instanceof Node) slot.replaceChildren(own); else slot.innerHTML = own ?? '';
  };
  draw();
  return {
    el,
    /** Shows a new number (no animation, like HeroUI). */
    setValue(value) { opts.value = value; draw(); },
    /** Changes format options, prefix or suffix. */
    setOptions(next) {
      opts = { ...opts, ...next };
      template.innerHTML = numberValueHtml(opts);
      el.replaceChildren(...template.content.firstElementChild.childNodes);
      draw();
    },
    destroy() { el.remove(); },
  };
}
