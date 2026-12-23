// A fake for the free public services of the travel track (step 7): Photon, Bright Sky, Open-Meteo and the
// OpenFreeMap, Nominatim. Dependency-free Node ESM, loopback only. The server reaches it through
// TRAVEL_UPSTREAM=http://127.0.0.1:<port> (crates/server/src/place.rs), so tests never call the internet.
//
//   node tests/web/fixtures/fake-travel.mjs [port]      (default 7531, or E2E_TRAVEL_PORT)
//
//   GET  /photon/api/?q=&limit=&lang=             GeoJSON; München (DE), Lissabon and a few places (PT)
//   GET  /brightsky/current_weather?lat=&lon=     current reading
//   GET  /brightsky/weather?lat=&lon=&date=&last_date=   hourly forecast
//   GET  /openmeteo/v1/forecast?...               current, hourly and daily
//   GET  /openfreemap/planet                      where the map tiles are
//   GET  /openfreemap/planet/1/{z}/{x}/{y}.pbf    a small vector tile: a park, a river, streets with names
//   GET  /nominatim/lookup?osm_ids=               website, phone, hours and features of the places above
// Test controls:
//   GET  /__hits     the requests received so far, per kind: {photon, brightsky, openmeteo, nominatim, tiles, userAgents}
//   POST /__reset    back to zero
import { createServer } from 'node:http';

const port = Number(process.argv[2] || process.env.E2E_TRAVEL_PORT || 7531);
const fresh = () => ({ photon: 0, brightsky: 0, openmeteo: 0, nominatim: 0, tiles: 0, userAgents: [] });
let hits = fresh();

// ---------------------------------------------------------------- places
const feature = (name, lon, lat, properties = {}) => ({ type: 'Feature', geometry: { type: 'Point', coordinates: [lon, lat] }, properties: { name, ...properties } });
const PLACES = [
  feature('München', 11.5754, 48.1372, { country: 'Deutschland', countrycode: 'DE', osm_key: 'place', osm_value: 'city' }),
  feature('Lissabon', -9.1393, 38.7223, { country: 'Portugal', countrycode: 'PT', osm_key: 'place', osm_value: 'city' }),
  feature('Taberna Sal Grosso', -9.1303, 38.7118, { street: 'Calçada do Forte', housenumber: '22', postcode: '1100-544', city: 'Lisboa', country: 'Portugal', countrycode: 'PT', osm_type: 'N', osm_id: 1001, osm_key: 'amenity', osm_value: 'restaurant', opening_hours: 'Mo-Su 12:00-23:00' }),
  feature('Antú Alfama', -9.1289, 38.7109, { street: 'Rua de São Miguel', housenumber: '2', postcode: '1100-544', city: 'Lisboa', country: 'Portugal', countrycode: 'PT', osm_key: 'amenity', osm_value: 'restaurant' }),
  feature('Casa Alfama', -9.1303, 38.7121, { street: 'Rua Direita', city: 'Lisboa', country: 'Portugal', countrycode: 'PT', osm_key: 'tourism', osm_value: 'hotel' }),
];
const search = (q, limit) => {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const found = PLACES.filter(p => words.some(w => p.properties.name.toLowerCase().includes(w) || (p.properties.city || '').toLowerCase().includes(w)));
  return { type: 'FeatureCollection', features: found.slice(0, limit) };
};

