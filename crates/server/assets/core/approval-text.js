// What an approval card says in plain words, read from the parts the server itself found in the command
// (crates/approvals, "Teilaktionen"): never from the Orbi's own words. A deletion names the files; when
// something in the command cannot be named for sure, the card keeps the server's checked line.
import { t } from './i18n.js';

const HEADING = 'Teilaktionen:\n', DELETE = 'Endgültig löschen', SAID = /^Löscht endgültig: /;
/** The headings of that list (`label_de` in crates/approvals) in English. */
const HEADINGS = {
  'Geld ausgeben': 'Spend money', 'Veröffentlichen': 'Publish', 'Nachricht in deinem Namen': 'Message in your name', 'Endgültig löschen': 'Delete for good', 'Zugangsdaten': 'Login details',
  'Systemeingriff': 'System change', 'Dauerhafte Änderung': 'Permanent change', 'Kalender lesen': 'Read calendar', 'Private Daten lesen': 'Read private data',
};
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
    if (cut < 0 || !Array.isArray(groups) || !groups.every(group => Array.isArray(group) && typeof group[0] === 'string')) return null;
    parts.push({ label: line.slice(0, cut), targets: groups.map(group => group[0]) });
  }
  return parts.length ? { base: text.slice(0, at).trim(), parts } : null;
}

/** The detail as a person reads it: one path or target per line instead of the server's list. */
export function readableDetail(detail) {
  const found = partsOf(detail);
  if (!found) return String(detail || '');
  const lines = found.parts.filter(part => part.targets.length).map(part => `${t(part.label, HEADINGS[part.label] || part.label)}:\n${part.targets.map(target => `  ${target}`).join('\n')}`);
  return [found.base, ...lines].filter(Boolean).join('\n\n');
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
