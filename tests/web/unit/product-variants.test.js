import { afterEach, describe, expect, it } from 'vitest';
import reader from '../../../crates/server/src/bin/botctl/product.js?raw';
import shirt from '../fixtures/shop-pages/shirt.html?raw';
import phone from '../fixtures/shop-pages/phone.html?raw';
import plain from '../fixtures/shop-pages/plain.html?raw';
import form from '../fixtures/shop-pages/form.html?raw';
import shopData from '../fixtures/shop-pages/shopdata.html?raw';
import hostile from '../fixtures/shop-pages/hostile.html?raw';
import { choose, faceOf, goneOf, labelOf, moreText, orderOf, pickerHtml, pickOf, valueState, viewOf } from '../../../crates/server/assets/core/product-variants.js';

// What `botctl product` reads of the choices on a shop page, and what a choice means in the app.
const read = html => {
  const page = new DOMParser().parseFromString(html, 'text/html');
  document.head.innerHTML = page.head.innerHTML;
  document.body.innerHTML = page.body.innerHTML;
  const script = document.createElement('script');
  script.textContent = `window.__read =\n${reader}`;
  document.body.append(script);
  return JSON.parse(window.__read);
};
afterEach(() => { document.head.innerHTML = ''; document.body.innerHTML = ''; });

describe('the reader of shop pages: what can be chosen', () => {
  it('keeps every variant of a group, only with what tells it apart', () => {
    const [group] = read(shirt).products;
    expect(group.variesBy).toHaveLength(2);
    expect(group.hasVariant).toHaveLength(16);
    expect(Object.keys(group.hasVariant[0]).sort()).toEqual(['@type', 'color', 'name', 'offers', 'size']);
    expect(read(phone).products[0].hasVariant[0].additionalProperty[0].value).toBe('128 GB');
  });

  it('a product without choices has none; how many pieces is not a field to choose', () => {
    const found = read(plain);
    expect(found.products[0].hasVariant).toBeUndefined();
    expect(found.shop).toBeNull();
    expect(found.fields.map(f => f.name)).toEqual(['Menge']); // product_variants.rs drops it: 1, 2, 3
  });

  it('reads the labelled fields of the cart form, not those of other forms', () => {
    const { fields } = read(form);
    expect(fields.map(f => f.name)).toEqual(['Farbe', 'Menge', 'Volumen']);
    expect(fields[0].values).toEqual([{ text: 'Oliv', off: false, on: true }, { text: 'Sand', off: false, on: false }, { text: 'Rot', off: true, on: false }]);
    expect(fields[2].values[1]).toEqual({ text: '24 l', off: false, on: true });
  });

  it('reads the variants a shop system puts into the page', () => {
    const { shop } = read(shopData);
    expect(shop.names).toEqual(['Farbe', 'Größe']);
    expect(shop.variants[1]).toMatchObject({ id: 12, values: ['Rot', 'M'], price: 2199, available: false });
  });

  it('broken data does not stop it', () => {
    const found = read(hostile);
    expect(found.shop).toBeNull();
    expect(found.products[0].hasVariant).toHaveLength(3);
  });
});

const tee = {
  name: 'T-Shirt', url: 'https://shop.example/p', price: '19,99 €', stock: 'Auf Lager', exact: true, shown: [0, 0], chosen: [0, 0],
  options: [{ name: 'color', values: ['Weiß', 'Schwarz'] }, { name: 'size', values: ['L', 'S', 'XL'] }],
  variants: [
    { pick: [0, 0], price: '19,99 €' }, { pick: [0, 1], price: '19,99 €', stock: 'Nicht auf Lager' },
    { pick: [1, 0], price: '21,99 €', url: 'https://shop.example/p?v=2' }, { pick: [1, 2], price: '24,99 €' },
  ],
};

