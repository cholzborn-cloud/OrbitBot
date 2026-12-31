import { beforeAll, describe, expect, it } from 'vitest';

// apps/macos/ui/i18n.js is a classic script that sets window.i18n; importing it runs it once.
beforeAll(async () => { await import('../../../apps/macos/ui/i18n.js'); });

describe('Mac setup: local errors (i18n.localError)', () => {
  const notResponding = () => window.i18n.t('Der lokale Bereich antwortet nicht. Versuche es erneut.', 'The local environment is not responding. Try again.');

  it('keeps what the person can do on the Mac instead of "not responding"', () => {
    const { localError, t } = window.i18n;
    const cases = [
      ['Das Server-Paket fehlt in dieser App. Lade die App neu herunter.', t('Lade die App neu herunter', 'Download the app again')],
      ['Der lokale Serverordner darf keine Verknüpfung sein.', t('Verknüpfung', 'symbolic link')],
      ['Eine Server-Aktion läuft bereits.', t('Warte kurz', 'Wait a moment')],
    ];
    for (const [message, hint] of cases) {
      const shown = localError(message);
      expect(shown).not.toBe(notResponding());
      expect(shown).toContain(hint);
      // The Mac wording never sends people looking for a server.
      expect(shown).not.toMatch(/Server/);
    }
  });

  it('names the reason of a stopped installation', () => {
    const { localError, native, t } = window.i18n;
    const space = 'Die Installation ist abgebrochen. Auf dem Server sind nur 8 GB frei. OrbitBot braucht 10 GB.';
    expect(localError(space)).toBe(t('OrbitBots Computer auf deinem Mac hat nur noch 8 GB frei. Er braucht 10 GB.', 'OrbitBot’s computer on your Mac has only 8 GB left. It needs 10 GB.'));
    expect(native(space)).toBe(t(space, 'The installation was stopped. The server has only 8 GB of free disk space. OrbitBot needs 10 GB.'));
    const update = 'Die Installation ist abgebrochen. Auf dem Server sind nur 40 MB frei. OrbitBot braucht 500 MB.';
    expect(localError(update)).toBe(t('OrbitBots Computer auf deinem Mac hat nur noch 40 MB frei. Er braucht 500 MB.', 'OrbitBot’s computer on your Mac has only 40 MB left. It needs 500 MB.'));
    expect(native(update)).toBe(t(update, 'The installation was stopped. The server has only 40 MB of free disk space. OrbitBot needs 500 MB.'));
    const upload = 'Auf dem Server ist kein Speicherplatz mehr frei. Lösche dort, was du nicht brauchst, und versuche es noch einmal.'; // provision.rs
    expect(localError(upload)).toBe(t('OrbitBots Computer auf deinem Mac hat keinen Speicherplatz mehr frei.', 'OrbitBot’s computer on your Mac has no free space left.'));
    expect(native(upload)).toBe(t(upload, 'The server has no free disk space left. Delete what you do not need there, then try again.'));
    const account = 'Die Installation ist abgebrochen. OrbitBot läuft auf diesem Server mit dem Konto „anna“. Installiere es mit demselben Konto.';
    expect(native(account)).toBe(t(account, 'The installation was stopped. OrbitBot runs with the account “anna” on this server. Install it with the same account.'));
    expect(localError('Die Installation ist abgebrochen. OrbitBot antwortet nach dem Start nicht (ERROR db: kaputt).')).toContain('ERROR db: kaputt');
    const back = 'Die Installation ist abgebrochen. Die neue Version antwortet nach dem Start nicht (ERROR db: kaputt). Die bisherige Version läuft wieder, mit deinen Daten.';
    expect(localError(back)).toBe(t(back, 'The installation was stopped. The new version does not answer after the start (ERROR db: kaputt). The version before runs again, with your data.'));
    const copy = 'Die Installation ist abgebrochen. Das Update ließ sich nicht vorbereiten. Prüfe den freien Speicher auf dem Server. Es bleibt bei der bisherigen Version.';
    expect(native(copy)).toBe(t(copy, 'The installation was stopped. The update could not be prepared. Check the free storage of the server. The version before stays.'));
    const second = 'Die Installation ist abgebrochen. Auf dem Server läuft schon eine Installation. Warte ein paar Minuten und versuche es noch einmal.';
    expect(native(second)).toBe(t(second, 'The installation was stopped. An installation is already running on the server. Wait a few minutes and try again.'));
    const busy = 'Auf dem Server läuft schon eine Installation. Warte ein paar Minuten und versuche es noch einmal.'; // provision.rs
    expect(localError(busy)).toBe(t(busy, 'An installation is already running on the server. Wait a few minutes and try again.'));
  });

  it('names too little memory and an old macOS', () => {
    const { localError, native, t } = window.i18n;
    const memory = 'Die Installation ist abgebrochen. Der Server hat nur 960 MB Arbeitsspeicher. OrbitBot braucht mindestens 2 GB, besser 4 GB.';
    expect(native(memory)).toBe(t(memory, 'The installation was stopped. The server has only 960 MB of memory. OrbitBot needs at least 2 GB, better 4 GB.'));
    const old = 'Der eigene Computer für deine Orbis startet auf macOS 15 nicht. Er ist für macOS 26 oder neuer gebaut. Aktualisiere deinen Mac oder nimm „Direkt auf diesem Mac“.'; // lima.rs
    expect(localError(old)).toBe(t(old, 'The computer for your Orbis does not start on macOS 15. It is built for macOS 26 or newer. Update your Mac or choose “Directly on this Mac”.'));
  });

  it('still says "not responding" for connection failures and keeps Mac requirements', () => {
    const { localError, t } = window.i18n;
    expect(localError('Der Server antwortet nicht auf dem angegebenen Port')).toBe(notResponding());
    expect(localError('SSH-Verbindung fehlgeschlagen: timed out')).toBe(notResponding());
    expect(localError('Für den lokalen Server brauchst du 8 GB Arbeitsspeicher.')).toBe(t('Dein Mac braucht mindestens 8 GB Arbeitsspeicher.', 'Your Mac needs at least 8 GB of memory.'));
  });

  it('straight on the Mac: shows what the app says, in the language of the page', () => {
    const { localError, t } = window.i18n;
    const cases = [ // apps/macos/src/host.rs
      ['Dafür müssen auf deinem Mac 3 GB frei sein.', t('3 GB frei', '3 GB of free')],
      ['Dafür brauchst du einen Mac mit Apple-Chip.', t('Apple-Chip', 'Apple silicon')],
      ['Ein Teil von OrbitBot fehlt in dieser App. Lade die App neu herunter.', t('Lade die App neu herunter', 'Download the app again')],
      ['Auf deinem Mac ist kein Anschluss für OrbitBot frei.', t('kein Anschluss', 'No port')],
      ['OrbitBot konnte auf diesem Mac nicht starten.', t('starte deinen Mac neu', 'restart your Mac')],
      ['OrbitBot konnte auf diesem Mac nicht starten (Server: bind in use).', 'bind in use'],
      ['Eine Server-Aktion läuft bereits.', t('Warte kurz', 'Wait a moment')],
    ];
    for (const [message, hint] of cases) expect(localError(message, 'native')).toContain(hint);
  });
});
