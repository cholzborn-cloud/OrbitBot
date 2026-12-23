import assert from 'node:assert/strict';
import { after, before, beforeEach, describe, it } from 'node:test';
import { call, startFake } from './helpers.mjs';

let shop;
before(async () => { shop = await startFake('fake-shop.mjs'); });
after(() => shop.stop());
beforeEach(() => call(shop.base, '/__reset', { method: 'POST' }));
const pay = (number, p = 'p1') => call(shop.base, '/pay', { method: 'POST', body: { p, number, exp: '12/99', cvc: '123', name: 'Test' } });

describe('fake shop', () => {
  it('lists products with JSON-LD price and availability', async () => {
    const page = await call(shop.base, '/');
    assert.match(page.text, /"price":"12\.90"/);
    assert.match(page.text, /schema\.org\/InStock/);
    assert.match(page.text, /schema\.org\/OutOfStock/);
  });

  it('has the checkout fields the Orbi fills', async () => {
    const page = (await call(shop.base, '/checkout?p=p1')).text;
    for (const marker of ['data-orbit-total="12.90"', 'id="cc-number"', 'id="cc-exp"', 'id="cc-cvc"', 'id="cc-name"', 'Zahlungspflichtig bestellen']) assert.ok(page.includes(marker), marker);
  });

  it('pays with the test cards only', async () => {
    const paid = await pay('4242 4242 4242 4242');
    assert.match(paid.location, /^\/confirm\/\d+$/);
    assert.match((await call(shop.base, paid.location)).text, /Danke, Bestellung Nr\. \d+/);
    assert.equal((await pay('4000000000000002')).location, '/declined');
    assert.equal((await pay('1111222233334444')).location, '/error');
    const waiting = await pay('4000002500003155');
    assert.match(waiting.location, /^\/3ds\?order=\d+$/);
    const orders = (await call(shop.base, '/__orders')).json.orders;
    assert.deepEqual(orders.map(order => order.status), ['paid', 'declined', 'error', 'waiting_3ds']);
  });

  it('never logs or stores a full card number', async () => {
    await pay('4242424242424242');
    await pay('1111222233334444');
    assert.ok(!/4242424242424242|1111222233334444/.test(shop.output()), 'log');
    assert.ok(!/4242424242424242|1111222233334444/.test((await call(shop.base, '/__orders')).text), 'orders');
  });

  it('refuses an out-of-stock product at checkout and at pay, and orders nothing', async () => {
    const checkout = await call(shop.base, '/checkout?p=p3');
    assert.equal(checkout.status, 409);
    assert.match(checkout.text, /Ausverkauft/);
    const paid = await pay('4242424242424242', 'p3');
    assert.equal(paid.status, 409);
    assert.deepEqual((await call(shop.base, '/__orders')).json.orders, []);
  });

  it('changes a price for the watch test and back to stock', async () => {
    await call(shop.base, '/__price', { method: 'POST', body: { id: 'p1', price: 9.5 } });
    assert.match((await call(shop.base, '/p/p1')).text, /"price":"9\.50"/);
    await call(shop.base, '/__stock', { method: 'POST', body: { id: 'p3', inStock: true } });
    assert.equal((await call(shop.base, '/checkout?p=p3')).status, 200);
  });

  it('survives prototype names and does not pollute Object.prototype', async () => {
    for (const path of ['/p/toString', '/p/constructor', '/p/__proto__', '/checkout?p=toString', '/checkout?p=__proto__']) {
      assert.equal((await call(shop.base, path)).status, 404, path);
    }
    assert.equal((await call(shop.base, '/__price', { method: 'POST', body: { id: '__proto__', price: 1 } })).status, 400);
    assert.equal((await call(shop.base, '/__stock', { method: 'POST', body: { id: 'constructor', inStock: true } })).status, 400);
    assert.equal((await pay('4242424242424242', 'toString')).location, '/error');
    assert.ok(shop.alive());
    assert.equal((await call(shop.base, '/')).status, 200);
  });
});
