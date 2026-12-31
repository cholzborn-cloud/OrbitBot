// Travel blocks: hotels and places on a map with a photo card each and a page per entry, and a `map`. The map itself is
// core/map-view.js, its large window with the page of an entry is core/map-window.js, the flights are core/blocks-flights.js.
// See core/blocks.js for the rules.
import { curve, esc, ms, reducedMotion } from './ui.js';
import { lang, t } from './i18n.js';
import { svg } from './icons.js';
import { img, imageSrc, safeUrl, stars, head, openDialog, shownOf, moreButton } from './blocks.js';
import { fact, gallery, picturesOf, wireGallery } from './gallery.js';
import { fare } from './blocks-flights.js';
import { drawMaps as drawStills, mapBox, pinsOf } from './map-view.js';
import { openMapWindow, warmWindow } from './map-window.js';
import { loadMapApps, mapsButton, telLink, wireMaps } from './map-apps.js';
import { clock, openNow, openOn, timesOn, weekHours, weekRows } from './opening-hours.js';
import { logoHtml, byName, byDomain } from './brand-logos.js';
import { MARKS } from './brand-marks.js';

// ---------------------------------------------------------------- hotels: like the places a map with a photo card each, with the price; tap = the page
/** The hotel chain (from the name) or the booking site (from the link) as a small logo; marks only. */
const hotelBrand = h => {
  const key = byName(h.name, ['stay']) || byDomain(h.url);
  return key && MARKS[key]?.kind === 'stay' ? `<i class="blk-hotel__brand">${logoHtml({ mark: key, name: MARKS[key].name }, { cls: 'blk-logo blk-logo--sm', label: true })}</i>` : '';
};
/** "Lissabon · 15.–22. Jan." as the place and the dates. */
const titleOf = card => { const [town, ...dates] = String(card.title).split(/\s*·\s*/); return { town: town.replace(/^.* in /, ''), dates: dates.join(' · ') }; }; // "Hotels in München" is in München
const perNight = () => t('/Nacht', '/night');
const bareNight = text => /^(.*\d.*?)\s*(?:\/|pro|je|(?:für )?(?:die|eine)|(?:for )?(?:a|one)|per)\s*(?:Nacht|Übernachtung|night)$/i.exec(String(text ?? '').trim())?.[1];
/** "105 €" and "105 € pro Nacht" are the same price of a night; any other text stays as it is. */
const nightOf = h => ({ price: bareNight(h.price) ?? (h.price || ''), per: bareNight(h.price) || fare(h.price) ? perNight() : '' });
const nightHtml = h => (h.price ? `<b>${esc(nightOf(h).price)}</b>${nightOf(h).per}` : '');
const starsWords = n => t(`${n} Sterne`, n === 1 ? '1 star' : `${n} stars`);
const classStars = n => { const full = Math.round(Number(n) || 0); return full > 0 && full <= 5 ? `<span class="blk-class" role="img" aria-label="${starsWords(full)}">${svg('starfill', 10).repeat(full)}</span>` : ''; };
const said = (label, value) => (value ? (value.toLowerCase().includes(label.toLowerCase().slice(0, 5)) ? value : `${label} ${value}`) : '');
/** A word that is good news gets a tick, anything else a plain dot. */
const good = text => /inkl|gratis|kostenlos|kostenfrei|frei |included|free/i.test(text) && !/nicht|kein|not |no /i.test(text);
const breakfastOf = h => said(t('Frühstück', 'Breakfast'), h.breakfast);
/** A bed among strangers is not what one takes the price of a hotel for: the list says so, not only the hotel's own page. */
const sharedRoom = h => (/schlafsaal|mehrbettzimmer|gemeinschaftszimmer|\bdorm|shared (?:room|dorm)/i.test(h.room || '') ? h.room : '');
const cancelOf = h => said(t('Stornierung', 'Cancellation'), h.cancel);
/** What the stay costs, as a price alone ("738 € gesamt", "738 € für 7 Nächte"), or '' when it is not sure. */
const totalOf = h => { const text = String(h.total ?? '').trim().replace(/\s*(?:(?:ins)?gesamt|total|(?:für|for) \d+ (?:Nächte|Nacht|nights?))$/i, ''); return fare(text) ? text : ''; };
/** The line under a name: its rating first, then what else is known. */
const lineHtml = (entry, line) => (entry.rating != null || line ? `<span class="blk-place__line">${entry.rating != null ? `<span class="blk-place__rate">${stars(entry.rating)}</span>` : ''}${line ? `<span class="blk-sub">${line}</span>` : ''}</span>` : '');
const hotelPins = card => pinsOf(card.items.slice(0, 60), h => ({ image: picturesOf(h)[0] || '', icon: 'key', rating: h.rating ?? null, open: null, state: '', rest: h.price ? '' : h.area || '', ...nightOf(h) }));
const hotelsTitle = () => t('Hotels auf der Karte', 'Hotels on the map');
function hotels(card, view) {
  const pins = hotelPins(card), pictures = card.items.some(h => picturesOf(h).length);
  const more = card.total > card.items.length ? `<button type="button" class="blk-more" data-say="${esc(t(`Such weitere Hotels für ${card.title}`, `Find more hotels for ${card.title}`))}">${svg('search', 12)} ${t('Weitere suchen', 'Find more')}</button>` : '';
  return `<div class="blk-card blk-places blk-hotels"><div class="blk-head"><div><b class="blk-head__title">${esc(card.title)}</b><span class="blk-head__sub">${[card.nights, card.guests].filter(Boolean).map(esc).join(' · ')}</span></div>${more}</div>
    ${mapBox({ pins, photos: true, whole: pins.length === card.items.length, label: hotelsTitle(), size: pins.length > 4 ? 'tall' : '' })}<ul class="blk-list">${shownOf(card.items, view).map((h, i) => {
    const line = [classStars(h.stars), esc(h.area || h.address || ''), esc(sharedRoom(h)), esc(breakfastOf(h))].filter(Boolean).join(' · ');
    return `<li><button type="button" class="blk-place blk-place--price${pictures ? '' : ' blk-place--text'}" data-open="${i}">${pictures ? `<span class="blk-place__img">${hotelBrand(h)}${img(picturesOf(h)[0], 'blk-place__pic', '', 'key')}</span>` : ''}
      <span class="blk-place__text"><b>${pictures ? '' : hotelBrand(h)}${esc(h.name)}</b>${lineHtml(h, line)}</span>
      <span class="blk-place__cost">${h.price ? `<span class="blk-money${fare(nightOf(h).price) || nightOf(h).price.length < 13 ? ' is-price' : ''}">${nightHtml(h)}</span>` : ''}${totalOf(h) ? `<span class="blk-sub is-price">${esc(totalOf(h))} ${t('gesamt', 'total')}</span>` : ''}</span></button></li>`;
  }).join('')}</ul>${moreButton(card.items, view)}</div>`;
}

