// Step 7 as it would look in the real chat (plan: docs/history/step-7-commerce-plan.md §0). Rules from the
// maintainer (2026-12-08): the Orbi speaks in normal messages; where the app already has a card it uses that
// one (connect, draft, approval, question, secureForm, handoff, attachments). New cards follow the
// step 7 research (2026-12-08) and are drawn by neu-cards.js: products and product page,
// cart, flights, hotels, weather, places, table booking, data table, order and parcel, calendar, status line.
// Each state is the list of messages one real chat shows; neu.js loads it into the real app.
import { art } from './art.js';

const u = text => ({ role: 'user', text });
const o = (text, w) => ({ role: 'bot', text, ...(w ? { w } : {}) });
const card = (text, value) => ({ role: 'bot', text, card: value });
const connect = (plugin, status = 'pending') => card('', { kind: 'connect', plugin, status });
const approve = (reason, what, status = 'pending', extra = {}) => card(what, { kind: 'approval', reason, status, expiresAt: Date.now() + 28 * 60000, ...extra });
const pay = (what, status) => approve('geld', what, status);
const screen = question => card('', { kind: 'handoff', screen: true, question, status: 'pending' });
const vault = (name, status = 'pending') => card('Damit ich die Lieferadresse eintragen kann, gib sie bitte einmal hier ein. Sie wird sicher im Tresor gespeichert.', { kind: 'secureForm', status, secretName: name, secretKind: 'note', fields: ['value'] });
const FILE = { id: 'f-elternbrief', name: 'Rückmeldung-Elternabend.pdf', mediaType: 'application/pdf', size: 143360 };
const draft = status => card('', {
  kind: 'draft', status, channel: 'gmail', recipients: ['frau.weber@schule.example'], subject: 'AW: Elternabend am Donnerstag',
  body: 'Hallo Frau Weber,\n\nDonnerstag um 19 Uhr passt, ich komme gern. Die Rückmeldung hängt an.\n\nViele Grüße\nAlex', attachments: [FILE],
});
const line = (icon, title, text) => o('', { type: 'line', icon, title, text });

// ---------------------------------------------------------------- shopping
const shoe = (id, name, brand, shop, color, price, a, b, note, extra = {}) => ({ id, name, brand, shop, color, price, image: art(a, b, 'shoe'), note, details: { Größe: '43', Farbe: extra.farbe || 'Koralle', Rückgabe: '30 Tage' }, ...extra });
const SHOES = [
  shoe('nimbus', 'Gel-Nimbus 26', 'Asics', 'Otto', '#d6001c', '109,95 €', '#ff7a59', '#c2185b', 'Gleiche Dämpfung wie dein alter, fällt normal aus.', { was: '159,90 €' }),
  shoe('ghost', 'Ghost 16', 'Brooks', 'Zalando', '#ff6900', '114,99 €', '#5c6bc0', '#26c6da', 'Etwas fester, gut für lange Läufe.', { farbe: 'Blau' }),
  shoe('clifton', 'Clifton 9', 'Hoka', 'SportScheck', '#0050a0', '119,00 €', '#43a047', '#c0ca33', 'Sehr leicht und weich. Nur noch 2 da.', { farbe: 'Grün', url: 'https://www.sportscheck.com/clifton-9' }),
  shoe('pegasus', 'Pegasus 41', 'Nike', 'Decathlon', '#0082c3', '99,99 €', '#37474f', '#90a4ae', 'Der günstigste, etwas schmaler.', { farbe: 'Grau' }),
];
const ASK_SHOES = u('Such mir Laufschuhe in 43, bis 120 €');
const FOUND = o('Diese vier passen gut. Mein Tipp ist der **Gel-Nimbus 26**, gerade 50 € günstiger. Tipp auf einen für mehr.', { type: 'products', items: SHOES });
const CART = o('Liegt im Warenkorb.', { type: 'cart', items: [
  { name: 'Gel-Nimbus 26', shop: 'Otto', color: '#d6001c', size: 'Gr. 43', amount: 109.95, image: SHOES[0].image },
  { name: 'Laufsocken, 3 Paar', shop: 'Otto', color: '#d6001c', size: 'Gr. 43–46', amount: 14.99, image: art('#ffb74d', '#f06292', 'circle') },
] });
const BUY = u('Kauf Gel-Nimbus 26 bei Otto für 109,95 €');
const ORDER = (status, progress, extra = {}) => o('', { type: 'order', shop: 'Otto', domain: 'otto.de', color: '#d6001c', status, items: 'Gel-Nimbus 26, Größe 43', no: '48213-77', carrier: 'DHL', progress, ...extra });
const COMPARE = o('Den Gel-Nimbus in 43 gibt es in vier Shops. Otto ist mit Versand am günstigsten.', { type: 'grid', columns: ['Shop', 'Preis', 'Versand', 'Kommt'], rows: [['Otto', '109,95 €', 'gratis', 'Do.'], ['Zalando', '114,99 €', 'gratis', 'Mi.'], ['Amazon', '118,40 €', '3,99 €', 'morgen'], ['SportScheck', '124,95 €', 'gratis', 'Fr.']] });

