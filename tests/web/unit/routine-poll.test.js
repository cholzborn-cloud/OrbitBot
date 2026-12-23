// "Jetzt prüfen" of a mail routine (core/mail-poll.js): each answer of POST /api/routines/:id/mail-poll gets its own sentence (Nutzertest step 8, bundle "routinen-felder").
import { describe, expect, it } from 'vitest';
import { pollText } from '../../../crates/server/assets/core/mail-poll.js';

describe('pollText', () => {
  it('names each mailbox error on its own', () => {
    expect(pollText({ status: 'error_auth' })).toBe('Das Postfach ist nicht mehr verbunden. Verbinde es in den Einstellungen neu.');
    expect(pollText({ status: 'error_quota' })).toBe('Das Mail-Limit ist voll. Die Routine prüft später wieder.');
    expect(pollText({ status: 'error_upstream' })).toBe('Das Postfach antwortet gerade nicht. Die Routine prüft später wieder.');
    expect(pollText({ status: 'error' })).toBe('Das Postfach antwortet gerade nicht. Die Routine prüft später wieder.');
  });
  it('says when the routine is paused or found nothing new', () => {
    expect(pollText({ status: 'paused', seen: 3 })).toBe('Die Routine ist pausiert.');
    expect(pollText({ seen: 0 })).toBe('Geprüft: keine neue Mail');
    expect(pollText()).toBe('Geprüft: keine neue Mail');
  });
  it('says why mails started nothing, with counts only for more than one mail', () => {
    expect(pollText({ seen: 1, started: 0, skipped: { loop: 1 } })).toBe('Geprüft: 1 neue Mail, übersprungen: von deiner eigenen Adresse');
    expect(pollText({ seen: 3, started: 0, skipped: { loop: 1, auto: 2 } })).toBe('Geprüft: 3 neue Mails, übersprungen: von deiner eigenen Adresse (1), automatische Mail (2)');
    expect(pollText({ seen: 2, started: 1, skipped: { filtered: 1 } })).toBe('Geprüft: 2 neue Mails, Routine läuft · übersprungen: passt nicht zu Absender oder Betreff (1)');
    expect(pollText({ seen: 1, started: 1 })).toBe('Geprüft: 1 neue Mail, Routine läuft');
  });
});