// ---- the page of a hotel
const HOTEL_FEATURES = () => ({
  ...FEATURES(), wifi: ['signal', t('WLAN', 'Wi-Fi')], breakfast: ['cup', t('Frühstück', 'Breakfast')], restaurant: ['store', t('Restaurant', 'Restaurant')], bar: ['cup', t('Bar', 'Bar')],
  pool: ['droplet', t('Pool', 'Pool')], spa: ['sparkles', t('Wellness', 'Spa')], gym: ['target', t('Fitness', 'Gym')], aircon: ['snowflake', t('Klimaanlage', 'Air conditioning')], parking: ['car', t('Parkplatz', 'Parking')],
  family: ['users', t('Familienzimmer', 'Family rooms')], shuttle: ['car', t('Flughafen-Shuttle', 'Airport shuttle')], rooftop: ['sun', t('Dachterrasse', 'Rooftop terrace')], terrace: ['sun', t('Terrasse', 'Terrace')],
  garden: ['sun', t('Garten', 'Garden')], balcony: ['sun', t('Balkon', 'Balcony')], view: ['binoculars', t('Aussicht', 'View')], beach: ['umbrella', t('Strand', 'Beach')], elevator: ['chevronsExpandVertical', t('Aufzug', 'Lift')],
  kitchen: ['store', t('Küche', 'Kitchen')], roomservice: ['bell', t('Zimmerservice', 'Room service')], reception24: ['clock', t('Rezeption rund um die Uhr', '24-hour reception')], nonsmoking: ['checkc', t('Nichtraucher', 'Non-smoking')], ev: ['plug', t('Ladesäule', 'EV charging')],
});
/** The features as chips. A word the app does not know is shown as it was written, a bare key ("swimming_pool") is not. */
const chips = (list, names) => (list || []).map(key => (Object.hasOwn(names, key) ? names[key] : /^[A-ZÄÖÜ\d]|\s/.test(key) ? ['checkc', esc(key)] : null)).filter(Boolean)
  .map(([icon, label]) => `<li class="blk-chip">${svg(icon, 13)}${label}</li>`).join('');