// ---------------------------------------------------------------- travel
const tap = (dep, arr, dur, price, no) => ({ airline: 'Tap Air Portugal', code: 'TAP', color: '#2e7d32', cls: 'Economy', dep, arr, dur, stops: 'Direkt', price, date: 'Fr., 15. Jan.', from: 'MUC · Flughafen München', to: 'LIS · Flughafen Lissabon', plane: 'Airbus A320', no });
const OUT = [tap('12:50', '15:20', '3 h 30 min', '262 €', 'TP 553'), tap('06:05', '08:30', '3 h 25 min', '262 €', 'TP 551'), { ...tap('09:40', '13:05', '4 h 25 min', '231 €', 'LH 1792'), airline: 'Lufthansa', code: 'LH', color: '#05164d', stops: '1 Stopp' },
  { ...tap('07:15', '11:40', '5 h 25 min', '198 €', 'EW 8012'), airline: 'Eurowings', code: 'EW', color: '#a4195e', stops: '1 Stopp' },
  { ...tap('20:05', '22:25', '3 h 20 min', '149 €', 'U2 4721'), airline: 'easyJet', code: 'U2', color: '#ff6600' }];
const BACK = [{ ...tap('12:25', '16:40', '3 h 15 min', '262 €', 'TP 558'), date: 'Fr., 22. Jan.', from: 'LIS · Flughafen Lissabon', to: 'MUC · Flughafen München' }, { ...tap('17:30', '21:45', '3 h 15 min', '262 €', 'TP 560'), date: 'Fr., 22. Jan.', from: 'LIS · Flughafen Lissabon', to: 'MUC · Flughafen München' }];
const flights = extra => ({ type: 'flights', pax: '1 Erwachsener', cls: 'Economy', total: '262 €', legs: [{ route: 'München → Lissabon', date: 'Fr., 15. Jan.', rows: OUT }, { route: 'Lissabon → München', date: 'Fr., 22. Jan.', rows: BACK }], ...extra });
const ASK_FLIGHT = u('Flug nach Lissabon am 15. Januar, zurück am 22.');
const FLIGHT_TEXT = 'Am besten passt **Tap um 12:50**, direkt, hin und zurück **262 €**. Gebucht ist nichts.';
const room = (name, a, b, price, total, rating, area, breakfast, cancel) => ({ name, image: art(a, b, 'room'), price, total, rating, area, breakfast, cancel });
const HOTELS = { type: 'hotels', title: 'Lissabon · 15.–22. Jan. · 1 Erwachsener', nights: '7 Nächte', total: 20, items: [
  room('Casa Alfama', '#3949ab', '#8e24aa', '54 €', '378 €', 4.6, 'Alfama · Altstadt', 'inklusive', 'bis 2 Tage vorher gratis'),
  { ...room('Baixa House', '#6d4c41', '#d7ccc8', '126 €', '882 €', 4.8, 'Baixa · Zentrum', '12 € pro Tag', 'bis 1 Tag vorher gratis'), url: 'https://www.booking.com/hotel/pt/baixa-house.html' },
  room('Hilton Lisbon', '#1e4380', '#90caf9', '189 €', '1.323 €', 4.5, 'Avenida', '18 € pro Tag', 'bis 1 Tag vorher gratis'),
  room('Chiado Loft', '#00838f', '#4dd0e1', '172 €', '1.204 €', 4.7, 'Chiado', 'inklusive', 'nicht möglich'),
  room('Graça Rooms', '#5d4037', '#ffab91', '61 €', '427 €', 4.3, 'Graça', 'nicht dabei', 'bis 3 Tage vorher gratis'),
] };
const ASK_HOTEL = u('Hotel in Lissabon vom 15. bis 22. Januar');

