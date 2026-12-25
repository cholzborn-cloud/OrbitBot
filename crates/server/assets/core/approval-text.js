// What an approval card says in plain words, read from the parts the server itself found in the command
// (crates/approvals, "Teilaktionen"): never from the Orbi's own words. A deletion names the files; when
// something in the command cannot be named for sure, the card keeps the server's checked line.
import { serverText, t, valueMarks } from './i18n.js';

const HEADING = 'Teilaktionen:\n', DELETE = 'Endgültig löschen', SAID = /^Löscht endgültig: /;
/** The headings of that list (`label_de` in crates/approvals) in English. */
const HEADINGS = {
  'Geld ausgeben': 'Spend money', 'Veröffentlichen': 'Publish', 'Nachricht in deinem Namen': 'Message in your name', 'Endgültig löschen': 'Delete for good', 'Zugangsdaten': 'Login details',
  'Systemeingriff': 'System change', 'Dauerhafte Änderung': 'Permanent change', 'Kalender lesen': 'Read calendar', 'Private Daten lesen': 'Read private data',
};
/** The kind of an approval (`card.label`, always German from the server) in the app's language. */
export const approvalLabel = label => (label ? t(label, HEADINGS[label] || label) : '');
/** The lines the server writes for a message or a payment through a connected service (connector.rs), in its order; the draft comes last. */
const FIELDS = [['Empfänger', 'To'], ['CC', 'CC'], ['BCC', 'BCC'], ['Betreff', 'Subject'], ['Entwurf', 'Draft'], ['Betrag', 'Amount'], ['Währung', 'Currency']];
const NOT_FOUND = /^(Entwurf|Betrag) konnte nicht automatisch erkannt werden\.$/;
const GRANT_NOTE = 'Gilt für jeden Kauf in diesem Shop bis zum Limit, nicht nur für den genannten Artikel. Du kannst jederzeit in der Routine-Liste widerrufen.';
const quote = name => t(`„${name}“`, `“${name}”`);
const clip = name => (name.length > 48 ? `${name.slice(0, 26)}…${name.slice(-20)}` : name);

/** The detail of an approval → { base, parts: [{ label, targets }] }, or null when it has no list of parts. */
export function partsOf(detail) {
  const text = String(detail || ''), at = text.lastIndexOf(HEADING); // the server puts its own list last
  if (at < 0 || (at > 0 && text[at - 1] !== '\n')) return null;
  const parts = [];
  for (const line of text.slice(at + HEADING.length).split('\n').filter(Boolean)) {
    const cut = line.indexOf(': ');
    let groups = null;
    try { groups = JSON.parse(line.slice(cut + 2)); } catch { return null; }
    if (cut < 0 || !Array.isArray(groups) || !groups.every(group => Array.isArray(group) && (!group.length || typeof group[0] === 'string'))) return null;
    // An empty group is a target nothing can name.
    parts.push({ label: line.slice(0, cut), targets: groups.filter(group => group.length).map(group => group[0]) });
  }
  return parts.length ? { base: text.slice(0, at).trim(), parts } : null;
}

/** The first line of a detail that leaves out the middle of a long command (`shown_whole` in crates/approvals), or ''. */
const CUT = /^\[Gekürzt: In der Mitte fehlen (\d+) Zeichen\](?=\n)/;
export function cutNote(detail) {
  const left = CUT.exec(String(detail || ''))?.[1];
  return left ? t(`Gekürzt: In der Mitte fehlen ${left} Zeichen`, `Shortened: ${left} characters are missing in the middle`) : '';
}

/** The lines about a file that goes out (`show_files` in crates/approvals): its content is set in below them, so no file can write one itself. */
const FILE = /^Inhalt aus (?:Datei (.+?)|einer Datei)(?:(:)|, (hier nicht gezeigt)| \(gekürzt: In der Mitte fehlen (\d+) Zeichen\)(:))$/;
function fileLine(line) {
  const found = FILE.exec(line);
  if (!found) return null;
  const [, name, , missing, cut] = found, of = name ? t(`Inhalt aus Datei ${name}`, `Content of file ${name}`) : t('Inhalt aus einer Datei', 'Content of a file');
  if (missing) return { text: `${of}, ${t('hier nicht gezeigt', 'not shown here')}`, open: true };
  return cut ? { text: `${of} ${t(`(gekürzt: In der Mitte fehlen ${cut} Zeichen)`, `(shortened: ${cut} characters are missing in the middle)`)}:`, open: true } : { text: `${of}:`, open: false };
}
/** What of a file that goes out the card does not show: in sight without opening the details. */
export const fileNotes = detail => String(detail || '').split('\n').map(fileLine).filter(line => line?.open).map(line => line.text.replace(/:$/, ''));

