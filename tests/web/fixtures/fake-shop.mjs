// A fake web shop for the step 7 tests. Dependency-free Node ESM, loopback only. Takes only the published test cards.
//
//   node tests/web/fixtures/fake-shop.mjs [port]      (default 4242)
//
// Pages:
//   /                  product list, each product with JSON-LD Product + Offer (price, availability)
//   /p/{id}            one product page; /p/{id} also has JSON-LD
//   /checkout?p=ID     guest checkout: data-orbit-total, #cc-number, #cc-exp, #cc-cvc, #cc-name, button "Zahlungspflichtig bestellen"
//   /checkout, POST /pay  answer 409 "Ausverkauft" for a product that is out of stock (nothing is ordered)
//   POST /pay          4242424242424242 -> /confirm/<no>; 4000000000000002 -> /declined; 4000002500003155 -> /3ds; else /error
//   /3ds               a 3-D Secure page: "Bestätigen" finishes the order (-> /confirm/<no>)
//   /confirm/<no>      "Danke, Bestellung Nr. <no>"      /declined, /error
// Test controls (loopback only):
//   POST /__price      {id, price}     set a product price (the watch test)
//   POST /__stock      {id, inStock}   set availability
//   GET  /__orders     the orders received (last 4 digits of the card only)
//   POST /__reset      back to the start
// Card numbers are never logged or stored in full: only the last 4 digits.
import { createServer } from 'node:http';

const port = Number(process.argv[2] || process.env.PORT || 4242);
const initial = () => ({
  p1: { id: 'p1', name: 'Kaffeebohnen 1 kg', price: 12.9, inStock: true },
  p2: { id: 'p2', name: 'Teekanne aus Glas', price: 24.5, inStock: true },
  p3: { id: 'p3', name: 'Reiseadapter', price: 9.99, inStock: false },
});
let products = initial();
// User input is never an own-property lookup on a plain object ("toString", "__proto__" must not match).
const productOf = id => (typeof id === 'string' && Object.hasOwn(products, id) ? products[id] : undefined);
let orders = [];
let counter = 0;

const esc = text => String(text).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const euro = value => `${value.toFixed(2).replace('.', ',')} €`;
const isLoopback = req => ['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress);
const page = (title, body, head = '') => `<!doctype html><html lang="de"><head><meta charset="utf-8"><title>${esc(title)}</title>${head}</head><body>${body}</body></html>`;
const html = (res, status, text, headers = {}) => { res.writeHead(status, { 'content-type': 'text/html; charset=utf-8', ...headers }); res.end(text); };
const json = (res, status, body) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(body)); };
const redirect = (res, to) => { res.writeHead(303, { location: to }); res.end(); };
const readBody = req => new Promise(resolve => {
  let text = '';
  req.on('data', chunk => { text += chunk; });
  req.on('end', () => resolve(text));
});
const parseBody = (req, text) => {
  if ((req.headers['content-type'] || '').includes('application/json')) { try { return JSON.parse(text || '{}'); } catch { return {}; } }
  return Object.fromEntries(new URLSearchParams(text));
};

