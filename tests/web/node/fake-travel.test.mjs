import assert from 'node:assert/strict';
import { after, before, beforeEach, describe, it } from 'node:test';
import { call, startFake } from './helpers.mjs';

let fake;
before(async () => { fake = await startFake('fake-travel.mjs'); });
after(() => fake.stop());
beforeEach(() => call(fake.base, '/__reset', { method: 'POST' }));

describe('fake travel services', () => {
  it('finds places and counts the requests', async () => {
    const found = await call(fake.base, '/photon/api/?q=Taberna&limit=3&lang=de');
    assert.equal(found.status, 200);
    assert.equal(found.json.features[0].properties.name, 'Taberna Sal Grosso');
    assert.equal((await call(fake.base, '/__hits')).json.photon, 1);
  });

  it('answers current weather and hourly weather for Bright Sky and a forecast for Open-Meteo', async () => {
    const current = await call(fake.base, '/brightsky/current_weather?lat=1&lon=2');
    assert.equal(typeof current.json.weather.temperature, 'number');
    const hourly = await call(fake.base, '/brightsky/weather?lat=1&lon=2&date=2026-12-09&last_date=2026-12-12');
    assert.ok(hourly.json.weather.length >= 24 * 3);
    const meteo = await call(fake.base, '/openmeteo/v1/forecast?forecast_days=3');
    assert.equal(meteo.json.daily.time.length, 3);
    assert.equal(meteo.json.hourly.time.length, 72);
  });

  it('gives a vector tile at the address it names, and what is known about a place', async () => {
    const about = await call(fake.base, '/openfreemap/planet');
    const response = await fetch(about.json.tiles[0].replace('{z}', 3).replace('{x}', 4).replace('{y}', 5));
    assert.equal(response.status, 200);
    const bytes = Buffer.from(await response.arrayBuffer());
    assert.equal(bytes[0], 26); // field 3 of the tile: a layer
    assert.ok(bytes.includes('Rua Direita'));
    assert.equal((await call(fake.base, '/__hits')).json.tiles, 1);
    const known = await call(fake.base, '/nominatim/lookup?osm_ids=N1001,N9&format=jsonv2');
    assert.deepEqual(known.json.map(p => [p.osm_type, p.osm_id, p.extratags.phone]), [['node', 1001, '+351 21 598 2212']]);
  });

  it('answers 404 for anything else and keeps the user agents it saw', async () => {
    assert.equal((await call(fake.base, '/nope')).status, 404);
    await fetch(`${fake.base}/photon/api/?q=x`, { headers: { 'user-agent': 'OrbitBot/0.1.0' } });
    assert.deepEqual((await call(fake.base, '/__hits')).json.userAgents, ['OrbitBot/0.1.0']);
  });
});