// ---------------------------------------------------------------- weather (dates follow the clock of this machine, like the server's)
const pad = n => String(n).padStart(2, '0');
const dateOf = d => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const offset = d => { const m = -d.getTimezoneOffset(); return `${m >= 0 ? '+' : '-'}${pad(Math.floor(Math.abs(m) / 60))}:${pad(Math.abs(m) % 60)}`; };
const stamp = (day, hour) => `${dateOf(day)}T${pad(hour)}:00:00${offset(day)}`;
const addDays = (n) => { const d = new Date(); d.setHours(12, 0, 0, 0); d.setDate(d.getDate() + n); return d; };
const brightCurrent = () => ({ weather: { timestamp: stamp(new Date(), new Date().getHours()), temperature: 0.4, icon: 'cloudy', condition: 'dry', relative_humidity: 92, wind_speed_10: 9 } });
const brightHourly = days => {
  const weather = [];
  for (let d = 0; d <= days; d++) for (let h = 0; h < 24; h++) {
    const snow = d === 1 && h >= 9 && h <= 15;
    weather.push({ timestamp: stamp(addDays(d), h), temperature: Math.round((-3 + (h - 4) / 3 + (d === 2 ? 4 : 0)) * 10) / 10, icon: snow ? 'snow' : h < 6 || h > 20 ? 'cloudy' : 'partly-cloudy-day', precipitation_probability: snow ? 70 : 10 });
  }
  return { weather };
};
const openMeteo = days => {
  const time = [], temperature_2m = [], weather_code = [], is_day = [];
  for (let d = 0; d < days; d++) for (let h = 0; h < 24; h++) {
    time.push(`${dateOf(addDays(d))}T${pad(h)}:00`); temperature_2m.push(14 + Math.round(Math.sin((h - 9) / 24 * 2 * Math.PI) * 4)); weather_code.push(h < 7 || h > 20 ? 2 : 1); is_day.push(h >= 7 && h <= 19 ? 1 : 0);
  }
  const now = new Date();
  return {
    current: { time: `${dateOf(now)}T${pad(now.getHours())}:15`, temperature_2m: 15.4, apparent_temperature: 14.2, relative_humidity_2m: 68, weather_code: 2, wind_speed_10m: 11.2, is_day: 1 },
    hourly: { time, temperature_2m, weather_code, is_day },
    daily: { time: Array.from({ length: days }, (_, d) => dateOf(addDays(d))), weather_code: Array.from({ length: days }, (_, d) => [1, 61, 2, 3, 0, 1, 95][d % 7]), temperature_2m_max: Array.from({ length: days }, (_, d) => 18 - d), temperature_2m_min: Array.from({ length: days }, (_, d) => 11 - d), precipitation_probability_max: Array.from({ length: days }, (_, d) => d === 1 ? 80 : 10) },
  };
};

// ---------------------------------------------------------------- map: a vector tile (Mapbox Vector Tile 2.1) made here, no library
const varint = n => { const out = []; do { out.push((n & 127) | (n > 127 ? 128 : 0)); n = Math.floor(n / 128); } while (n); return out; };
const bytes = (field, data) => [...varint(field * 8 + 2), ...varint(data.length), ...data];
const number = (field, n) => [...varint(field * 8), ...varint(n)];
const zigzag = n => (n < 0 ? -n * 2 - 1 : n * 2);
/** Moves to the first point, draws to the others, closes an area. */
function geometry(points, area) {
  let [x, y] = [0, 0];
  const step = ([px, py]) => { const out = [...varint(zigzag(px - x)), ...varint(zigzag(py - y))]; [x, y] = [px, py]; return out; };
  return [9, ...step(points[0]), ...(points.length > 1 ? [...varint((points.length - 1) * 8 + 2), ...points.slice(1).flatMap(step)] : []), ...(area ? [15] : [])];
}
/** `features`: [kind (1 point, 2 line, 3 area), points, tags]. */
function layer(name, features) {
  const keys = [], values = [], at = (list, value) => { if (!list.includes(value)) list.push(value); return list.indexOf(value); };
  const drawn = features.flatMap(([kind, points, tags]) => bytes(2, [
    ...bytes(2, Object.entries(tags).flatMap(([k, v]) => [...varint(at(keys, k)), ...varint(at(values, v))])), ...number(3, kind), ...bytes(4, geometry(points, kind === 3)),
  ]));
  return bytes(3, [...bytes(1, Buffer.from(name)), ...drawn, ...keys.flatMap(k => bytes(3, Buffer.from(k))), ...values.flatMap(v => bytes(4, bytes(1, Buffer.from(v)))), ...number(5, 4096), ...number(15, 2)]);
}
const vectorTile = Buffer.from([
  ...layer('landcover', [[3, [[500, 600], [1500, 600], [1500, 1500], [500, 1500]], { class: 'grass' }]]),
  ...layer('water', [[3, [[0, 3000], [4096, 2700], [4096, 3300], [0, 3600]], { class: 'river' }]]),
  ...layer('building', [[3, [[2300, 700], [2900, 700], [2900, 1300], [2300, 1300]], {}]]),
  ...layer('transportation', [[2, [[0, 2000], [4096, 2000]], { class: 'primary' }], [2, [[2000, 0], [2000, 4096]], { class: 'minor' }]]),
  ...layer('transportation_name', [[2, [[0, 2000], [4096, 2000]], { class: 'primary', name: 'Rua Direita' }]]),
  ...layer('place', [[1, [[3000, 2400]], { class: 'suburb', name: 'Alfama' }]]),
]);