const link = (url, text) => `<a class="blk-fact__link" href="${esc(url)}" target="_blank" rel="noopener noreferrer">${esc(text)} ${svg('external', 11)}</a>`;
const phoneHtml = phone => {
  const tel = telLink(phone);
  return !phone ? '' : tel ? `<a class="blk-fact__link" href="${esc(tel)}" aria-label="${esc(t(`${phone} anrufen`, `Call ${phone}`))}">${esc(phone)}</a>` : `<span class="blk-fact__copy">${esc(phone)}</span>`;
};
const guestsLine = card => [card.nights, card.guests].filter(Boolean).map(esc).join(' · ');
/** What the stay costs and what is in it. */
function stayHtml(h, card) {
  const terms = [h.room, breakfastOf(h), cancelOf(h)].filter(Boolean).map(text => `<li class="${good(text) ? 'is-good' : ''}">${svg(good(text) ? 'check' : text === h.room ? 'key' : 'info', 13)}<span>${esc(text)}</span></li>`).join('');
  if (!h.price && !h.total && !terms) return '';
  return `<div class="blk-stay"><div class="blk-stay__cost">${h.price ? `<span class="blk-stay__night">${h.was ? `<s>${esc(bareNight(h.was) ?? h.was)}</s> ` : ''}${nightHtml(h)}</span>` : ''}${h.total ? `<span class="blk-stay__total"><b class="blk-money">${esc(totalOf(h) || h.total)}</b><span class="blk-sub">${guestsLine(card)}</span></span>` : ''}</div>${terms ? `<ul class="blk-stay__terms">${terms}</ul>` : ''}</div>`;
}
function hotelHtml(h, card) {
  const url = safeUrl(h.url), brand = byDomain(h.url), agency = brand && MARKS[brand]?.kind === 'stay' && !byName(h.name, ['stay']), site = safeUrl(h.site) || (agency ? '' : url);
  const line = [classStars(h.stars), h.kind && !/^hotel$/i.test(h.kind) ? `<span class="blk-sub">${esc(h.kind)}</span>` : '', h.area ? `<span class="blk-sub">${esc(h.area)}</span>` : ''].filter(Boolean);
  const reviews = h.reviews ? `<span class="blk-sub">${t(`${Number(h.reviews).toLocaleString('de-DE')} Bewertungen`, `${Number(h.reviews).toLocaleString('en-GB')} reviews`)}</span>` : '';
  const times = [h.checkin && t(`Check-in ${h.checkin}`, `Check-in ${h.checkin}`), h.checkout && t(`Check-out ${h.checkout}`, `Check-out ${h.checkout}`)].filter(Boolean);
  const list = chips(h.features, HOTEL_FEATURES());
  const facts = fact('clock', t('An- und Abreise', 'Arrival and departure'), times.map(text => `<span>${esc(text)}</span>`).join(''))
    + fact('mappin', t('Lage', 'Location'), [h.address, h.distance].filter(Boolean).map((text, i) => `<span${i || !h.address ? ' class="blk-sub"' : ''}>${esc(text)}</span>`).join(''))
    + fact('phone', t('Telefon', 'Phone'), phoneHtml(h.phone)) + fact('globe', t('Webseite', 'Website'), site ? link(site, bare(site)) : '')
    + fact('tag', t('Angebot', 'Offer'), url && url !== site ? link(url, agency ? MARKS[brand].name : bare(url)) : '');
  return `${gallery(h)}<div class="mw-text"><h3 class="mw-name">${esc(h.name)}</h3>${line.length ? `<div class="blk-dialog__line">${line.join(DOT)}</div>` : ''}${h.rating != null ? `<div class="blk-dialog__line">${stars(h.rating)}${reviews}</div>` : ''}
    ${stayHtml(h, card)}${h.about ? `<p class="blk-about">${esc(h.about)}</p>` : ''}${list ? `<ul class="blk-chips">${list}</ul>` : ''}${facts ? `<div class="blk-facts">${facts}</div>` : ''}</div>
    <div class="mw-foot mw-foot--book">${mapsButton()}<button type="button" class="btn primary" data-act="book">${t('Buchen', 'Book')}</button></div>`;
}
/** The booking sheet of a hotel: its photo, when and for whom, what it costs. */
function bookHotel(h, card, ask) {
  const { town, dates } = titleOf(card), src = picturesOf(h)[0], total = totalOf(h) || t('Gesamtpreis unbekannt', 'Total unknown');
  const row = (label, value) => (value ? `<div><dt>${label}</dt><dd>${esc(value)}</dd></div>` : '');
  // Without a sure total the sheet still says what is known ("ca. 420 €", the price of a night).
  const cost = totalOf(h) ? '' : h.total || (nightOf(h).per ? t(`${nightOf(h).price} pro Nacht`, `${nightOf(h).price} per night`) : h.price || '');
  const terms = [breakfastOf(h), cancelOf(h)].filter(Boolean).map(text => `<li class="${good(text) ? 'is-good' : ''}">${svg(good(text) ? 'check' : 'info', 13)}<span>${esc(text)}</span></li>`).join('');
  return ask({
    title: t('Hotel buchen', 'Book hotel'), wish: t('Wunsch, z. B. ruhiges Zimmer', 'Request, e.g. a quiet room'), total, button: t('Buchen', 'Book'),
    body: `<section class="blk-pass blk-pass--stay">${src ? `<img class="blk-pass__photo" src="${esc(imageSrc(src))}" alt="" data-else="key">` : ''}
      <header><b>${esc(h.name)}</b>${classStars(h.stars)}${h.area || town ? `<span>${esc(h.area || town)}</span>` : ''}</header>
      <dl class="blk-pass__stub">${row(t('Zeitraum', 'Dates'), dates)}${row(t('Dauer', 'Length'), card.nights)}${row(t('Gäste', 'Guests'), card.guests)}${row(t('Zimmer', 'Room'), h.room)}${row('Check-in', h.checkin)}${row('Check-out', h.checkout)}${row(t('Preis', 'Price'), cost)}</dl>${terms ? `<ul class="blk-stay__terms">${terms}</ul>` : ''}</section>`,
    text: wish => [t(`Bitte buch das Hotel ${h.name}${town ? ` in ${town}` : ''}:`, `Please book the hotel ${h.name}${town ? ` in ${town}` : ''}:`), [dates, card.nights, card.guests, h.room].filter(Boolean).join(' · '),
      totalOf(h) ? `${t('Gesamt', 'Total')}: ${totalOf(h)}` : cost ? `${t('Preis', 'Price')}: ${cost}` : total, ...(wish ? [`${t('Wunsch', 'Request')}: ${wish}`] : [])].join('\n'),
  });
}
const pointOf = p => ({ name: p.name, address: p.address, lat: p.lat == null || p.lat === '' ? NaN : Number(p.lat), lon: p.lon == null || p.lon === '' ? NaN : Number(p.lon) });
function hotelsAct({ card, d, page, ask, host }) {
  const i = page ?? (d?.open != null ? Number(d.open) : null);
  if (!d?.bigmap && !card.items[i]) return;
  pagesWindow({ card, first: d?.bigmap ? null : i, host, pins: hotelPins(card), title: hotelsTitle(), html: h => hotelHtml(h, card), act: 'book', run: h => bookHotel(h, card, ask), all: t('Alle Hotels', 'All hotels') });
}

