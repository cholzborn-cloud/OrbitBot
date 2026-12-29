// Files of a chat that lie on the user's Mac (ADR 43): which chip belongs to which card, and what a press does.
import { t } from './i18n.js';

const DATEI = /^\[([^\]\n]*)\]\(datei:((?:[^()\n]|\([^()\n]*\))+)\)$/;
/** A path without the line number behind its file name; `26:27/a.pdf` stays whole. */
export const withoutLine = path => path.replace(/(\.[A-Za-z0-9]{1,8}):\d+(?::\d+)?$/, '$1');
// Umlauts have two spellings (NFC, NFD); the Mac takes both.
const same = path => path.normalize('NFC');
const baseName = path => withoutLine(path).replace(/\/+$/, '').split('/').pop();
const onThisMac = path => path.startsWith('~/') || path.startsWith('/Users/');

// `~/a.pdf` is the file right in the home, not one of that name in a folder of it. A home outside /Users (on another disk) is
// not known here, there the end of the path has to do.
const atHome = (macPath, path) => macPath.startsWith('/Users/') ? macPath.replace(/^\/Users\/[^/]+/, '~') === path : macPath.endsWith(path.slice(1));

/** The file a named path means. A path of the Mac must be the file's own path there, never just its name. */
export function fileOfPath(named, files) {
  const path = same(withoutLine(named.trim()));
  if (onThisMac(path)) {
    return files.find(file => file.macPath && (path.startsWith('~/') ? atHome(same(file.macPath), path) : same(file.macPath) === path)) || null;
  }
  return files.find(file => same(file.name) === baseName(path)) || null;
}

/** The text of a message without the lines that are only the chip of a file it already shows as a card.
 *  A chip inside a sentence stays (it opens that file), so do code blocks. */
export function withoutCardChips(text, files) {
  if (!files?.length || !text) return text;
  let fenced = false, changed = false;
  const lines = text.split('\n').filter(line => {
    if (/^\s*(```|~~~)/.test(line)) fenced = !fenced;
    if (fenced) return true;
    // What is left of the line once a list marker, emphasis and a full stop are gone.
    const only = line.trim().replace(/^([-*+]|\d+[.)])\s+/, '').replace(/^(\*\*|__)|(\*\*|__)$/g, '').replace(/[.,;:]$/, '');
    const path = only.match(DATEI)?.[2] ?? only.match(/^`([^`]+)`$/)?.[1] ?? only.match(/^((?:~\/|\/)\S+)$/)?.[1];
    if (!path || !fileOfPath(path, files)) return true;
    changed = true;
    return false;
  });
  return changed ? lines.join('\n').replace(/\n{3,}/g, '\n\n').trim() : text;
}

export const onlyOnMacText = () => t('Diese Datei liegt auf deinem Mac. Öffne sie in der OrbitBot-App auf dem Mac.', 'This file is on your Mac. Open it in the OrbitBot app on the Mac.');

// A Mac app from before 0.5.16 cannot open originals: Tauri refuses a command it does not know with these words.
const unknownToApp = error => /^Command \S+ not (allowed|found)/.test(String(error?.message || error));

/** A press on a card: the Mac app opens (or shows) the original, a browser says where a file without a copy is.
 *  `false`: nothing to do here, the caller shows its preview. `preview` shows it when the app is too old to open the original. */
export function openOnMac(file, { invoke, toast, preview, reveal = false } = {}) {
  if (!file?.macPath) return false;
  if (invoke) {
    Promise.resolve(invoke('file_original', { id: String(file.id), reveal })).then(
      answer => { if (answer?.revealed && !reveal) toast?.(t('Im Finder gezeigt.', 'Shown in Finder.')); },
      error => {
        if (!unknownToApp(error)) return toast?.(String(error?.message || error), true);
        if (preview && !file.onlyOnMac && !reveal) return preview();
        toast?.(t('Diese Datei liegt auf deinem Mac. Aktualisiere die OrbitBot-App, um sie von hier zu öffnen.', 'This file is on your Mac. Update the OrbitBot app to open it from here.'), true);
      });
    return true;
  }
  if (!file.onlyOnMac) return false;
  toast?.(onlyOnMacText(), true);
  return true;
}