// ---------------------------------------------------------------- what OpenStreetMap knows about the places
const ABOUT = { N1001: { phone: '+351 21 598 2212', opening_hours: 'Mo-Su 12:00-23:00', cuisine: 'portuguese', outdoor_seating: 'yes', 'diet:vegetarian': 'yes' } };
const lookup = ids => ids.split(',').filter(id => ABOUT[id]).map(id => ({ osm_type: { N: 'node', W: 'way', R: 'relation' }[id[0]], osm_id: Number(id.slice(1)), extratags: ABOUT[id] }));

const json = (res, status, body) => { res.writeHead(status, { 'content-type': 'application/json' }); res.end(JSON.stringify(body)); };

createServer((req, res) => {
  const url = new URL(req.url, 'http://x');
  const path = url.pathname;
  const agent = req.headers['user-agent'] || '';
  if (path === '/__hits') return json(res, 200, hits);
  if (path === '/__ping') return json(res, 200, { ok: true });
  if (path === '/__reset' && req.method === 'POST') { hits = fresh(); return json(res, 200, { ok: true }); }
  const count = kind => { hits[kind]++; if (!hits.userAgents.includes(agent)) hits.userAgents.push(agent); };
  if (path === '/photon/api/' || path === '/photon/api') { count('photon'); return json(res, 200, search(url.searchParams.get('q') || '', Number(url.searchParams.get('limit') || 5))); }
  if (path === '/brightsky/current_weather') { count('brightsky'); return json(res, 200, brightCurrent()); }
  if (path === '/brightsky/weather') {
    count('brightsky');
    const days = Math.max(1, Math.round((Date.parse(url.searchParams.get('last_date')) - Date.parse(url.searchParams.get('date'))) / 86_400_000) || 1);
    return json(res, 200, brightHourly(days));
  }
  if (path === '/openmeteo/v1/forecast') { count('openmeteo'); return json(res, 200, openMeteo(Math.min(16, Number(url.searchParams.get('forecast_days') || 5)))); }
  if (path === '/nominatim/lookup') { count('nominatim'); return json(res, 200, lookup(url.searchParams.get('osm_ids') || '')); }
  if (path === '/openfreemap/planet') return json(res, 200, { tiles: [`http://127.0.0.1:${port}/openfreemap/planet/1/{z}/{x}/{y}.pbf`] });
  if (/^\/openfreemap\/planet\/1\/\d+\/\d+\/\d+\.pbf$/.test(path)) { count('tiles'); res.writeHead(200, { 'content-type': 'application/vnd.mapbox-vector-tile' }); return res.end(vectorTile); }
  json(res, 404, { error: 'not found' });
}).listen(port, '127.0.0.1', () => console.log(`fake-travel on http://127.0.0.1:${port}`));