// ---------------------------------------------------------------- places: always a map, a photo card at every place; tap = its page in the large map
const DOT = '<i class="blk-dot" aria-hidden="true"></i>';
/** The day the user asked about (`day` of the card, "2027-01-02") as a date, while it is still ahead; else null: then "now" counts. */
function dayAhead(card, now = new Date()) {
  const [year, month, date] = String(card?.day || '').split('-').map(Number), day = new Date(year, month - 1, date);
  return day > now ? day : null;
}
/** Open or closed now, or on the day asked about: from the opening hours when they can be read, else what the Orbi said. */
function stateOf(p, card) {
  const ahead = dayAhead(card);
  if (ahead) {
    // "Closed" at this hour says nothing about Saturday, and neither does the Orbi's `open`.
    const on = openOn(weekHours(p.opening_hours), p.countrycode, card.day, p.opening_hours);
    if (!on) return null;
    const near = ahead - Date.now() < 6 * 864e5, name = ahead.toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { weekday: 'short', ...(near ? {} : { day: 'numeric', month: 'numeric' }) });
    const short = near && lang !== 'en' ? `${name.replace(/\.$/, '')}.` : name; // "Sa.", like on the weather card
    return { open: on.open, word: `${short} ${on.open ? t('geöffnet', 'open') : t('geschlossen', 'closed')}`, more: on.text };
  }
  const now = openNow(weekHours(p.opening_hours), p.countrycode, undefined, p.opening_hours);
  // A holiday the source treats differently: no claim, also not the Orbi's.
  if (now?.open === null) return null;
  if (now) return { open: now.open, word: now.open ? t('Geöffnet', 'Open') : t('Geschlossen', 'Closed'), more: now.text };
  // What the Orbi said was true when the card was shown; an hour later it may not be.
  if (card?.seenAt && Date.now() - card.seenAt > 36e5) return null;
  return p.open == null ? null : { open: p.open, word: p.open ? t('Geöffnet', 'Open') : t('Geschlossen', 'Closed'), more: p.hours || '' };
}
const stateHtml = state => (state ? `<span class="${state.open ? 'blk-open' : 'blk-closed'}">${state.word}</span>${state.more ? ` <span class="blk-sub">${esc(state.more)}</span>` : ''}` : '');
/** A quiet sign for what a place is, where it has no picture. */
function placeIcon(p) {
  const kind = `${p.kind || ''} ${p.cuisine || ''}`.toLowerCase();
  return /caf|kaffee|coffee|tee|tea|röst|roast|bäck|baker|konditor/.test(kind) ? 'cup' : /shop|laden|geschäft|markt|market|store/.test(kind) ? 'bag' : 'mappin';
}
/** Places with a point, as pins with everything their card on the map shows. A very long list keeps to the first 60. */
const placePins = card => pinsOf(card.items.slice(0, 60), p => {
  const state = stateOf(p, card);
  return { image: picturesOf(p)[0] || '', icon: placeIcon(p), rating: p.rating ?? null, open: state ? state.open : null, state: state?.word || '', rest: state ? (state.open ? state.more : '') : p.kind || p.address || '' };
});
const placesTitle = () => t('Orte auf der Karte', 'Places on the map');
function places(card, view) {
  const pins = placePins(card), pictures = card.items.some(p => picturesOf(p).length); // without any photo the list has no empty picture column
  // Under the name one line: category, open or closed, price (an address only when there is nothing else).
  const kindLine = p => [esc(p.kind || ''), (state => (state ? `<span class="${state.open ? 'blk-open' : 'blk-closed'}">${state.word}</span>` : ''))(stateOf(p, card)), esc(p.price || '')].filter(Boolean).join(' · ') || esc(p.address || '');
  // The list says what the map cannot: it is hidden (blocks.css) once every place has its card on the map.
  return `<div class="blk-card blk-places">${mapBox({ pins, photos: true, whole: pins.length === card.items.length, label: placesTitle(), size: pins.length > 4 ? 'tall' : '' })}<ul class="blk-list">${shownOf(card.items, view).map((p, i) => {
    const src = picturesOf(p)[0];
    return `<li><button type="button" class="blk-place${pictures ? '' : ' blk-place--text'}" data-open="${i}">${pictures ? `<span class="blk-place__img">${img(src, 'blk-place__pic', '', placeIcon(p))}</span>` : ''}
      <span class="blk-place__text"><b>${esc(p.name)}</b>${lineHtml(p, kindLine(p))}</span></button></li>`;
  }).join('')}</ul>${moreButton(card.items, view)}${card.source && card.source !== 'OpenStreetMap' ? `<span class="blk-sub blk-source">${esc(card.source)}</span>` : ''}</div>`; // OpenStreetMap is named on the map
}