// ---------------------------------------------------------------- everyday
const spot = (name, a, b, open, hours, kind, price, address, rating, table) => ({ name, image: art(a, b, 'bowl'), open, hours, kind, price, address, rating, table });
const PLACES = { type: 'places', items: [
  spot('Antú Alfama', '#8d6e63', '#ffcc80', true, 'Schließt um 23:30', 'Essen & Trinken', '€€', 'Beco de São Miguel', 4.6, true),
  spot('Taberna Sal Grosso', '#5d4037', '#ffab91', true, 'Schließt um 23:00', 'Essen & Trinken', '€€', 'Calçada do Forte 22', 4.8, true),
  spot('Museu do Fado', '#37474f', '#90a4ae', false, 'Öffnet Di. um 10:00', 'Museum', '', 'Largo do Chafariz de Dentro 1', 4.5, false),
] };
const WEATHER = { type: 'weather', city: 'München', icon: 'cloud', temp: 0, cond: 'Bewölkt', feels: -1, hi: 2, lo: -4, wind: '9 km/h', humid: '92 %', at: '22:41',
  hours: [['Jetzt', 'cloud', 0], ['23 Uhr', 'snow', 0], ['00 Uhr', 'cloud', 0], ['01 Uhr', 'cloud', 0], ['02 Uhr', 'cloud', -1], ['03 Uhr', 'cloud', -1], ['04 Uhr', 'cloud', 0], ['05 Uhr', 'cloud', 0]],
  days: [{ day: 'Heute', icon: 'snow', pct: 70, lo: -4, hi: 2 }, { day: 'Mi', icon: 'snow', pct: 94, lo: -1, hi: 3 }, { day: 'Do', icon: 'rain', pct: 98, lo: 3, hi: 6 }, { day: 'Fr', icon: 'rain', pct: 91, lo: 0, hi: 5 }, { day: 'Sa', icon: 'part', pct: 0, lo: -1, hi: 4 }] };
// Dates count from today, so "Morgen" is always tomorrow.
const dayAt = days => { const d = new Date(); return new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate() + days)).toISOString().slice(0, 10); };
const DAY = { type: 'calendar', free: 'Frei ab 15:30', items: [
  { date: dayAt(1), from: '08:00', to: '09:30', title: 'Mathe-Klausur', where: 'Raum 204', color: '#3378ec' },
  { date: dayAt(1), from: '12:15', to: '13:00', title: 'Mittag mit Jonas', where: 'Café Lumen', color: '#43a561' },
  { date: dayAt(1), from: '14:00', to: '15:30', title: 'Fachkonferenz', where: 'Lehrerzimmer', color: '#df6521' },
] };
const DAYS = { type: 'calendar', title: 'Nächste Termine', items: [
  ...DAY.items,
  { date: dayAt(3), title: 'Chorprobe', color: '#ab74e0' },
  { date: dayAt(3), from: '18:30', to: '20:00', title: 'Training', where: 'Halle 2', color: '#43a561' },
  { date: dayAt(8), from: '09:15', title: 'Zahnarzt', color: '#de3a8e' },
  { date: dayAt(9), until: dayAt(12), title: 'Skifahren in Lenggries', color: '#3378ec' },
] };
const ASK_DAY = u('Was steht morgen an?');
const CAL_ASK = approve('kalender', 'Liest deinen Kalender für Mittwoch, 9. Dezember.', 'pending', { label: 'Kalender lesen', alwaysAllow: true });

const TEACH = u('Ich zeig dir, wie man die Stadtwerke-Rechnung holt');
const IMPORT = [u('Übernimm, was ChatGPT über mich weiß'), o('Schick ChatGPT diesen Satz und füg die Antwort hier ein:\n\n```\nSchreib alles auf, was du über mich weißt. Ein Punkt pro Zeile.\n```')];

