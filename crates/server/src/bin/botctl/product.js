// Runs in the shop page in front of the Orbi (`botctl product`): what the page says about its product, or the
// products of a result list. It only reads; crates/server/src/product_page.rs decides what is good enough for a card.
(() => {
  const clean = text => String(text ?? '').replace(/\u00ad/g, '').replace(/\s+/g, ' ').trim();
  // One amount with its currency: "59,00 €", "1.299,00 €", "CHF 1'299.00", "44,- €". Thousands may also stand apart by a
  // fixed space. After a digit and a plain space it is unclear where the number begins ("Bluetooth 5 299,00 €"): no price.
  const sum = `(?:\\d{1,3}(?:[.,'’\\u00a0\\u202f]\\d{3})+(?:[.,]\\d{1,2})?|\\d+(?:[.,](?:\\d{1,2}|[-–]))?)(?!\\d)`, sign = '(?:€|EUR|CHF|£|\\$)';
  const price = new RegExp(`${sign}[^\\S\\n]?${sum}|(?<![\\d.,'’]|\\d )${sum}[^\\S\\n]?${sign}`); // on one line: "Galaxy S22" above "CHF 1'299" is not 22 CHF
  /** The text as one sees it, with its lines and fixed spaces: a name and the price below it do not run into each other. */
  const seen = el => String(el?.innerText ?? '').replace(/\u00ad/g, '').replace(/[^\S\u00a0\u202f\n]+/g, ' ').trim();
  // "25,00 € / m²", "1 l = 3,33 €": the price of a measure, not of the article.
  const measure = '(?:m[²³23]?|qm|cbm|lfm|cm|kg|g|l|ml|cl|meter|liter)(?![\\p{L}\\d²³])';
  const EACH = new RegExp(`^[\\s*)]*(?:/|(?:pro|je|per)\\s)\\s*[\\d.,]*\\s*${measure}`, 'iu'), IS = new RegExp(`(?:${measure}\\s*=|grundpreis:?)\\s*\\(?$`, 'iu');
  /** The first amount of a text that is the price of an article. If there is none, the first one with its measure. */
  const costIn = text => {
    let first;
    for (const found of text.matchAll(new RegExp(price, 'g'))) {
      const [each] = text.slice(found.index + found[0].length).match(EACH) ?? [];
      if (!each && !IS.test(text.slice(0, found.index))) return found[0];
      first ??= `${found[0]}${each ? ` ${clean(each)}` : ' Grundpreis'}`;
    }
    return first;
  };
  const https = value => { try { const url = value ? new URL(value, location.href) : null; return url?.protocol === 'https:' ? url.href : ''; } catch { return ''; } };
  const products = [];
  // Of a variant only what tells it apart and what it costs (product_variants.rs reads it).
  const VARIANT = ['@type', '@id', 'name', 'color', 'size', 'material', 'pattern', 'additionalProperty', 'offers', 'image', 'url'];
  const only = (keys, one) => (one && typeof one === 'object' ? Object.fromEntries(keys.filter(key => one[key] !== undefined).map(key => [key, one[key]])) : one);
  // Shops put shipping and returns into every offer: of a hundred variants only what is read goes to the server.
  const offer = one => {
    const out = only(['price', 'priceCurrency', 'availability', 'url', 'priceSpecification', 'itemOffered', 'color', 'size', 'material', 'pattern', 'additionalProperty'], one);
    if (out?.priceSpecification) out.priceSpecification = [].concat(out.priceSpecification).slice(0, 3).map(row => only(['price', 'priceType', 'priceCurrency', 'validForMemberTier', 'referenceQuantity'], row));
    if (out?.itemOffered) out.itemOffered = slim(out.itemOffered);
    return out;
  };
  const slim = one => {
    const out = only(VARIANT, one);
    if (out?.offers) out.offers = [].concat(out.offers).slice(0, 1).map(offer);
    if (out?.image) out.image = only(['url', 'contentUrl'], [].concat(out.image)[0]);
    if (out?.additionalProperty) out.additionalProperty = [].concat(out.additionalProperty).slice(0, 20).map(row => only(['name', 'value'], row));
    return out;
  };
  const named = new Map(); // "@id" → the node it names elsewhere in the page's data
  const index = (value, depth) => {
    if (depth > 8 || !value || typeof value !== 'object') return;
    if (value['@id'] && Object.keys(value).length > 1) named.set(value['@id'], value);
    for (const one of Object.values(value)) index(one, depth + 1);
  };
  const walk = (value, depth) => {
    if (depth > 8 || !value || typeof value !== 'object') return;
    if (Array.isArray(value)) { for (const one of value) walk(one, depth + 1); return; }
    if ([].concat(value['@type'] ?? []).some(type => /^(?:Product|ProductGroup|IndividualProduct|ProductModel)$/.test(type))) {
      const { review, hasVariant, isSimilarTo, isRelatedTo, ...own } = value;
      const notes = [].concat(review ?? []).find(one => one?.positiveNotes || one?.negativeNotes);
      const variants = [].concat(hasVariant ?? []).slice(0, 121).map(one => slim(named.get(one?.['@id']) ?? one));
      products.push({ ...own, ...(notes ? { review: { positiveNotes: notes.positiveNotes, negativeNotes: notes.negativeNotes } } : {}), ...(variants.length ? { hasVariant: variants } : {}) });
      return;
    }
    for (const one of Object.values(value)) walk(one, depth + 1);
  };
  for (const script of document.querySelectorAll('script[type="application/ld+json"]')) {
    try { const data = JSON.parse([...script.textContent].map(c => (c < ' ' ? ' ' : c)).join('')); index(data, 0); walk(data, 0); } catch { /* not JSON: nothing to learn */ }
  }
  // Amazon says nothing for machines. Without this its product page looks like a list of the ads on it.
  const title = document.querySelector('#productTitle'), figure = text => String(text ?? '').match(/\d+(?:[.,'’\u00a0\u202f]\d+)*/)?.[0] ?? '';
  if (!products.length && title) {
    const cost = clean(document.querySelector('#corePriceDisplay_desktop_feature_div .a-price .a-offscreen, #corePrice_feature_div .a-price .a-offscreen, #corePriceDisplay_desktop_feature_div .aok-offscreen')?.textContent);
    const picture = document.querySelector('#landingImage'), stock = clean(document.querySelector('#availability')?.innerText);
    products.push({
      '@type': 'Product', name: clean(title.textContent), image: https(picture?.dataset.oldHires || picture?.src),
      aggregateRating: { ratingValue: figure(document.querySelector('#acrPopover')?.title).replace(',', '.'), ratingCount: figure(document.querySelector('#acrCustomerReviewText')?.textContent).replace(/\D/g, '') },
      offers: { price: cost.match(price)?.[0] ?? '', priceCurrency: cost.includes('£') ? 'GBP' : cost.includes('$') ? 'USD' : 'EUR', availability: /^(?:Auf Lager|In stock)/i.test(stock) ? 'InStock' : '' },
    });
  }
  // The data sheet: rows with a short name and a short value.
  const specs = [], sheet = new Set();
  const spec = (name, value) => {
    // A name with its own tooltip reads "ProdukttypProdukttyp".
    const [key, text] = [clean(name).replace(/:$/, '').replace(/^(.+)\1$/, '$1'), clean(value)];
    if (key && text && key !== text && key.length <= 40 && text.length <= 120 && !sheet.has(key) && specs.length < 40) { sheet.add(key); specs.push([key, text]); }
  };
  for (const row of document.querySelectorAll('table tr')) if (row.cells.length === 2) spec(row.cells[0].textContent, row.cells[1].textContent);
  for (const list of document.querySelectorAll('dl')) for (const name of list.querySelectorAll('dt')) if (name.nextElementSibling?.matches('dd')) spec(name.textContent, name.nextElementSibling.textContent);
  // A price comparison: one row per shop, each with the name of its shop.
  const offers = [];
  for (const mark of document.querySelectorAll('[data-shop-name]')) {
    let row = mark;
    for (let up = 0; up < 8 && row && !price.test(row.textContent); up++) row = row.parentElement;
    const shop = clean(mark.dataset.shopName).replace(/ [-–] Shop aus .*$/, '');
    if (!shop || !row || row.textContent.length > 8000 || offers.length >= 12 || offers.some(offer => offer.shop === shop)) continue;
    const text = clean(row.innerText), cost = seen(row.querySelector('[class*="rice"]')).match(price) ?? seen(row).match(price);
    if (cost) offers.push({ shop, price: cost[0], total: text.match(new RegExp(`(${price.source})\\s?inkl\\.? Versand`))?.[1] ?? '', delivery: text.match(/Lieferung:? (bis [^()]{2,14}\d\d\.)/)?.[1] ?? '', url: https(row.querySelector('a[href]')?.href) });
  }
  // A result list: every picture with a link, up to the box that also shows a price.
  const list = [];
  for (const image of document.querySelectorAll('img')) {
    if (list.length >= 40 || image.clientWidth < 70 || image.clientHeight < 70) continue;
    let box = image;
    for (let up = 0; up < 9 && box && !price.test(box.textContent); up++) box = box.parentElement;
    const links = [...(box?.querySelectorAll('a[href]') ?? [])], own = new Set(links.map(a => https(a.href).split('#')[0]).filter(Boolean));
    if (!box || box === document.body || own.size > 6 || box.textContent.length > 4000) continue;
    const link = image.closest('a[href]') ?? links.find(a => clean(a.textContent).length > 8) ?? links[0], url = https(link?.href).split('#')[0];
    const name = clean(image.alt) || clean(links.map(a => a.textContent).find(text => clean(text).length > 8));
    if (url && name && !list.some(one => one.url === url)) list.push({ name: name.slice(0, 160), price: costIn(seen(box)), image: https(image.currentSrc || image.src), url });
  }
  // What a shop system keeps about its variants (the form of Shopify): the names of the options and per variant its values.
  let shop = null;
  const variantsIn = (value, depth) => {
    if (shop || depth > 4 || !value || typeof value !== 'object') return;
    const names = [].concat(value.options ?? []).map(one => clean(one?.name ?? one));
    if (names.length && Array.isArray(value.variants) && value.variants.some(one => one?.option1 != null)) {
      shop = { names: names.slice(0, 4), variants: value.variants.slice(0, 121).map(one => ({ id: one.id, values: [one.option1, one.option2, one.option3].slice(0, names.length), price: one.price, was: one.compare_at_price, available: one.available, image: https(one.featured_image?.src ?? (typeof one.featured_image === 'string' ? one.featured_image : '')) })) };
      return;
    }
    for (const one of Object.values(value)) variantsIn(one, depth + 1);
  };
  for (const script of document.querySelectorAll('script[type="application/json"]')) {
    if (shop || script.textContent.length > 600000 || !script.textContent.includes('"option1"')) continue;
    try { variantsIn(JSON.parse(script.textContent), 0); } catch { /* not JSON */ }
  }
  // The last resort: the labelled selects and radio groups of the form that puts the product into the cart.
  const fields = [];
  const BUY = /warenkorb|add to (cart|basket|bag)|in den (korb|einkaufswagen)/i;
  const form = [...document.querySelectorAll('form')].find(one => /cart|warenkorb|basket/i.test(one.getAttribute('action') ?? '') || [...one.querySelectorAll('button, input[type="submit"]')].some(b => b.name === 'add' || BUY.test(clean(b.textContent || b.value))));
  /** The words of a control's label, without what stands in the control itself. */
  const words = label => { const own = label?.cloneNode(true); own?.querySelectorAll('select, input').forEach(el => { el.remove(); }); return own?.textContent ?? ''; };
  const labelOf = control => clean(control.getAttribute('aria-label') || words(control.labels?.[0]));
  const PLACEHOLDER = /^(?:-+|bitte |wähle|auswählen|choose|select|please )|wählen$/i;
  for (const select of form?.querySelectorAll('select') ?? []) {
    const values = [...select.options].filter(o => o.value !== '' && !PLACEHOLDER.test(clean(o.textContent))).slice(0, 41)
      .map(o => ({ text: clean(o.textContent), off: o.disabled, on: o.selected && select.selectedIndex >= 0 }));
    if (values.length && labelOf(select)) fields.push({ name: labelOf(select), values });
  }
  for (const group of form?.querySelectorAll('fieldset, [role="radiogroup"]') ?? []) {
    const radios = [...group.querySelectorAll('input[type="radio"]')];
    const name = clean(group.querySelector('legend')?.textContent || group.getAttribute('aria-label') || '');
    if (radios.length && name) fields.push({ name, values: radios.slice(0, 41).map(r => ({ text: clean(words(r.labels?.[0]) || r.value), off: r.disabled, on: r.checked })) });
  }
  // The preview picture. Some shops change it to their logo while the page loads: then the largest picture shown.
  const STAND_IN = /(?:^|[^a-z])logos?(?![a-z])|placeholder|platzhalter|no[-_]?(?:image|picture|photo)|kein[-_]?bild/i;
  const photo = () => {
    const file = link => link.split(/[?#]/)[0].split('/').pop() ?? '';
    const good = link => link && (!STAND_IN.test(file(link)) || /logo/i.test(clean(document.querySelector('h1')?.textContent)));
    const preview = [...document.querySelectorAll('meta[property="og:image"], meta[name="og:image"]')].map(el => https(el.content));
    const own = preview.find(good);
    if (own || !preview.length) return own ?? '';
    const here = link => !link || https(link.href).split(/[?#]/)[0] === location.href.split(/[?#]/)[0] || /\.(?:jpe?g|png|webp|avif)$/i.test(link.href);
    const shown = [...document.querySelectorAll('img')].map(img => ({ link: https(img.currentSrc || img.src), size: img.clientWidth * img.clientHeight, img }));
    return shown.filter(({ link, img }) => good(link) && img.clientWidth >= 200 && img.clientHeight >= 200 && here(img.closest('a[href]'))).sort((a, b) => b.size - a.size)[0]?.link ?? preview.find(Boolean) ?? ''; // the server leaves a logo out
  };
  const meta = name => document.querySelector(`meta[property="${name}"], meta[name="${name}"]`)?.content ?? '';
  // What stands beside the buy button: it tells the price from a price per square metre or with a voucher (product_price.rs).
  const head = seen(title ?? document.querySelector('h1')), all = seen(document.body), near = head ? all.slice(Math.max(all.indexOf(head), 0)).slice(0, 5000) : '';
  return JSON.stringify({ url: location.href, title: clean(document.title).slice(0, 200), heading: clean(document.querySelector('h1')?.textContent).slice(0, 200), image: photo(), site: clean(meta('og:site_name')).slice(0, 80), amount: meta('product:price:amount') || meta('og:price:amount'), currency: meta('product:price:currency') || meta('og:price:currency'), products: products.slice(0, 60), specs, offers, list, shop, near, fields: fields.slice(0, 12) });
})()