// ---- the page of a place
const FEATURES = () => ({
  outdoor: ['sun', t('Draußen sitzen', 'Outdoor seating')], wheelchair: ['access', t('Barrierefrei', 'Wheelchair accessible')], wheelchair_limited: ['access', t('Teilweise barrierefrei', 'Partly wheelchair accessible')],
  vegetarian: ['checkc', t('Vegetarisch', 'Vegetarian')], vegan: ['checkc', t('Vegan', 'Vegan')], takeaway: ['bag', t('Zum Mitnehmen', 'Takeaway')], delivery: ['bag', t('Lieferung', 'Delivery')],
  wifi: ['signal', t('WLAN', 'Wi-Fi')], dogs: ['checkc', t('Hunde erlaubt', 'Dogs welcome')], reservation: ['calendar', t('Reservierung möglich', 'Takes reservations')],
});
const bare = url => { try { const { hostname, pathname } = new URL(url); return hostname.replace(/^www\./, '') + (pathname.length > 1 && pathname.length < 18 ? pathname.replace(/\/$/, '') : ''); } catch { return ''; } };
function placeHtml(p, card) {
  const state = stateOf(p, card), week = weekHours(p.opening_hours), url = safeUrl(p.url), features = chips(p.features, FEATURES());
  const hours = week ? `<dl class="blk-week">${weekRows(week, p.countrycode).map(row => `<div${row.today ? ' class="is-today" aria-current="date"' : ''}><dt>${row.name}</dt><dd>${esc(row.text)}</dd></div>`).join('')}</dl>` : (p.opening_hours || p.hours) ? `<span>${esc(p.opening_hours || p.hours)}</span>` : '';
  const line = [p.rating != null ? stars(p.rating) : '', p.kind ? `<span class="blk-sub">${esc(p.kind)}</span>` : '', p.price ? `<span class="blk-sub">${esc(p.price)}</span>` : ''].filter(Boolean);
  const facts = fact('clock', t('Öffnungszeiten', 'Opening hours'), hours) + fact('mappin', t('Adresse', 'Address'), p.address ? `<span>${esc(p.address)}</span>` : '')
    + fact('phone', t('Telefon', 'Phone'), phoneHtml(p.phone))
    + fact('globe', t('Webseite', 'Website'), url ? link(url, bare(url)) : '')
    + fact(placeIcon(p) === 'cup' ? 'cup' : 'star', t('Küche', 'Cuisine'), p.cuisine ? `<span>${esc(p.cuisine)}</span>` : '');
  return `${gallery(p)}<div class="mw-text"><h3 class="mw-name">${esc(p.name)}</h3>${line.length ? `<div class="blk-dialog__line">${line.join(DOT)}</div>` : ''}${state ? `<div class="blk-dialog__line">${stateHtml(state)}</div>` : ''}${p.about ? `<p class="blk-about">${esc(p.about)}</p>` : ''}${features ? `<ul class="blk-chips">${features}</ul>` : ''}${facts ? `<div class="blk-facts">${facts}</div>` : ''}</div>
    <div class="mw-foot">${mapsButton()}${p.table && tableDays(p, new Date()).some(day => day.slots.length) ? `<button type="button" class="btn" data-act="table">${t('Tisch reservieren', 'Reserve a table')}</button>` : ''}</div>`;
}
/**
 * The large map of a card, with the page of entry `first` open or (null) with all entries. `html(entry)` is its page, `act` the
 * button on it that closes the window and runs `run(entry)`.
 */
