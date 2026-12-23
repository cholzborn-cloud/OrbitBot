// "In Karten öffnen ▾" on the page of a place: opens it in Apple Maps; the arrow lists the other map apps of this Mac, then Google Maps
// on the web. Which apps are there, and their real icons, says the Mac app (command `map_apps`); it also hands a link like
// maps:// or tel: to macOS (apps/macos/src/access.rs). In a browser the buttons open the web pages of both services.
import { hasNative, nativeInvoke } from './app.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { MARKS } from './brand-marks.js';
import { closeMenuAt, openContextMenu } from './context-menu.js';

const q = encodeURIComponent;
const point = p => (Number.isFinite(p.lat) && Number.isFinite(p.lon) ? `${p.lat},${p.lon}` : '');
const words = p => q([p.name, p.address].filter(Boolean).join(', '));
/** Apple Maps: the name as the title at exactly this address. A search for the name alone finds another branch of a chain. */
const apple = p => (p.address ? `address=${q(p.address)}&q=${q(p.name)}${point(p) ? `&ll=${point(p)}` : ''}` : `q=${q(p.name)}${point(p) ? `&sll=${point(p)}` : ''}`);
/** The link that shows a place, by the URL scheme of the app (its own documented form). Without a point only a search works. */
const LINKS = {
  maps: p => `maps://?${apple(p)}`,
  comgooglemaps: p => `comgooglemaps://?q=${words(p)}${point(p) ? `&center=${point(p)}` : ''}`,
  waze: p => `waze://?q=${words(p)}${point(p) ? `&ll=${point(p)}` : ''}`,
  om: p => (point(p) ? `om://map?v=1&ll=${point(p)}&n=${q(p.name)}` : ''),
  citymapper: p => (point(p) ? `citymapper://directions?endcoord=${q(point(p))}&endname=${q(p.name)}${p.address ? `&endaddress=${q(p.address)}` : ''}` : ''),
  'here-route': p => (point(p) ? `here-route://mycurrentlocation/${point(p)},${q(p.name)}` : ''),
  magicearth: p => (point(p) ? `magicearth://?show_on_map&lat=${p.lat}&lon=${p.lon}&name=${q(p.name)}` : ''),
};
const WEB = { apple: p => `https://maps.apple.com/?${apple(p)}`, google: p => `https://www.google.com/maps/search/?api=1&query=${words(p)}` };
export const mapLink = (scheme, place) => LINKS[scheme]?.(place) || '';

/** The Google Maps pin in its own colours; a trademark of Google, shown only to name the service. */
const GOOGLE = '<svg class="mw-app" viewBox="-20 0 132.3 132.3" aria-hidden="true" focusable="false"><path fill="#1a73e8" d="M60.2 2.2C55.8.8 51 0 46.1 0 32 0 19.3 6.4 10.8 16.5l21.8 18.3L60.2 2.2z"/><path fill="#ea4335" d="M10.8 16.5C4.1 24.5 0 34.9 0 46.1c0 8.7 1.7 15.7 4.6 22l28-33.3-21.8-18.3z"/><path fill="#4285f4" d="M46.2 28.5c9.8 0 17.7 7.9 17.7 17.7 0 4.3-1.6 8.3-4.2 11.4 0 0 13.9-16.6 27.5-32.7-5.6-10.8-15.3-19-27-22.7L32.6 34.8c3.3-3.8 8.1-6.3 13.6-6.3"/><path fill="#fbbc04" d="M46.2 63.8c-9.8 0-17.7-7.9-17.7-17.7 0-4.3 1.5-8.3 4.1-11.3l-28 33.3c4.8 10.6 12.8 19.2 21 29.9l34.1-40.5c-3.3 3.9-8.1 6.3-13.5 6.3"/><path fill="#34a853" d="M59.1 109.2c15.4-24.1 33.3-35 33.3-63 0-7.7-1.9-14.9-5.2-21.3L25.6 98c2.6 3.4 5.3 7.3 7.9 11.3 9.4 14.5 6.8 23.1 12.8 23.1s3.4-8.7 12.8-23.2"/></svg>';
const APPLE = `<svg class="mw-app" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path fill="currentColor" d="${MARKS.apple.d}"/></svg>`;
const icon = app => (/^data:image\/png;base64,[A-Za-z0-9+/=]+$/.test(app?.icon || '') ? `<img class="mw-app" src="${app.icon}" alt="" width="20" height="20">` : '');

