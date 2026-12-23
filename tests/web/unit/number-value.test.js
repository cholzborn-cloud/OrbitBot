import { describe, expect, it } from 'vitest';
import css from '../../../crates/server/assets/core/number-value.css?raw';
import { createNumberValue, formatNumber, numberValueHtml } from '../../../crates/server/assets/core/number-value.js';

const US = { locale: 'en-US' };

describe('formatNumber', () => {
  it('formats like the HeroUI examples', () => {
    expect(formatNumber(228441, { ...US, style: 'currency', currency: 'USD' })).toBe('$228,441.00');
    expect(formatNumber(228441, { ...US, style: 'currency', currency: 'JPY' })).toBe('¥228,441');
    expect(formatNumber(0.033, { ...US, style: 'percent', maximumFractionDigits: 1 })).toBe('3.3%');
    expect(formatNumber(45678, { ...US, notation: 'compact' })).toBe('46K');
    expect(formatNumber(9876543210, { ...US, notation: 'compact' })).toBe('9.9B');
    expect([42, 0, -42].map(n => formatNumber(n, { ...US, signDisplay: 'exceptZero' }))).toEqual(['+42', '0', '-42']);
  });

  it('formatOptions win over the single props', () => {
    expect(formatNumber(-1234.56, { ...US, style: 'percent', formatOptions: { style: 'currency', currency: 'USD', currencySign: 'accounting' } })).toBe('($1,234.56)');
  });

  it('uses the given locale, a fallback for empty values and an own formatter', () => {
    expect(formatNumber(1234.5, { locale: 'de-DE' })).toBe('1.234,5');
    expect(formatNumber(null)).toBe('—');
    expect(formatNumber(undefined, { fallback: 'n/a' })).toBe('n/a');
    expect(formatNumber('12', US)).toBe('12');
    expect(formatNumber(17300000, { locale: 'de-DE', format: (n, locale) => `${(n / 1e6).toLocaleString(locale)} Mio.` })).toBe('17,3 Mio.');
  });
});

describe('number value element', () => {
  it('has the HeroUI parts and escapes prefix and suffix', () => {
    const host = document.createElement('div');
    host.innerHTML = numberValueHtml({ ...US, value: 99.99, style: 'currency', currency: 'USD', prefix: '<b>', suffix: ' /month' });
    const root = host.querySelector('.number-value[data-slot="number-value"]');
    expect(root.querySelector('.number-value__prefix').innerHTML).toBe('&lt;b&gt;');
    expect(root.querySelector('.number-value__value[data-slot="number-value-value"]').textContent).toBe('$99.99');
    expect(root.querySelector('.number-value__suffix').textContent).toBe(' /month');
    expect(root.textContent).toBe('<b>$99.99 /month');
  });

  it('leaves out empty prefix / suffix parts', () => {
    const host = document.createElement('div');
    host.innerHTML = numberValueHtml({ ...US, value: 1 });
    expect(host.querySelector('.number-value__prefix, .number-value__suffix')).toBeNull();
  });

  it('setValue, setOptions and the render function update the value part', () => {
    const value = createNumberValue({ ...US, value: 1, style: 'currency', currency: 'USD' });
    expect(value.el.textContent).toBe('$1.00');
    value.setValue(12.5);
    expect(value.el.textContent).toBe('$12.50');
    value.setOptions({ currency: 'EUR', suffix: ' total' });
    expect(value.el.textContent).toBe('€12.50 total');
    const rendered = createNumberValue({ ...US, value: 0.5, style: 'percent', render: formatted => `<em>${formatted}</em>` });
    expect(rendered.el.querySelector('.number-value__value em').textContent).toBe('50%');
  });

  it('draws tabular figures with the real stylesheet', () => {
    const style = document.createElement('style');
    style.textContent = css;
    const value = createNumberValue({ ...US, value: 1111, suffix: ' tasks' });
    document.head.append(style); document.body.append(value.el);
    expect(getComputedStyle(value.el).fontVariantNumeric).toBe('tabular-nums');
    expect(getComputedStyle(value.el).display).toBe('inline'); // a flex box would drop the space in ' tasks'
    style.remove(); value.destroy();
  });
});