function pagesWindow({ card, first, host, pins, title, html, act, run, all }) {
  const wire = p => root => { wireGallery(root); wireMaps(root, pointOf(p)); }, source = host?.querySelector('.mv');
  // Without any point there is no map to lie on: the page is an ordinary dialog.
  if (!pins.length) {
    const p = card.items[first], ctl = openDialog({ title: p.name, label: p.name, className: 'blk-dialog mw-alone', body: `<div class="mw-page">${html(p)}</div>` }, { [act]: own => { own.close(); run(p); } }, host);
    return wire(p)(ctl.card);
  }
  openMapWindow({
    title, spec: { pins, photos: true }, source, first: first == null ? null : first + 1, host, all,
    page: n => { const p = card.items[n - 1]; return { label: p.name, html: html(p), wire: wire(p) }; },
    acts: { [act]: (n, own) => { own.close(); run(card.items[n - 1]); } },
  });
}
function placesAct({ card, d, page, ask, host }) {
  const i = page ?? (d?.open != null ? Number(d.open) : null);
  if (!d?.bigmap && !card.items[i]) return;
  pagesWindow({ card, first: d?.bigmap ? null : i, host, pins: placePins(card), title: placesTitle(), html: p => placeHtml(p, card), act: 'table', run: p => askTable(p, ask, new Date(), dayAhead(card)) });
}

