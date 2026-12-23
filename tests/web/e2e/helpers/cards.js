// The cards of the step 8 card specs (step8-cards, step8-card-motion): one of every type an Orbi may build.
const shoes = Array.from({ length: 12 }, (_, i) => ({ name: `Laufschuh ${i + 1}`, shop: i % 2 ? 'Zalando' : 'Otto', price: `${99 + i},95 €`, url: `https://www.otto.de/p/${i + 1}` }));
export const CARDS = {
  products: { type: 'products', items: shoes },
  parcel: { type: 'parcel', carrier: 'DHL', number: '00340434161094042557', status: 'In Zustellung', shop: 'Modehaus', items: 'Wolljacke', eta: 'Heute 14–18 Uhr', progress: 0.8 },
  hotels: { type: 'hotels', title: 'Lissabon · 15.–22. Jan.', nights: '7 Nächte', total: 20, items: [
    { name: 'Casa Alfama', price: '54 €', total: '378 €', rating: 4.6, lat: 38.7118, lon: -9.1303 },
    { name: 'Lisboa Pessoa', price: '80 €', lat: 38.711, lon: -9.14 }] },
  places: { type: 'places', items: [
    { name: 'Taberna Sal Grosso', open: true, hours: 'Schließt um 23:00', address: 'Calçada do Forte 22', rating: 4.8, table: true, lat: 38.71, lon: -9.13 },
    { name: 'Café ohne Zeiten', address: 'Rua 1' }] },
  flights: { type: 'flights', pax: '1 Erwachsener', cls: 'Economy', total: '262 €', legs: [
    { route: 'München → Lissabon', date: 'Fr., 15. Jan.', rows: [{ airline: 'TAP', code: 'TAP', dep: '12:50', arr: '15:20', dur: '3 h 30 min', price: '262 €', no: 'TP 553' }, { airline: 'Lufthansa', code: 'LH', dep: '07:10', arr: '09:40', dur: '3 h 30 min', price: '280 €', no: 'LH 1790' }] },
    { route: 'Lissabon → München', date: 'Fr., 22. Jan.', rows: [{ airline: 'TAP', code: 'TAP', dep: '16:00', arr: '20:20', dur: '3 h 20 min', price: '0 €', no: 'TP 554' }] }] },
  weather: { type: 'weather', city: 'Hamburg', icon: 'rain', temp: 4, cond: 'Regen', hi: 6, lo: 2, hours: [['Jetzt', 'rain', 4]], days: [{ day: 'Morgen', icon: 'cloud', lo: 2, hi: 6 }] },
  calendar: { type: 'calendar', items: [{ date: '2026-12-18', from: '08:00', title: 'Zahnarzt' }] },
  table: { type: 'table', place: 'Taberna Sal Grosso', people: 2, when: 'Mi., 19:00' },
  grid: { type: 'grid', columns: ['Shop', 'Preis'], rows: [['Otto', '109,95 €'], ['Zalando', '114,99 €']] },
  map: { type: 'map', title: 'Alfama', items: [{ name: 'Antú', lat: 38.7118, lon: -9.1303 }] },
};