let apps = [], asked = null;
/** Asks the Mac app once which map apps there are; a failure (an older app) is asked again the next time. */
export function loadMapApps() {
  if (!hasNative()) return Promise.resolve(apps);
  asked ||= nativeInvoke('map_apps').then(list => { apps = (Array.isArray(list) ? list : []).filter(app => Object.hasOwn(LINKS, app?.scheme)); return apps; }, () => { asked = null; return apps; });
  return asked;
}
const appleApp = () => apps.find(app => app.scheme === 'maps');
/** A link for another app replaces nothing on screen: macOS takes it. A web page opens beside OrbitBot. */
function open(url) {
  const link = document.createElement('a');
  link.href = url; link.rel = 'noopener noreferrer';
  if (url.startsWith('https:')) link.target = '_blank';
  document.body.append(link); link.click(); link.remove();
}

const face = () => `${icon(appleApp()) || APPLE}<span>${t('In Karten öffnen', 'Open in Maps')}</span>`;
export const mapsButton = () => `<span class="mw-maps"><button type="button" class="btn" data-maps="open">${face()}</button><button type="button" class="btn" data-maps="more" aria-haspopup="menu" aria-expanded="false" aria-label="${t('Andere Karten-App', 'Another map app')}">${svg('chevd', 14)}</button></span>`;

export function wireMaps(root, place) {
  const main = root.querySelector('[data-maps="open"]'), more = root.querySelector('[data-maps="more"]');
  if (!main) return;
  if (!appleApp()) loadMapApps().then(() => { if (appleApp()) main.innerHTML = face(); });
  // In a browser the tab opens within the click itself, so no popup blocker stops it. Only the Mac app has to ask first.
  const go = () => open(appleApp() ? mapLink('maps', place) : WEB.apple(place));
  main.addEventListener('click', () => { if (appleApp() || !hasNative()) go(); else loadMapApps().then(go); });
  more.addEventListener('click', async () => {
    if (closeMenuAt(more)) return;
    const others = (await loadMapApps()).filter(app => app.scheme !== 'maps' && mapLink(app.scheme, place));
    const items = others.map(app => ({ id: app.scheme, icon: icon(app) || 'mappin', label: app.name }));
    if (!others.some(app => app.scheme === 'comgooglemaps')) items.push({ id: 'web', icon: GOOGLE, label: 'Google Maps' });
    more.setAttribute('aria-expanded', 'true');
    openContextMenu(more, {
      items, label: t('Andere Karten-App', 'Another map app'), placement: 'top end', offset: 6,
      // As wide as the whole button, so both edges line up.
      onMenuOpen: pop => { pop.classList.add('mw-apps'); pop.style.width = `${more.parentElement.getBoundingClientRect().width}px`; },
      onClose: () => more.setAttribute('aria-expanded', 'false'),
      onAction: key => open(key === 'web' ? WEB.google(place) : mapLink(key, place)),
    });
  });
}

/** The tel: link of a phone number as people write it ("+49 (0)89 242 87 50", "089/24 28 75-0"), or ''. Apple's calling app takes it. */
export function telLink(text) {
  const first = /[+\d(][\d\s()/.\u2010-\u2015-]{4,}/.exec(String(text ?? ''))?.[0] || '';
  const digits = first.replace(/(\+\d[\d\s]*)\(0\)/, '$1').replace(/[^\d+]/g, '').replace(/(?!^)\+/g, '');
  return /^\+?\d{5,15}$/.test(digits) ? `tel:${digits}` : '';
}