// ---- a table at a place: how many, which day, what time
const DAYS_AHEAD = 14;
const longDay = date => date.toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { weekday: 'short', day: 'numeric', month: 'short' });
/** The half hours a place takes guests on a day (minutes), from its opening hours; without them from 11 to 22. */
function slotsOf(p, week, date, now) {
  const at = { year: date.getFullYear(), month: date.getMonth() + 1, date: date.getDate(), day: (date.getDay() + 6) % 7 };
  // A holiday or a date of the source counts; where it cannot be said, the times of the week stay.
  const spans = week ? timesOn(week, p.countrycode, at, p.opening_hours) ?? week[at.day] : [[660, 1350]], from = date.toDateString() === now.toDateString() ? now.getHours() * 60 + now.getMinutes() + 30 : 0;
  return [...new Set(spans.flatMap(([a, b]) => { const list = []; for (let m = Math.ceil(a / 30) * 30; m <= Math.min(b, 1440) - 60; m += 30) if (m >= from) list.push(m); return list; }))].sort((a, b) => a - b);
}
/** The days a table can be asked for, from today, each with its times (none: closed). */
function tableDays(p, now) {
  const week = weekHours(p.opening_hours);
  return Array.from({ length: DAYS_AHEAD }, (_, i) => { const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() + i); return { date, slots: slotsOf(p, week, date, now) }; });
}
export function askTable(p, ask, now = new Date(), wanted = null) {
  const cafe = placeIcon(p) === 'cup', src = picturesOf(p)[0], days = tableDays(p, now);
  const pick = { people: 2, day: Math.max(0, days.findIndex(day => day.slots.length)), time: cafe ? 900 : 1140 };
  const asked = days.findIndex(({ date, slots }) => slots.length && date.toDateString() === wanted?.toDateString());
  if (asked >= 0) pick.day = asked;
  const near = () => { const { slots } = days[pick.day]; pick.time = slots.reduce((a, b) => (Math.abs(b - pick.time) < Math.abs(a - pick.time) ? b : a), slots[0] ?? pick.time); };
  near();
  const chip = (name, value, on, label, off = false) => `<button type="button" class="blk-slot" role="radio" aria-checked="${on}" tabindex="${on ? 0 : -1}" data-${name}="${value}"${off ? ' disabled' : ''}>${label}</button>`;
  const dayName = ({ date }, i) => (i === 0 ? t('Heute', 'Today') : i === 1 ? t('Morgen', 'Tomorrow') : esc(date.toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { weekday: 'short' })));
  const mark = '<i class="blk-slots__on" aria-hidden="true"></i>'; // the choice: it slides from one chip to the next
  const dayRow = () => mark + days.map((day, i) => chip('day', i, i === pick.day, `<span>${dayName(day, i)}</span><b>${day.date.getDate()}.</b>`, !day.slots.length)).join('');
  const timeRow = () => mark + days[pick.day].slots.map(m => chip('time', m, m === pick.time, clock(m))).join('');
  const where = [p.name, p.address].filter(Boolean).join(', ');
  return ask({
    title: t('Tisch reservieren', 'Reserve a table'), wish: t('Wunsch, z. B. Fensterplatz', 'Request, e.g. a window seat'), button: t('Anfragen', 'Request'),
    body: `<div class="blk-who">${src ? `<img src="${esc(imageSrc(src))}" alt="" data-else="${placeIcon(p)}">` : `<span class="blk-who__icon">${svg(placeIcon(p), 18)}</span>`}<div><b>${esc(p.name)}</b>${p.address ? `<span class="blk-sub">${esc(p.address)}</span>` : ''}</div></div>
      <div class="blk-people"><span>${t('Personen', 'People')}</span><span class="blk-qty blk-qty--big"><button type="button" class="blk-qty__b" data-people="-1" aria-label="${t('Weniger Personen', 'Fewer people')}">${svg('minus', 14)}</button><output aria-live="polite">${pick.people}</output><button type="button" class="blk-qty__b" data-people="1" aria-label="${t('Mehr Personen', 'More people')}">${svg('plus', 14)}</button></span></div>
      <div class="blk-slots blk-slots--days" role="radiogroup" aria-label="${t('Tag', 'Day')}">${dayRow()}</div><div class="blk-slots" role="radiogroup" aria-label="${t('Uhrzeit', 'Time')}">${timeRow()}</div>`,
    text: wish => {
      const day = longDay(days[pick.day].date), time = clock(pick.time);
      return t(`Bitte reservier einen Tisch bei ${where} für ${pick.people === 1 ? '1 Person' : `${pick.people} Personen`}, ${day} um ${time}.${wish ? ` Wunsch: ${wish}` : ''}`, `Please reserve a table at ${where} for ${pick.people === 1 ? '1 person' : `${pick.people} people`}, ${day} at ${time}.${wish ? ` Request: ${wish}` : ''}`);
    },
    wire: root => {
      const [dayBox, timeBox] = root.querySelectorAll('.blk-slots'), output = root.querySelector('output');
      const center = (box, smooth) => { const on = box.querySelector('[aria-checked="true"]'); if (on) box.scrollTo({ left: on.offsetLeft - (box.clientWidth - on.offsetWidth) / 2, behavior: smooth && !reducedMotion() ? 'smooth' : 'auto' }); };
      /** Puts the mark under the chosen chip; `slides`: from where it is right now, also in the middle of a slide. */
      const put = (box, slides) => {
        const on = box.querySelector('[aria-checked="true"]'), sign = box.querySelector('.blk-slots__on'), from = sign.getBoundingClientRect();
        sign.hidden = !on;
        if (!on) return;
        for (const running of sign.getAnimations()) running.cancel();
        Object.assign(sign.style, { left: `${on.offsetLeft}px`, top: `${on.offsetTop}px`, width: `${on.offsetWidth}px`, height: `${on.offsetHeight}px` });
        const to = sign.getBoundingClientRect();
        if (slides && from.width && !reducedMotion()) sign.animate({ translate: [`${from.left - to.left}px 0`, '0 0'], width: [`${from.width}px`, `${to.width}px`] }, { duration: ms(280), easing: curve('orbit-ease-out') });
      };
      const choose = (box, on) => { for (const b of box.querySelectorAll('button')) { b.setAttribute('aria-checked', String(b === on)); b.tabIndex = b === on ? 0 : -1; } put(box, true); center(box, true); };
      /** The times of another day come in from its side; a day with the same times changes nothing but the choice. */
      const times = way => {
        const now = days[pick.day].slots, same = [...timeBox.querySelectorAll('button')].map(b => Number(b.dataset.time)).join() === now.join();
        if (same) return choose(timeBox, timeBox.querySelector(`[data-time="${pick.time}"]`));
        timeBox.innerHTML = timeRow(); center(timeBox, false); put(timeBox);
        if (reducedMotion()) return;
        const seen = [...timeBox.children].filter(el => el.offsetLeft + el.offsetWidth > timeBox.scrollLeft && el.offsetLeft < timeBox.scrollLeft + timeBox.clientWidth && el.matches('button'));
        const order = way < 0 ? seen.reverse() : seen;
        order.forEach((el, i) => el.animate({ opacity: [0, 1], translate: [`${way * 14}px 0`, '0 0'] }, { duration: ms(240), delay: ms(i * 18), easing: curve('orbit-ease-out'), fill: 'backwards' }));
        const at = order.findIndex(el => Number(el.dataset.time) === pick.time);
        timeBox.querySelector('.blk-slots__on').animate({ opacity: [0, 1], translate: [`${way * 14}px 0`, '0 0'] }, { duration: ms(240), delay: ms(Math.max(0, at) * 18), easing: curve('orbit-ease-out'), fill: 'backwards' });
      };
      for (const box of [dayBox, timeBox]) { center(box, false); put(box); }
      root.addEventListener('click', event => {
        const button = event.target.closest('[data-people], [data-day], [data-time]'), d = button?.dataset;
        if (!d) return;
        if (d.people) {
          pick.people = Math.max(1, Math.min(20, pick.people + Number(d.people)));
          output.textContent = String(pick.people);
          if (!reducedMotion()) output.animate({ opacity: [.3, 1], translate: [`0 ${Number(d.people) * 5}px`, '0 0'] }, { duration: ms(160), easing: curve('orbit-ease-out') });
        } else if (d.day) {
          const way = Number(d.day) - pick.day;
          if (!way) return;
          pick.day = Number(d.day); choose(dayBox, button); near(); times(Math.sign(way));
        } else { pick.time = Number(d.time); choose(timeBox, button); }
      });
      root.addEventListener('keydown', event => {
        const box = event.target.closest?.('.blk-slots'), step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
        if (!box || !step) return;
        event.preventDefault();
        const list = [...box.querySelectorAll('button:not(:disabled)')], next = list[(list.indexOf(event.target) + step + list.length) % list.length];
        next.focus({ preventScroll: true }); next.click();
      });
    },
  });
}

