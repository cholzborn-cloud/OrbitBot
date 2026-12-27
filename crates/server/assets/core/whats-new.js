// The version of OrbitBot and what is new in it, in a few plain sentences: Settings > General and the menu at the foot of
// the sidebar. A release changes RELEASE together with Cargo.toml (tests/web/unit/whats-new.test.js); the full list is
// docs/CHANGELOG.md. The window shows one page per note, one note per line: [t(title), t(text), 'picture']. The text may
// be empty. The third element draws the top of the page: one of the pictures below ('categories', 'voice', 'macapps',
// 'message') or a name from core/icons.js; without it the person's main Orbi stands there.
// share/release/update-json.py leaves it out of update.json.
import { hasNative, nativeInvoke } from './app.js';
import { closeButton, esc, modal, reducedMotion } from './ui.js';
import { lang, t } from './i18n.js';
import { mountAll, orb } from './orbi.js';
import { I, svg } from './icons.js';

export const RELEASE = {
  version: '0.5.14', date: '2026-12-27',
  notes: [
    [t('Ruhigere Oberfläche', 'A calmer look'), t('Auswahlen stehen ohne Kasten da, die Einstellungen haben kleine Listen, der Chat ist breiter und die Seitenleiste heller.', 'Choices stand without a box, the settings use small lists, the chat is wider and the sidebar brighter.'), 'palette'],
    [t('Weniger Knöpfe', 'Fewer buttons'), t('Routinen legst du einfach im Chat an. Rechts steht jetzt, wofür dein Orbi da ist. Was er ohne Frage darf, stellst du in den Einstellungen unter Freigaben ein.', 'You create routines simply in the chat. The right side now says what your Orbi is for. What it may do without asking is in the settings under Approvals.'), 'sliders'],
    [t('Updates mit einem Klick', 'Updates with one click'), t('OrbitBot findet neue Versionen selbst und lädt sie. Ein Klick auf den blauen Knopf unten links bringt App und Server auf den neuen Stand.', 'OrbitBot finds and loads new versions by itself. One click on the blue button at the bottom left updates the app and the server.'), 'cloudDownload'],
    [t('Direkt auf deinem Mac', 'Directly on your Mac'), t('OrbitBot läuft auch ohne Server und ohne 30 GB Speicher. Jeder Orbi bleibt in seinem eigenen Bereich.', 'OrbitBot also runs without a server and without 30 GB of storage. Each Orbi stays in its own area.'), 'screen'],
    [t('Routinen nur, wenn es etwas Neues gibt', 'Routines only when there is news'), t('Sag „nur wenn sich etwas ändert“, dann bleibt der Chat sonst still. Dein Orbi kann auch erst kurz nachsehen, ob es etwas gibt.', 'Say “only when something changes” and the chat stays quiet otherwise. Your Orbi can also take a quick look first.'), 'bell'],
    [t('Nachhaken statt Check-ins', 'Follow-ups instead of check-ins'), t('Statt alle zwei Stunden meldet sich dein Haupt-Orbi nur, wenn etwas offen ist oder bald ansteht. Höchstens viermal am Tag, nie nachts.', 'Instead of every two hours, your main Orbi writes only when something is open or coming up. Four times a day at most, never at night.'), 'clock'],
    [t('Routinen mit Helfern', 'Routines with helpers'), t('Eine Routine kann ein eigenes KI-Modell nutzen und ihr Ergebnis an andere Orbis weitergeben.', 'A routine can use its own AI model and hand its result on to other Orbis.'), 'users'],
    [t('Gedächtnis wird aufgeräumt', 'A tidier memory'), t('Nachts geht vorsichtig weg, was direkt doppelt dasteht oder im Arbeitslog erledigt ist. 30 Tage lang holst du es unter „Aussortiert“ zurück.', 'At night, lines doubled in a row and finished work-log steps are carefully removed. For 30 days you can bring them back under “Removed”.'), 'book'],
  ],
};
/** "22. Dezember 2026" */
export const releaseDate = () => new Date(`${RELEASE.date}T12:00:00`).toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { day: 'numeric', month: 'long', year: 'numeric' });

// The person's main Orbi, as the sidebar draws it (sidebar.js hands it over).
let drawMain = size => orb('rundi', size);
export const setMainFigure = draw => { drawMain = draw; };
export const mainFigure = size => drawMain(size) || orb('rundi', size);

