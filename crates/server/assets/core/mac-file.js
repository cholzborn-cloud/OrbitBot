// Files of a chat that lie on the user's Mac (ADR 43): which chip belongs to which card, and what a press does.
import { t } from './i18n.js';

const DATEI = /\[([^\]\n]*)\]\(datei:((?:[^()\n]|\([^()\n]*\))+)\)/g;
/** A path without the line number behind its file name; `26:27/a.pdf` stays whole. */
export const withoutLine = path => path.replace(/(\.[A-Za-z0-9]{1,8}):\d+(?::\d+)?$/, '$1');
// Umlauts have two spellings (NFC, NFD); the Mac takes both.
const same = path => path.normalize('NFC');
const baseName = path => withoutLine(path).replace(/\/+$/, '').split('/').pop();
const onThisMac = path => path.startsWith('~/') || path.startsWith('/Users/');

/** The file a named path means. A path of the Mac must be the file's own path there, never just its name. */
export function fileOfPath(named, files) {
  const path = same(withoutLine(named.trim()));
  if (onThisMac(path)) {
    const exact = files.find(file => file.macPath && (path.startsWith('~/') ? same(file.macPath).endsWith(path.slice(1)) : same(file.macPath) === path));
    return exact || null;
  }
  return files.find(file => same(file.name) === baseName(path)) || null;
}

/** The text of a message without the chips whose file the message already shows as a card: a chip that
 *  is all a line says goes with its line, one inside a sentence becomes its name. Code blocks stay. */
export function withoutCardChips(text, files) {
  if (!files?.length || !text) return text;
  const name = (all, label, path) => (fileOfPath(path, files) ? label.trim() || baseName(path) : all);
  let fenced = false, changed = false;
  const lines = [];
  for (const line of text.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) fenced = !fenced;
    if (fenced) { lines.push(line); continue; }
    // What is left of the line once a list marker, emphasis and a full stop are gone.
    const only = line.trim().replace(/^([-*+]|\d+[.)])\s+/, '').replace(/^(\*\*|__)|(\*\*|__)$/g, '').replace(/[.,;:]$/, '');
    const link = only.match(new RegExp(`^${DATEI.source}$`));
    const code = only.match(/^`([^`]+)`$/);
    const bare = only.match(/^((?:~\/|\/)\S+)$/);
    const path = link?.[2] ?? code?.[1] ?? bare?.[1];
    if (path && fileOfPath(path, files)) { changed = true; continue; }
    const next = line.replace(DATEI, name).replace(/`([^`\n]+)`/g, (all, inner) => (/[/.]/.test(inner) && fileOfPath(inner, files) ? baseName(inner) : all));
    changed ||= next !== line;
    lines.push(next);
  }
  return changed ? lines.join('\n').replace(/\n{3,}/g, '\n\n').trim() : text;
}

export const onlyOnMacText = () => t('Diese Datei liegt auf deinem Mac. Öffne sie in der OrbitBot-App auf dem Mac.', 'This file is on your Mac. Open it in the OrbitBot app on the Mac.');

/** A press on a card: the Mac app opens (or shows) the original, a browser says where a file without a copy is.
 *  `false`: nothing to do here, the caller shows its preview. */
export function openOnMac(file, { invoke, toast, reveal = false } = {}) {
  if (!file?.macPath) return false;
  if (invoke) {
    Promise.resolve(invoke('file_original', { id: String(file.id), reveal })).then(
      answer => { if (answer?.revealed && !reveal) toast?.(t('Im Finder gezeigt.', 'Shown in Finder.')); },
      error => toast?.(String(error?.message || error), true));
    return true;
  }
  if (!file.onlyOnMac) return false;
  toast?.(onlyOnMacText(), true);
  return true;
}
