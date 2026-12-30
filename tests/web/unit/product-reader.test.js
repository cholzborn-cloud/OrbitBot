import { afterEach, describe, expect, it } from 'vitest';
import reader from '../../../crates/server/src/bin/botctl/product.js?raw';

// What `botctl product` runs in a shop's page: the prices as a visitor sees them, never the end of another number.
const read = html => {
  document.body.innerHTML = html;
  const script = document.createElement('script');
  script.textContent = `window.__read =\n${reader}`;
  document.body.append(script);
  return JSON.parse(window.__read);
};
const tile = (name, price, i) => `<div style="width:300px"><a href="https://shop.example/p/${i}"><img alt="${name}" style="width:120px;height:90px;display:block" src="data:,"></a><div>${name}</div><div>${price}</div></div>`;
afterEach(() => { document.body.innerHTML = ''; });

describe('the reader of shop pages', () => {
  it('reads the prices of a result list', () => {
    const prices = ['59,00 €', '1.299,00 €', "CHF 1'299.00", '1\u00a0299,00\u00a0€', '44,- €'];
    const found = read(`<main>${prices.map((price, i) => tile(`Galaxy S2${i}`, price, i)).join('')}</main>`).list;
    expect(found.map(one => one.price)).toEqual(prices);
  });

  it('a number in front of a price is no thousand', () => {
    const [joined] = read(`<main>${tile('Bluetooth 5', '(655) 299,00 €', 1)}</main>`).list;
    expect(joined.price).toBe('299,00 €');
    expect(read(`<main>${tile('Kabel', 'Version 5 299,00 €', 1)}</main>`).list).toEqual([]); // unclear: better no price than a wrong one
  });

  it('reads the offers of a comparison with shipping and delivery', () => {
    const { offers } = read('<ul><li><div data-shop-name="otto.de - Shop aus Hamburg"><span class="offerPrice">59,00 €</span><p>63,95 € inkl. Versand</p><p>Lieferung: bis Do. 24.12.</p></div></li></ul>');
    expect(offers).toEqual([{ shop: 'otto.de', price: '59,00 €', total: '63,95 €', delivery: 'bis Do. 24.12.', url: '' }]);
  });

  it('reads the product page of Amazon, which says nothing for machines', () => {
    const page = (price, stars, people, stock) => `<h1><span id="productTitle"> UGREEN Kabel 2 m </span></h1>
      <img id="landingImage" src="https://m.example/small.jpg" data-old-hires="https://m.example/large.jpg">
      <span id="acrPopover" title="${stars}"></span><span id="acrCustomerReviewText">${people}</span><div id="availability">${stock}</div>
      <div id="corePriceDisplay_desktop_feature_div"><span class="a-price"><span class="a-offscreen">${price}</span></span></div>${tile('Werbung', '5,00 €', 1)}`;
    expect(read(page('1.299,00 €', '4,7 von 5 Sternen', '(35.242)', 'Auf Lager')).products).toEqual([{
      '@type': 'Product', name: 'UGREEN Kabel 2 m', image: 'https://m.example/large.jpg', aggregateRating: { ratingValue: '4.7', ratingCount: '35242' },
      offers: { price: '1.299,00 €', priceCurrency: 'EUR', availability: 'InStock' },
    }]);
    const [english] = read(page('€11.99', '4.7 out of 5 stars', '(35,242)', 'Usually dispatched within 6 days')).products;
    expect([english.offers, english.aggregateRating]).toEqual([{ price: '€11.99', priceCurrency: 'EUR', availability: '' }, { ratingValue: '4.7', ratingCount: '35242' }]);
  });

  it('a price per measure is not the price of a tile', () => {
    const prices = ['25,00 € / m² 10,00 € / Pack', '(1 l = 3,33 €) 9,99 €', '2,95 € (1,18 € / 100 ml)', 'Grundpreis: 4,00 € 8,00 €', '12,99 € / m'];
    const found = read(`<main>${prices.map((price, i) => tile(`Artikel ${i}`, price, i)).join('')}</main>`).list;
    expect(found.map(one => one.price)).toEqual(['10,00 €', '9,99 €', '2,95 €', '8,00 €', '12,99 € / m']);
  });

  it('sends the text beside the buy button along', () => {
    const { near } = read('<nav>Start 1,00 €</nav><h1>Leimholz</h1><p>25,00 € / m²</p><p>10,00 € / Pack</p><script>"3,00 €"</script>');
    expect(near.split(/\n+/)).toEqual(['Leimholz', '25,00 € / m²', '10,00 € / Pack']);
    expect(read('<p>25,00 €</p>').near).toBe('');
  });

  it('takes the picture of the product when the page previews its logo', () => {
    const big = (src, link) => `${link ? `<a href="${link}">` : ''}<img src="${src}" style="display:block;width:400px;height:300px">${link ? '</a>' : ''}`;
    const page = preview => `<meta property="og:image" content="${preview}"><h1>Scott Sportster</h1>${big('https://i.example/other.jpg', 'https://shop.example/other')}${big('https://i.example/bike.jpg')}`;
    expect(read(page('https://i.example/preview.jpg')).image).toBe('https://i.example/preview.jpg');
    expect(read(page('https://i.example/logo-shop-og.png')).image).toBe('https://i.example/bike.jpg');
    expect(read('<meta property="og:image" content="https://i.example/no-image.png"><h1>Rad</h1>').image).toBe('https://i.example/no-image.png'); // nothing better: product_page.rs leaves it out
    expect(read(page('https://i.example/tee-logo.jpg').replace('Scott Sportster', 'Logo Tee')).image).toBe('https://i.example/tee-logo.jpg');
    expect(read(`<h1>Rad</h1>${big('https://i.example/bike.jpg')}`).image).toBe('');
  });
});