const row = (name, size, label, preview) => `<div class="wn-pic-row">${orb(name, size)}<span><b>${esc(label)}</b><small>${esc(preview)}</small></span></div>`;
const PICTURES = {
  categories: () => `<div class="wn-pic-list"><p>${svg('chevd', 12)}${esc(t('Arbeit', 'Work'))}</p>
    ${row('nova', 36, 'Taro', t('Die Rechnung liegt im Ordner.', 'The invoice is in the folder.'))}
    ${row('kirby', 36, 'Fina', t('Der Entwurf ist fertig.', 'The draft is ready.'))}
    <p>${svg('chevr', 12)}${esc(t('Schule', 'School'))}<i>2</i></p></div>`,
  voice: () => `<div class="wn-pic-voice"><span class="wn-mic">${svg('mic', 34)}</span><span class="wn-wave">${'<i></i>'.repeat(14)}</span></div>
    <p class="wn-heard">${esc(t('Ich komme am Dienstag', 'I will be there on Tuesday'))}</p>`,
  // The real icons come from the Mac app; a browser shows the names only.
  macapps: () => `<ul class="wn-pic-apps">${[['calendar', t('Kalender', 'Calendar')], ['notes', t('Notizen', 'Notes')], ['mail', 'Mail'], ['reminders', t('Erinnerungen', 'Reminders')]]
    .map(([id, name]) => `<li data-app="${id}"><span class="wn-app-icon" aria-hidden="true">${esc(name.charAt(0))}</span>${esc(name)}</li>`).join('')}</ul>`,
  message: () => `<div class="wn-pic-say">${mainFigure(64)}<p>${esc(t('In 30 Minuten ist Mathe. Deine Blätter liegen bereit.', 'Maths starts in 30 minutes. Your sheets are ready.'))}</p></div>`,
};
const picture = key => (Object.hasOwn(PICTURES, key ?? '') ? PICTURES[key]() : Object.hasOwn(I, key ?? '') ? `<span class="wn-pic-icon" data-sign="${key}">${svg(key, 72)}</span>` : mainFigure(112));

async function realAppIcons(layer) {
  if (!hasNative() || !layer.querySelector('.wn-pic-apps')) return;
  let rows = [];
  try { rows = await nativeInvoke('mac_apps'); } catch { return; } // an older app does not know the command
  for (const app of Array.isArray(rows) ? rows : []) {
    const tile = [...layer.querySelectorAll('.wn-pic-apps li')].find(item => item.dataset.app === app.id);
    if (!tile || !/^data:image\//.test(app.icon || '')) continue;
    const image = document.createElement('img');
    image.src = app.icon;
    image.alt = '';
    tile.querySelector('.wn-app-icon').replaceWith(image);
  }
}

/** What is new, one page per note. `release` is this version's, or what an update says about itself. */
export function openWhatsNew(release = RELEASE) {
  const { version, notes } = release;
  const last = notes.length - 1, done = release === RELEASE ? t('Los geht’s', 'Let’s go') : t('Schließen', 'Close');
  const pageName = i => t(`Seite ${i + 1} von ${notes.length}`, `Page ${i + 1} of ${notes.length}`);
  let at = 0, show = () => {};
  const ctl = modal({
    title: t(`Neu in OrbitBot ${version}`, `New in OrbitBot ${version}`), className: 'wide wn wn-pages',
    body: `${closeButton({ className: 'wn-x', attrs: 'data-close' })}
      <div class="wn-stage" aria-hidden="true"><div class="wn-track">${notes.map(([, , key]) => `<div class="wn-pane">${picture(key)}</div>`).join('')}</div></div>
      <div class="wn-words" aria-live="polite"><p class="wn-kicker">${esc(t(`Neu in ${version}`, `New in ${version}`))}</p>
        <div class="wn-track">${notes.map(([title, text]) => `<div class="wn-pane"><h3>${esc(title)}</h3>${text ? `<p>${esc(text)}</p>` : ''}</div>`).join('')}</div></div>
      <div class="wn-foot">${last > 0 ? `<div class="wn-dots">${notes.map((_, i) => `<button type="button" data-page="${i}" aria-label="${esc(pageName(i))}"><i></i></button>`).join('')}</div>` : '<span></span>'}
        <button type="button" class="btn primary large wn-next"></button></div>`,
    start: '.wn-next',
    onOpen: layer => {
      layer.querySelector('.dialog-header > .x').remove(); // its own X stands on the picture; Escape and outside still close
      mountAll(layer);
      const words = layer.querySelectorAll('.wn-words .wn-pane'), tracks = layer.querySelectorAll('.wn-track'), next = layer.querySelector('.wn-next');
      show = to => {
        at = Math.max(0, Math.min(last, to));
        tracks.forEach(track => { track.style.translate = `${-100 * at}% 0`; });
        words.forEach((pane, i) => { pane.inert = i !== at; pane.classList.toggle('on', i === at); });
        layer.querySelectorAll('.wn-dots button').forEach((dot, i) => { if (i === at) dot.setAttribute('aria-current', 'step'); else dot.removeAttribute('aria-current'); });
        layer.querySelectorAll('.wn-stage .wn-pane').forEach((pane, i) => pane.classList.toggle('on', i === at));
        next.textContent = at === last ? done : t('Weiter', 'Next');
      };
      layer.addEventListener('click', event => {
        const dot = event.target.closest('[data-page]');
        if (dot) show(+dot.dataset.page);
        else if (event.target.closest('.wn-next')) { if (at === last) ctl.close(); else show(at + 1); }
      });
      layer.addEventListener('keydown', event => {
        const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
        if (!step || event.altKey || event.metaKey || event.ctrlKey) return;
        event.preventDefault();
        show(at + step);
      });
      show(0);
      if (!reducedMotion()) layer.querySelector('.wn-stage .wn-pane.on')?.animate({ opacity: [0, 1], scale: [.96, 1] }, { duration: 320, easing: 'ease-out' });
      realAppIcons(layer);
    },
  });
  return ctl.closed;
}