// ---------------------------------------------------------------- map
/** A numbered row of a map list: the number in the marker's look, the name and a quiet line. */
const pinRow = p => `<li class="blk-pin"><span class="blk-pin__n" aria-hidden="true">${esc(String(p.n))}</span><span class="blk-pin__text"><b>${esc(p.name)}</b>${p.note ? `<span class="blk-sub">${esc(p.note)}</span>` : ''}</span></li>`;
/** The large map of numbered places, with their names beside it. */
const namesWindow = (spec, title, host) => openMapWindow({ title, spec, source: host?.querySelector('.mv'), list: `<ol class="blk-list blk-pins">${spec.pins.map(pinRow).join('')}</ol>`, host });
/** The places of the map card. An Orbi that numbers them itself ("1. Prager Burg", all in order) would show every number twice. */
const spotsOf = ({ items }) => {
  const bare = items.map((p, i) => { const [, n, name] = String(p.name).match(/^\s*(\d+)[.):]\s+(.+)$/) || []; return Number(n) === i + 1 ? { ...p, name } : null; });
  return items.length > 1 && bare.every(Boolean) ? bare : items;
};
function map(card) {
  const spots = spotsOf(card), pins = pinsOf(spots), title = card.title || t('Karte', 'Map');
  return `<div class="blk-card blk-places blk-map">${head(esc(title))}${mapBox({ pins, center: card.center, zoom: card.zoom, label: title })}
    <ol class="blk-list blk-pins">${spots.map((p, i) => pinRow({ name: p.name, note: p.note, n: i + 1 })).join('')}</ol></div>`;
}
function mapAct({ card, d, host }) {
  if (d?.bigmap) namesWindow({ pins: pinsOf(spotsOf(card), p => ({ note: p.note })), center: card.center, zoom: card.zoom }, card.title || t('Karte', 'Map'), host);
}

/**
 * The first large picture is over a megabyte, so it is fetched before the click: a map that stays in sight for a moment
 * (not one that is only scrolled past) or that the pointer reaches is ready to open at once.
 */
const warm = el => { if (el.isConnected) { warmWindow(el); loadMapApps(); } };
const waiting = new WeakMap();
const seen = new IntersectionObserver(entries => {
  for (const { target, isIntersecting } of entries) {
    clearTimeout(waiting.get(target));
    if (isIntersecting) waiting.set(target, setTimeout(() => { seen.unobserve(target); warm(target); }, 600));
  }
}, { threshold: .5 });

/** Draws the maps below `root` and has their large pictures fetched in time. */
export function drawMaps(root) {
  drawStills(root);
  for (const el of root.querySelectorAll('.mv[data-map-view]')) { el.addEventListener('pointerenter', () => warm(el), { once: true }); seen.observe(el); }
}
export const DRAW = { hotels, places, map };
export const ACT = { hotels: hotelsAct, places: placesAct, map: mapAct };
