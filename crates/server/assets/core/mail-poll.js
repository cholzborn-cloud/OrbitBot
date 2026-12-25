// The sentence for one "Jetzt prüfen" of a mail routine (routines.js). No DOM, no state.
import { lang, t } from './i18n.js';

/** Why new mails started nothing (`skipped` of POST …/mail-poll, docs/api.md). */
const SKIP_REASONS = {
  loop: ['von deiner eigenen Adresse', 'from your own address'],
  auto: ['automatische Mail', 'automatic mail'],
  filtered: ['passt nicht zu Absender oder Betreff', "doesn't match sender or subject"],
  dropped_cap: ['zu viele Mails auf einmal', 'too many mails at once'],
  dropped_backlog: ['aus der Zeit ohne Verbindung', 'from while the mailbox was offline'],
};
/** The text for a POST …/mail-poll answer: "Geprüft: keine neue Mail", "Geprüft: 1 neue Mail, übersprungen: von deiner eigenen Adresse" …
 *  An error says what it is on its own: a repeated error posts nothing new in the chat. */
export function pollText({ seen = 0, started = 0, skipped = {}, status = '' } = {}) {
  if (status === 'error_auth') return t('Das Postfach ist nicht mehr verbunden. Verbinde es in den Einstellungen neu.', 'The mailbox is no longer connected. Connect it again in Settings.');
  if (status === 'error_quota') return t('Das Mail-Limit ist voll. Die Routine prüft später wieder.', 'The mail limit is used up. The routine checks again later.');
  if (status.startsWith('error')) return t('Das Postfach antwortet gerade nicht. Die Routine prüft später wieder.', 'The mailbox is not answering right now. The routine checks again later.');
  if (status === 'paused') return t('Die Routine ist pausiert.', 'The routine is paused.');
  if (!seen) return t('Geprüft: keine neue Mail', 'Checked: no new email');
  const mails = n => (n === 1 ? t('1 neue Mail', '1 new email') : t(`${n} neue Mails`, `${n} new emails`));
  const why = Object.entries(skipped).map(([word, n]) => `${SKIP_REASONS[word]?.[lang === 'en' ? 1 : 0] || word}${seen > 1 ? ` (${n})` : ''}`).join(', ');
  if (!started) return t(`Geprüft: ${mails(seen)}, übersprungen: ${why}`, `Checked: ${mails(seen)}, skipped: ${why}`);
  return why ? t(`Geprüft: ${mails(seen)}, Routine läuft · übersprungen: ${why}`, `Checked: ${mails(seen)}, routine running · skipped: ${why}`) : t(`Geprüft: ${mails(seen)}, Routine läuft`, `Checked: ${mails(seen)}, routine running`);
}