describe('what a choice means', () => {
  it('has its own price, page and words', () => {
    const view = viewOf(tee, [1, 2]);
    expect([view.complete, view.price, view.label]).toEqual([true, '24,99 €', 'Schwarz · XL']);
    expect(viewOf(tee, [1, 0]).url).toBe('https://shop.example/p?v=2');
    expect(labelOf({ options: [{ name: 'size', values: ['42'] }] }, [0])).toBe('Größe 42');
    expect(pickOf({ ...tee, chosen: [9] })).toEqual([-1, -1]);
  });

  it('a trait named in two languages is worded like on the server, else the cart refuses it', () => {
    expect(labelOf({ options: [{ name: 'Größe / Size', values: ['42'] }, { name: 'Farbe/Color:', values: ['7'] }] }, [0, 0])).toBe('Größe 42 · Farbe 7');
  });

  it('is sold out when nothing of it can be bought; a price comparison says nothing about its shops', () => {
    const out = { stock: 'Nicht auf Lager' };
    expect([goneOf({ name: 'x', ...out }), goneOf({ name: 'x', stock: 'Auf Lager' }), goneOf({ name: 'x' }), goneOf({ name: 'x', ...out, offers: [{ shop: 'A', price: '1 €' }] })]).toEqual([true, false, false, false]);
    expect(goneOf({ ...tee, ...out })).toBe(false);
    expect(goneOf({ ...tee, variants: tee.variants.map(v => ({ ...v, ...out })) })).toBe(true);
    expect(goneOf({ ...tee, exact: false, variants: [{ pick: [0, 0], ...out }] })).toBe(false);
  });

  it('an unknown price stays unknown', () => {
    const p = { ...tee, exact: false, variants: [], shown: [0, 1] };
    expect(viewOf(p, [1, 0]).price).toBeNull();
    expect(viewOf(p, [0, 1]).price).toBe('19,99 €'); // the page showed exactly this one: its price stands for it
    expect(viewOf({ ...p, shown: [0, -1] }, [0, 1]).price).toBeNull(); // only the color was shown: the size's price is not known
    expect(viewOf(p, [1, 0]).stock).toBe('');
  });

  it('an open choice says the lowest price, or the one they all share', () => {
    expect(viewOf(tee, [1, -1])).toMatchObject({ complete: false, from: '21,99 €' });
    expect(viewOf(tee, [0, -1]).price).toBe('19,99 €');
  });

  it('a tile writes the price of the preselection, never another one', () => {
    expect(faceOf({ ...tee, chosen: [1, -1] }).price).toBe('ab 21,99 €');
    expect(faceOf({ ...tee, chosen: [1, 2] }).price).toBe('24,99 €');
    expect(faceOf({ ...tee, exact: false, variants: [], chosen: [1, 0] }).price).toBe('Preis unbekannt');
    expect(faceOf({ name: 'x', price: '1 €' }).price).toBe('1 €');
  });

  it('knows what is sold out and what cannot be', () => {
    expect(valueState(tee, [0, 0], 1, 1)).toBe('out');
    expect(valueState(tee, [0, 0], 1, 2)).toBe('none');
    expect(valueState({ ...tee, exact: false }, [0, 0], 1, 2)).toBe('');
    expect(choose(tee, [0, 0], 1, 2)).toEqual([-1, 2]); // there is no white XL: the color is chosen anew
    expect(choose(tee, [0, 0], 0, 1)).toEqual([1, 0]);
  });

  it('shows sizes and numbers in their order', () => {
    const sorted = values => orderOf(values).map(i => values[i]);
    expect(sorted(['XL', 'S', '3XL', 'M', 'XS'])).toEqual(['XS', 'S', 'M', 'XL', '3XL']);
    expect(sorted(['1 TB', '128 GB', '512 GB'])).toEqual(['128 GB', '512 GB', '1 TB']);
    expect(sorted(['44', '38', '40,5'])).toEqual(['38', '40,5', '44']);
    expect(sorted(['Weiß', 'Blau'])).toEqual(['Weiß', 'Blau']);
  });

  it('writes shop text as text only, and a heading for each trait', () => {
    const html = pickerHtml({ ...tee, options: [{ name: 'color', values: ['<img onerror=1>', 'Rot'] }, { name: 'Set', values: ['"a"', 'b'] }], variants: [] }, [-1, -1]);
    const box = new DOMParser().parseFromString(html, 'text/html').body;
    expect(box.querySelector('img')).toBeNull();
    expect([...box.querySelectorAll('h4')].map(h => h.textContent)).toEqual(['Farbe', 'Set']);
    expect(box.querySelectorAll('[role="radiogroup"]')).toHaveLength(2);
    expect(box.querySelector('[data-c]').dataset.c).toBe('#d93838');
    expect(box.querySelector('[style]')).toBeNull();
  });

  it('many values hide behind one button, the chosen one stays', () => {
    const values = Array.from({ length: 20 }, (_, i) => String(30 + i));
    const box = new DOMParser().parseFromString(pickerHtml({ options: [{ name: 'size', values }], variants: [] }, [18]), 'text/html').body;
    expect(box.querySelectorAll('[role="radio"]:not([hidden])')).toHaveLength(13);
    expect(box.querySelector('[data-more]').textContent).toContain('20');
    expect(moreText(tee)).toBe('2 Farben');
    expect(moreText({ name: 'x' })).toBe('');
  });
});