const jsonLd = product => `<script type="application/ld+json">${JSON.stringify({
  '@context': 'https://schema.org', '@type': 'Product', name: product.name, sku: product.id,
  offers: {
    '@type': 'Offer', price: product.price.toFixed(2), priceCurrency: 'EUR', url: `/p/${product.id}`,
    availability: `https://schema.org/${product.inStock ? 'InStock' : 'OutOfStock'}`,
  },
}).replace(/</g, '\\u003c')}</script>`;

const listPage = () => page('Testshop', `<h1>Testshop</h1><ul>${Object.values(products).map(p =>
  `<li><a href="/p/${p.id}">${esc(p.name)}</a> <span class="price">${euro(p.price)}</span> ${p.inStock ? '' : '<em>ausverkauft</em>'}</li>`).join('')}</ul>`,
Object.values(products).map(jsonLd).join(''));

const productPage = product => page(product.name, `<h1>${esc(product.name)}</h1><p class="price">${euro(product.price)}</p><p>${product.inStock ? 'Auf Lager' : 'Ausverkauft'}</p>${product.inStock ? `<a class="buy" href="/checkout?p=${product.id}">Zur Kasse</a>` : ''}`, jsonLd(product));

const soldOut = product => page('Ausverkauft', `<h1>Ausverkauft</h1><p>${esc(product.name)} ist leider ausverkauft. Es wurde nichts bestellt.</p>`);

const checkoutPage = product => page('Kasse', `<h1>Kasse</h1><p>${esc(product.name)}</p>
<p data-orbit-total="${product.price.toFixed(2)}" id="total">Gesamt: ${euro(product.price)}</p>
<form method="post" action="/pay">
<input type="hidden" name="p" value="${product.id}">
<label>Karte <input id="cc-number" name="number" autocomplete="off"></label>
<label>Gültig bis <input id="cc-exp" name="exp" autocomplete="off"></label>
<label>CVC <input id="cc-cvc" name="cvc" autocomplete="off"></label>
<label>Name <input id="cc-name" name="name" autocomplete="off"></label>
<button type="submit">Zahlungspflichtig bestellen</button>
</form>`);

async function handle(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  const path = url.pathname;
  const get = req.method === 'GET';

  if (path.startsWith('/__')) {
    if (!isLoopback(req)) return json(res, 403, { error: 'loopback only' });
    if (get && path === '/__orders') return json(res, 200, { orders });
    if (req.method === 'POST') {
      const body = parseBody(req, await readBody(req));
      if (path === '/__price') {
        const product = productOf(body.id);
        const price = Number(body.price);
        if (!product || !Number.isFinite(price) || price < 0) return json(res, 400, { error: 'unknown product or bad price' });
        product.price = price;
        return json(res, 200, { ok: true, product });
      }
      if (path === '/__stock') {
        const product = productOf(body.id);
        if (!product) return json(res, 400, { error: 'unknown product' });
        product.inStock = body.inStock === true || body.inStock === 'true' || body.inStock === '1';
        return json(res, 200, { ok: true, product });
      }
      if (path === '/__reset') { products = initial(); orders = []; counter = 0; return json(res, 200, { ok: true }); }
    }
    return json(res, 404, { error: 'unknown control route' });
  }

  if (get && path === '/') return html(res, 200, listPage());
  if (get && path.startsWith('/p/')) {
    const product = productOf(path.slice(3));
    return product ? html(res, 200, productPage(product)) : html(res, 404, page('Nicht gefunden', '<h1>Nicht gefunden</h1>'));
  }
  if (get && path === '/checkout') {
    const product = productOf(url.searchParams.get('p') || 'p1');
    if (product && !product.inStock) return html(res, 409, soldOut(product));
    return product ? html(res, 200, checkoutPage(product)) : html(res, 404, page('Nicht gefunden', '<h1>Nicht gefunden</h1>'));
  }
  if (req.method === 'POST' && path === '/pay') {
    const body = parseBody(req, await readBody(req));
    const product = productOf(body.p || 'p1');
    if (!product) return redirect(res, '/error');
    if (!product.inStock) return html(res, 409, soldOut(product));
    const digits = String(body.number || '').replace(/\D/g, '');
    const order = { no: String(++counter + 1000), product: product.id, total: product.price, last4: digits.slice(-4), status: 'error' };
    if (digits === '4242424242424242') order.status = 'paid';
    else if (digits === '4000000000000002') order.status = 'declined';
    else if (digits === '4000002500003155') order.status = 'waiting_3ds';
    orders.push(order);
    console.log(`order ${order.no} ${order.status} card ending ${order.last4 || '----'}`);
    if (order.status === 'paid') return redirect(res, `/confirm/${order.no}`);
    if (order.status === 'declined') return redirect(res, '/declined');
    if (order.status === 'waiting_3ds') return redirect(res, `/3ds?order=${order.no}`);
    return redirect(res, '/error');
  }
  if (get && path === '/3ds') {
    const no = esc(url.searchParams.get('order') || '');
    return html(res, 200, page('3-D Secure', `<h1>3-D Secure</h1><p>Bitte bestätige die Zahlung bei deiner Bank.</p><form method="post" action="/3ds/complete"><input type="hidden" name="order" value="${no}"><button type="submit">Bestätigen</button></form>`));
  }
  if (req.method === 'POST' && path === '/3ds/complete') {
    const body = parseBody(req, await readBody(req));
    const order = orders.find(o => o.no === body.order && o.status === 'waiting_3ds');
    if (!order) return redirect(res, '/error');
    order.status = 'paid';
    return redirect(res, `/confirm/${order.no}`);
  }
  if (get && path.startsWith('/confirm/')) {
    const order = orders.find(o => o.no === path.slice(9) && o.status === 'paid');
    return order
      ? html(res, 200, page('Bestellt', `<h1>Danke, Bestellung Nr. ${esc(order.no)}</h1><p>Gesamt: ${euro(order.total)}</p>`))
      : html(res, 404, page('Nicht gefunden', '<h1>Nicht gefunden</h1>'));
  }
  if (get && path === '/declined') return html(res, 200, page('Abgelehnt', '<h1>Zahlung abgelehnt</h1><p>Deine Karte wurde abgelehnt.</p>'));
  if (get && path === '/error') return html(res, 200, page('Fehler', '<h1>Fehler</h1><p>Die Zahlung ist fehlgeschlagen.</p>'));
  html(res, 404, page('Nicht gefunden', '<h1>Nicht gefunden</h1>'));
}

// One bad request must never kill the fake in the middle of a run.
const server = createServer((req, res) => {
  handle(req, res).catch(error => {
    console.error('fake shop:', error?.message || error);
    if (!res.headersSent) json(res, 500, { error: 'fake shop failed' });
    else res.end();
  });
});

server.listen(port, '127.0.0.1', () => console.log(`fake shop on http://127.0.0.1:${port}`));
