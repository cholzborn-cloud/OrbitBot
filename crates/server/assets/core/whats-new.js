// The version of OrbitBot and what is new in it, in a few plain sentences: Settings > General and the menu at the foot of
// the sidebar. A release changes RELEASE together with Cargo.toml (tests/web/unit/whats-new.test.js); the full list is
// docs/CHANGELOG.md.
import { esc, modal } from './ui.js';
import { lang, t } from './i18n.js';
import { svg } from './icons.js';

export const RELEASE = {
  version: '0.5.12', date: '2026-12-23',
  notes: [
    [t('Direkt auf deinem Mac', 'Directly on your Mac'), t('OrbitBot läuft jetzt auch ohne Server und ohne 30 GB Speicher. Jeder Orbi bleibt in seinem eigenen Bereich.', 'OrbitBot now also runs without a server and without 30 GB of storage. Each Orbi stays in its own area.')],
    [t('Claude: Konto oder API-Schlüssel', 'Claude: account or API key'), t('Beide Wege stehen gleich nebeneinander. Mit dem Konto kümmert sich Claude Code selbst um die Anmeldung.', 'Both ways are side by side. With the account, Claude Code looks after the login itself.')],
    [t('Orbis bleiben in ihrem Computer', 'Orbis stay in their computer'), t('MCP-Server, die einen Befehl auf dem Server starten, richtest nur noch du ein.', 'Only you add MCP servers that start a command on the server.')],
    [t('Karten ohne Prüfziffer', 'Cards without the security code'), t('Die Prüfziffer gibst du bei jeder Zahlung neu ein. Gespeichert wird sie nicht.', 'You type in the security code at every payment. It is not saved.')],
    [t('Einrichten bleibt nicht mehr stehen', 'The setup no longer gets stuck'), t('Voller Speicher, belegter Port oder ein Neustart: OrbitBot sagt, was los ist, oder macht weiter.', 'Full storage, a port in use or a restart: OrbitBot says what is wrong or goes on.')],
  ],
};
/** "22. Dezember 2026" */
export const releaseDate = () => new Date(`${RELEASE.date}T12:00:00`).toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { day: 'numeric', month: 'long', year: 'numeric' });

export function openWhatsNew() {
  return modal({
    title: t(`Neu in OrbitBot ${RELEASE.version}`, `New in OrbitBot ${RELEASE.version}`), className: 'medium wn',
    body: `<ul class="wn-list">${RELEASE.notes.map(([title, text]) => `<li>${svg('check', 14)}<span><b>${esc(title)}</b><small>${esc(text)}</small></span></li>`).join('')}</ul>`,
  });
}
