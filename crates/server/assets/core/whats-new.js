// The version of OrbitBot and what is new in it, in a few plain sentences: Settings > General and the menu at the foot of
// the sidebar. A release changes RELEASE together with Cargo.toml (tests/web/unit/whats-new.test.js); the full list is
// docs/CHANGELOG.md.
import { esc, modal } from './ui.js';
import { lang, t } from './i18n.js';
import { svg } from './icons.js';

export const RELEASE = {
  version: '0.5.14', date: '2026-12-27',
  notes: [
    [t('Ruhigere Oberfläche', 'A calmer look'), t('Auswahlen stehen ohne Kasten da, die Einstellungen haben kleine Listen, der Chat ist breiter und die Seitenleiste heller.', 'Choices stand without a box, the settings use small lists, the chat is wider and the sidebar brighter.')],
    [t('Weniger Knöpfe', 'Fewer buttons'), t('Routinen legst du einfach im Chat an. Rechts steht jetzt, wofür dein Orbi da ist. Was er ohne Frage darf, stellst du in den Einstellungen unter Freigaben ein.', 'You create routines simply in the chat. The right side now says what your Orbi is for. What it may do without asking is in the settings under Approvals.')],
    [t('Updates mit einem Klick', 'Updates with one click'), t('OrbitBot findet neue Versionen selbst und lädt sie. Ein Klick auf den blauen Knopf unten links bringt App und Server auf den neuen Stand.', 'OrbitBot finds and loads new versions by itself. One click on the blue button at the bottom left updates the app and the server.')],
    [t('Direkt auf deinem Mac', 'Directly on your Mac'), t('OrbitBot läuft auch ohne Server und ohne 30 GB Speicher. Jeder Orbi bleibt in seinem eigenen Bereich.', 'OrbitBot also runs without a server and without 30 GB of storage. Each Orbi stays in its own area.')],
    [t('Routinen nur, wenn es etwas Neues gibt', 'Routines only when there is news'), t('Sag „nur wenn sich etwas ändert“, dann bleibt der Chat sonst still. Dein Orbi kann auch erst kurz nachsehen, ob es etwas gibt.', 'Say “only when something changes” and the chat stays quiet otherwise. Your Orbi can also take a quick look first.')],
    [t('Nachhaken statt Check-ins', 'Follow-ups instead of check-ins'), t('Statt alle zwei Stunden meldet sich dein Haupt-Orbi nur, wenn etwas offen ist oder bald ansteht. Höchstens viermal am Tag, nie nachts.', 'Instead of every two hours, your main Orbi writes only when something is open or coming up. Four times a day at most, never at night.')],
    [t('Routinen mit Helfern', 'Routines with helpers'), t('Eine Routine kann ein eigenes KI-Modell nutzen und ihr Ergebnis an andere Orbis weitergeben.', 'A routine can use its own AI model and hand its result on to other Orbis.')],
    [t('Gedächtnis wird aufgeräumt', 'A tidier memory'), t('Nachts geht vorsichtig weg, was direkt doppelt dasteht oder im Arbeitslog erledigt ist. 30 Tage lang holst du es unter „Aussortiert“ zurück.', 'At night, lines doubled in a row and finished work-log steps are carefully removed. For 30 days you can bring them back under “Removed”.')],
  ],
};
/** "22. Dezember 2026" */
export const releaseDate = () => new Date(`${RELEASE.date}T12:00:00`).toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { day: 'numeric', month: 'long', year: 'numeric' });

export const notesList = notes => `<ul class="wn-list">${notes.map(([title, text]) => `<li>${svg('check', 14)}<span><b>${esc(title)}</b><small>${esc(text)}</small></span></li>`).join('')}</ul>`;

export function openWhatsNew() {
  return modal({
    title: t(`Neu in OrbitBot ${RELEASE.version}`, `New in OrbitBot ${RELEASE.version}`), className: 'medium wn',
    body: notesList(RELEASE.notes),
  });
}
