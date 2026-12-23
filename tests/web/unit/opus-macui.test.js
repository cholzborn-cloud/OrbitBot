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
    expect(localError('Die Installation ist abgebrochen. OrbitBot antwortet nach dem Start nicht (ERROR db: kaputt).')).toContain('ERROR db: kaputt');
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