/** The server's own words in a detail in the app's language. A command, a value or the text of a draft stays as it is. */
function saidBy(detail) {
  if (t('de', 'en') === 'de') return detail;
  if (cutNote(detail)) return detail.replace(CUT, `[${cutNote(detail)}]`);
  const lines = detail.split('\n');
  if (lines.at(-1) === GRANT_NOTE) { // shop/grant.rs
    return [...lines.slice(0, -1).map(line => line.replace(/^Bezahlt mit Karte …/, 'Paid with card …').replace(/^Lieferung an /, 'Delivery to ')),
      'Applies to every purchase in this shop up to the limit, not only to the item named. You can revoke it in the list of routines at any time.'].join('\n');
  }
  // The arguments of a deletion or publication (connector.rs `argument_lines`): only their labels are words.
  if (/^(ID|Titel|Text|Name|Wert|[A-Za-z0-9_.-]+): /.test(lines[0]) && !FIELDS.some(([name]) => lines[0].startsWith(`${name}: `))) {
    return valueMarks(lines.map(line => line.replace(/^Titel: /, 'Title: ').replace(/^Wert: /, 'Value: ').replace('[weitere Angaben nicht angezeigt]', '[more not shown]')).join('\n'));
  }
  let next = 0;
  for (const [i, line] of lines.entries()) {
    const missing = NOT_FOUND.exec(line)?.[1];
    const at = FIELDS.findIndex(([name], index) => (missing ? name === missing : index >= next && line.startsWith(`${name}: `)));
    if (at < 0) {
      if (i) continue; // a value over several lines
      return lines.length === 1 ? serverText(detail) : detail; // not this list: a command, for example
    }
    const [name, english] = FIELDS[at];
    lines[i] = missing ? `${english} could not be recognised automatically.` : english + line.slice(name.length);
    if (name === 'Entwurf') break; // every line below belongs to the draft
    next = at + 1;
  }
  return valueMarks(lines.join('\n'));
}

/** The same with the files below it. */
function saidAbout(detail) {
  const lines = detail.split('\n'), at = lines.findIndex(line => fileLine(line));
  if (at < 0) return saidBy(detail);
  return [saidBy(lines.slice(0, at).join('\n').trimEnd()), lines.slice(at).map(line => fileLine(line)?.text ?? line).join('\n')].filter(Boolean).join('\n\n');
}

/** The detail as a person reads it: one path or target per line instead of the server's list. */
export function readableDetail(detail) {
  const found = partsOf(detail);
  if (!found) return saidAbout(String(detail || ''));
  const lines = found.parts.filter(part => part.targets.length).map(part => `${approvalLabel(part.label)}:\n${part.targets.map(target => `  ${target}`).join('\n')}`);
  return [saidAbout(found.base), ...lines].filter(Boolean).join('\n\n');
}

/** One target in words, or null when its name does not say for sure what goes. `full` puts its folder in front. */
function nameOf(target, full = false) {
  const path = target.replace(/^\/(?:Users|home)\/[^/]+(?=\/|$)/, '~').replace(/(.)\/+$/, '$1');
  if (/[$`{}\n]/.test(path) || (/\s/.test(path) && !/^[~/.]/.test(path)) || path.split('/').includes('..')) return null;
  if (path === '~') return t('den ganzen Benutzerordner', 'the whole home folder');
  if (path === '/' || path === '/*') return t('die ganze Festplatte', 'the whole disk');
  if (!path || path === '.' || path === '*') return null;
  const parts = path.split('/'), last = parts.at(-1), parent = parts.at(-2) || '';
  if (path === '~/.Trash' || path === '~/.Trash/*') return t('den Inhalt des Papierkorbs', 'everything in the Trash');
  if (last === '*') return parent === '~' ? t('alles im Benutzerordner', 'everything in the home folder') : t(`alles in ${quote(clip(parent))}`, `everything in ${quote(clip(parent))}`);
  if (/[*?[\]]/.test(path)) return t(`alle ${quote(clip(last))}`, `all ${quote(clip(last))}`);
  // A name like "target" says little: its folder goes with it. A file name stands for itself.
  const file = /.\.[a-z0-9]{1,8}$/i.test(last);
  return quote(clip(parent && parent !== '~' && (full || !file) ? `${parent}/${last}` : last));
}

/** "Löscht „a.txt“ und „b.txt“ endgültig", or null when this approval is not (only) a deletion of named things. */
export function deletionTitle(text, detail) {
  if (!SAID.test(String(text || ''))) return null;
  const found = partsOf(detail);
  if (!found || !found.parts.every(part => part.label === DELETE)) return null;
  const targets = [...new Set(found.parts.flatMap(part => part.targets))];
  let names = targets.map(target => nameOf(target));
  if (new Set(names).size < names.length) names = targets.map(target => nameOf(target, true)); // two of the same name: say where
  if (!names.length || names.some(name => !name)) return null;
  const and = t(' und ', ' and '), shown = names.length > 3 ? names.slice(0, 2) : names, rest = names.length - shown.length;
  const list = rest ? `${shown.join(', ')}${and}${t(`${rest} weitere`, `${rest} more`)}` : shown.length > 1 ? `${shown.slice(0, -1).join(', ')}${and}${shown.at(-1)}` : shown[0];
  return t(`Löscht ${list} endgültig`, `Deletes ${list} for good`);
}