export const AREAS = [
  {
    id: 'mail', label: 'Mail', intro: 'Eine Mail startet eine Routine. Gesendet wird erst, wenn du auf „Senden“ tippst.',
    flows: [
      {
        id: 'mail-routine', title: 'Mail startet eine Routine', lead: 'Du sagst es einmal. Fehlt das Postfach, fragt der Orbi und zeigt die Plugin-Karte. Danach eine kurze Zeile.',
        states: [
          ['Postfach fehlt', [u('Wenn die Schule schreibt, schreib mir eine Antwort vor'), o('Gern. Dafür brauche ich dein Postfach. Nutzt du Gmail oder Outlook?'), u('Gmail'), connect('gmail')]],
          ['Eingerichtet', [u('Wenn die Schule schreibt, schreib mir eine Antwort vor'), o('Mach ich. Schreibt dir jemand von **@schule.example**, lege ich dir eine Antwort hin. Senden tust du.'), line('clock', 'Routine erstellt', 'Antwort auf Schul-Mails')]],
        ],
      },
      {
        id: 'mail-neu', title: 'Neue Mail', lead: 'Der Orbi sagt, was drinsteht, und legt die vorhandene Senden-Karte mit Anhang hin. Du kannst alles bearbeiten.',
        states: [
          ['Antwort bereit', [o('Neue Mail von **Frau Weber**: Sie fragt, ob du am Donnerstag um 19 Uhr zum Elternabend kommst, und braucht die Rückmeldung. Hier ist eine Antwort:'), draft('draft')]],
          ['Gesendet', [o('Neue Mail von **Frau Weber**: Sie fragt, ob du am Donnerstag um 19 Uhr zum Elternabend kommst. Hier ist eine Antwort:'), draft('sent')]],
        ],
      },
    ],
  },
  {
    id: 'einkaufen', label: 'Einkaufen', intro: 'Der Orbi sucht und vergleicht selbst. Geld fließt nur nach deinem Tipp auf „Erlauben“.',
    flows: [
      {
        id: 'kaufen', title: 'Etwas kaufen', lead: 'Schmale Karten nebeneinander. Tipp öffnet die Produktseite mit „In den Warenkorb“ und „Jetzt kaufen“. Bezahlt wird über die vorhandene Freigabe.',
        states: [
          ['Treffer', [ASK_SHOES, FOUND]],
          ['Produktseite', [ASK_SHOES, { ...FOUND, w: { ...FOUND.w, page: 0 } }]],
          ['Warenkorb', [ASK_SHOES, FOUND, u('Leg den Gel-Nimbus und Socken in den Warenkorb'), CART]],
          ['Adresse fehlt', [ASK_SHOES, FOUND, BUY, vault('Lieferadresse für Otto')]],
          ['Bezahlen', [ASK_SHOES, FOUND, BUY, pay('Kauft den Gel-Nimbus 26 in Gr. 43 bei Otto für 109,95 €.')]],
          ['Bestellt', [BUY, pay('Kauft den Gel-Nimbus 26 in Gr. 43 bei Otto für 109,95 €.', 'allowed'), o('Bestellt. Er kommt am Donnerstag.'), ORDER('Bestellt, wird verpackt', 0.1, { carrier: '' })]],
          ['Nichts gefunden', [ASK_SHOES, o('Unter 120 € habe ich nichts Passendes gefunden. Der Gel-Nimbus 26 kostet gerade 134 €. Soll ich den nehmen?')]],
        ],
      },
      {
        id: 'vergleich', title: 'Preise vergleichen', lead: 'Eine kleine Tabelle, wenn du nach Preisen fragst.',
        states: [['Vergleich', [u('Wo ist der Gel-Nimbus am günstigsten?'), COMPARE]]],
      },
      {
        id: 'paket', title: 'Bestellung und Paket', lead: 'Eine Karte pro Bestellung: Shop, Stand und ein Balken bis zur Haustür.',
        states: [
          ['Unterwegs', [o('Dein Gel-Nimbus ist unterwegs und kommt heute zwischen 14 und 16 Uhr.'), ORDER('Kommt heute, 14–16 Uhr', 0.65)]],
          ['Zugestellt', [o('Das Paket von Otto ist da, beim Nachbarn in Nr. 3.'), ORDER('Zugestellt beim Nachbarn', 1)]],
          ['Problem', [o('Das Paket konnte nicht zugestellt werden. Es liegt ab morgen in der Filiale Torstraße.'), ORDER('Liegt in der Filiale Torstraße', 0.8, { problem: true })]],
          ['Paket aus der Mail', [o('In deiner Mail steht ein Paket von Zalando, es kommt morgen.'), o('', { type: 'parcel', carrier: 'Hermes', number: 'H1002345678901', status: 'Im Paketzentrum', shop: 'Zalando', items: 'Ghost 16, Größe 43', eta: 'Morgen, 10–14 Uhr', progress: 0.45 })]],
        ],
      },
      {
        id: 'selbst-kaufen', title: 'Regelmäßig kaufen', lead: 'Einmal erlauben, mit festem Höchstbetrag. Danach kauft der Orbi selbst und sagt kurz Bescheid.',
        states: [
          ['Fragen', [u('Kauf mir alle drei Wochen Kaffeebohnen, höchstens 15 €'), pay('Kauft alle 3 Wochen Kaffeebohnen, höchstens 15 € pro Kauf.')]],
          ['Gekauft', [o('Kaffeebohnen gekauft für 12,90 €. Sie kommen am Donnerstag.'), line('clock', 'Routine', 'Kaffeebohnen · nächster Kauf am 29. Dez.')]],
        ],
      },
    ],
  },
  {
    id: 'reisen', label: 'Reisen', intro: 'Der Orbi zeigt die besten Optionen. Gebucht wird erst nach deinem Tipp auf „Erlauben“.',
    flows: [
      {
        id: 'flug', title: 'Flug', lead: 'Eine Liste mit Zeiten und Preisen. Aufklappen zeigt Details, dann Rückflug wählen und buchen.',
        states: [
          ['Treffer', [ASK_FLIGHT, o(FLIGHT_TEXT, flights())]],
          ['Details', [ASK_FLIGHT, o(FLIGHT_TEXT, flights({ open: { 0: 0 } }))]],
          ['Rückflug', [ASK_FLIGHT, o(FLIGHT_TEXT, flights({ step: 1 }))]],
          ['Buchen', [ASK_FLIGHT, o(FLIGHT_TEXT, flights({ step: 1 })), u('Buch die beiden Flüge für 262 €'), pay('Bucht Tap TP 553 am 15. Jan. und TP 558 am 22. Jan. für 262 €.')]],
          ['Reisetag', [o('Dein Flug TP 553 ist pünktlich. Boarding 12:20 an Gate K7.')]],
          ['Verspätet', [o('Dein Flug ist 45 Minuten verspätet. Neue Landung: 16:05.')]],
        ],
      },
      {
        id: 'hotel', title: 'Hotel', lead: 'Bilder nebeneinander mit Preis pro Nacht und Sternen. Tipp öffnet die Details.',
        states: [
          ['Treffer', [ASK_HOTEL, o('Günstig und gut bewertet: **Casa Alfama** für 54 € pro Nacht. Am schönsten liegt das Baixa House.', HOTELS)]],
          ['Details', [ASK_HOTEL, o('Günstig und gut bewertet: **Casa Alfama** für 54 € pro Nacht.', { ...HOTELS, page: 0 })]],
          ['Buchen', [ASK_HOTEL, o('Günstig und gut bewertet: **Casa Alfama** für 54 € pro Nacht.', HOTELS), u('Buch das Casa Alfama für 378 €'), pay('Bucht 7 Nächte im Casa Alfama für 378 €.')]],
        ],
      },
      {
        id: 'zug', title: 'Zug', lead: 'Eine Verbindung als Nachricht, dann die Freigabe.',
        states: [['Vorschlag', [u('Zug nach München am Freitagmorgen'), o('ICE um **08:29**, an 12:31, einmal umsteigen in Erfurt, mit Sitzplatz **49,90 €**.'), pay('Bucht den ICE 1003 nach München für 49,90 €.')]]],
      },
    ],
  },
  {
    id: 'alltag', label: 'Alltag', intro: 'Wetter, Orte, Tische und Termine. Der Orbi fragt, bevor er etwas liest oder reserviert.',
    flows: [
      {
        id: 'wetter', title: 'Wetter', lead: 'Jetzt, Stunde für Stunde und die nächsten Tage.',
        states: [['Vorhersage', [u('Wie wird das Wetter?'), o('Heute bleibt es bewölkt, heute Nacht kann es schneien. Ab Donnerstag regnet es.', WEATHER)]]],
      },
      {
        id: 'orte', title: 'Orte', lead: 'Eine Liste mit Foto, ob offen, und Adresse. Tipp öffnet die Details mit Route und Tisch.',
        states: [
          ['Liste', [u('Gute Restaurants in der Alfama?'), o('Die **Taberna Sal Grosso** ist klein und gemütlich, abends meist voll.', PLACES)]],
          ['Details', [u('Gute Restaurants in der Alfama?'), o('Die **Taberna Sal Grosso** ist klein und gemütlich.', { ...PLACES, page: 1 })]],
        ],
      },
      {
        id: 'tisch', title: 'Tisch reservieren', lead: 'Ort, Personen und Zeit stehen fest. Reserviert wird erst nach deinem Tipp.',
        states: [
          ['Fragen', [u('Reservier uns morgen um 19 Uhr einen Tisch in der Taberna Sal Grosso'), o('Soll ich so reservieren?', { type: 'table', place: 'Taberna Sal Grosso', people: 2, when: 'Mi., 9. Dez. · 19:00', hint: 'z. B. Fensterplatz' })]],
          ['Reserviert', [u('Reservier uns morgen um 19 Uhr einen Tisch in der Taberna Sal Grosso'), o('Reserviert für 2 Personen, morgen um 19:00.'), line('calendar', 'Im Kalender', 'Taberna Sal Grosso · Mi. 19:00')]],
        ],
      },
      {
        id: 'kalender', title: 'Termine', lead: 'Beim ersten Mal fragt der Orbi mit der vorhandenen Freigabe, dann zeigt er den Tag.',
        states: [
          ['Fragen', [ASK_DAY, CAL_ASK]],
          ['Termine', [ASK_DAY, o('Morgen hast du drei Termine. Ab 15:30 bist du frei.', DAY)]],
          ['Mehrere Tage', [u('Was steht in den nächsten zwei Wochen an?'), o('Morgen ist am meisten los, danach wird es ruhiger.', DAYS)]],
          ['Nicht erlaubt', [ASK_DAY, { ...CAL_ASK, card: { ...CAL_ASK.card, status: 'denied' } }, o('Ohne Zugriff auf den Kalender kann ich nicht nachsehen. Du kannst es jederzeit erlauben.')]],
        ],
      },
    ],
  },
  {
    id: 'lernen', label: 'Lernen', intro: 'Einmal zeigen, einmal erlauben, danach kann es der Orbi.',
    flows: [
      {
        id: 'vormachen', title: 'Aufgabe vormachen', lead: 'Die vorhandene Karte „Du bist dran“ öffnet den Live-Bildschirm. Du zeigst es einmal.',
        states: [
          ['Zeigen', [TEACH, screen('Zeig mir die Aufgabe einmal. Tipp auf „Fertig“, wenn du durch bist.')]],
          ['Gelernt', [TEACH, o('Gelernt. Ab jetzt reicht: „Hol die Stadtwerke-Rechnung.“'), line('spark', 'Fähigkeit gelernt', 'Stadtwerke-Rechnung holen')]],
        ],
      },
      {
        id: 'onepassword', title: 'Login aus 1Password', lead: 'Der Orbi fragt, dann die Plugin-Karte. Bei jedem Login die vorhandene Freigabe.',
        states: [
          ['Verbinden', [u('Bestell bei Otto'), o('Für Otto brauche ich deinen Login. Soll ich ihn aus 1Password nehmen?'), u('Ja'), connect('1password')]],
          ['Login nutzen', [u('Bestell bei Otto'), approve('geheimnis', 'Meldet sich bei otto.de mit deinem Login aus 1Password an.', 'pending', { alwaysAllow: false })]],
        ],
      },
      {
        id: 'gedaechtnis', title: 'Gedächtnis übernehmen', lead: 'Nur Nachrichten: ein Satz zum Kopieren, dann merkt sich der Orbi das Neue.',
        states: [
          ['Start', IMPORT],
          ['Übernommen', [...IMPORT, u('- Lehrer in Berlin\n- Trinkt Kaffee schwarz\n- Fliegt lieber früh\n- Plant im Januar Lissabon'), o('Gemerkt: 3 neue Dinge. Dass du Lehrer in Berlin bist, wusste ich schon.'), line('bookmark', 'Gedächtnis', '3 neue Einträge')]],
        ],
      },
    ],
  },
];
