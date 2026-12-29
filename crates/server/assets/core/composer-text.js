// The text in the chat composer: dictation joined to what is already typed, and the unsent draft of every chat kept
// in this browser, so a reload, a language switch (it reloads the page) or quitting the app does not lose it.
// Pure apart from the storage passed in; chat.js keeps the live Map.

/** Dictated `text` after what is `typed`: exactly one space between them, none when the typed text already ends in a space or line break. */
export function joinDictation(typed, text) {
  const before = String(typed || ''), added = String(text || '').trim();
  if (!added) return before;
  if (!before.trim()) return added;
  return /\s$/.test(before) ? `${before}${added}` : `${before} ${added}`;
}

/**
 * The files of a paste that are to be attached; none when its text is what was copied. Spreadsheets and word processors put a
 * picture of the cells or words beside the text. A file copied in the Finder comes with its own name or path as the text.
 */
export function pastedFiles(clipboard) {
  const files = [...(clipboard?.files || [])];
  if (!files.length) return files;
  const plain = value => { try { return decodeURIComponent(value).normalize('NFC'); } catch { return value.normalize('NFC'); } };
  const names = new Set(files.map(file => file.name.normalize('NFC')));
  const lines = (clipboard.getData('text/plain') || '').split(/[\r\n]+/).map(line => line.trim()).filter(Boolean);
  return lines.every(line => [line.normalize('NFC'), plain(line)].some(text => names.has(text) || names.has(text.split('/').at(-1)))) ? files : [];
}

/** The name a file is uploaded under: the server takes at most 200 characters, macOS allows more. The ending stays. */
export function uploadName(name) {
  const letters = [...String(name).replace(/[\\/\p{Cc}]/gu, '_').trim()];
  if (letters.length <= 200) return letters.join('') || '_';
  const ending = /\.[A-Za-z0-9]{1,10}$/.exec(letters.join(''))?.[0] || '';
  return `${letters.slice(0, 199 - ending.length).join('')}…${ending}`;
}

/**
 * Uploads one file. A cancel stops it while bytes are on their way. After that the server is about to store the file: the
 * answer is awaited, and `onLate` gets the file nobody wants any more.
 */
export function uploadFile(url, file, type, { signal, onLate } = {}) {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest(), cancelled = () => reject(new DOMException('Aborted', 'AbortError'));
    let sent = false;
    request.open('POST', url);
    request.setRequestHeader('content-type', type);
    request.upload.addEventListener('load', () => { sent = true; });
    request.addEventListener('load', () => {
      let result = {};
      try { result = JSON.parse(request.responseText) || {}; } catch {}
      const ok = request.status >= 200 && request.status < 300;
      if (signal?.aborted) { if (ok && result.id) onLate?.(result); } else resolve({ response: { ok, status: request.status }, result });
    });
    request.addEventListener('error', () => reject(new TypeError('Failed to fetch')));
    signal?.addEventListener('abort', () => { if (!sent) request.abort(); cancelled(); }, { once: true });
    if (signal?.aborted) cancelled(); else request.send(file);
  });
}

/**
 * The addresses typed in a field of a mail draft. `known` is the list the field was filled from: untouched, it goes back as it
 * is, and an address of it that is still there stays whole. A comma or semicolon inside "…" or <…> belongs to a name or an address.
 * An entry of `known` with several addresses in it ("a@x, b@y" given as one) is split like typed text: a mail service takes one each.
 */
export function recipientsOf(value, known = []) {
  const single = item => (item.match(/[^\s@]@[^\s@]/g) || []).length < 2;
  if (value === (known || []).join(', ') && (known || []).every(single)) return known || [];
  const kept = (known || []).filter(item => /[,;]/.test(item) && single(item)).map(item => `${item.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}|`).join('');
  return (value.match(new RegExp(String.raw`(?:${kept}"(?:\\.|[^"\\])*"|<[^<>]*>|[^,;])+`, 'g')) || []).map(item => item.trim()).filter(Boolean);
}

export const DRAFTS_KEY = 'chat-entwuerfe';
const MAX_DRAFTS = 50;

/** The saved drafts as a Map (chat key → text). Broken or missing storage gives an empty Map. */
export function loadDrafts(storage = globalThis.localStorage) {
  try {
    const saved = JSON.parse(storage?.getItem(DRAFTS_KEY) || '{}');
    if (!saved || typeof saved !== 'object' || Array.isArray(saved)) return new Map();
    return new Map(Object.entries(saved).filter(([, text]) => typeof text === 'string' && text));
  } catch {
    return new Map();
  }
}

/**
 * Writes the draft of one chat into what is stored right now, so another window's drafts stay and a draft it cleared stays
 * cleared. An empty text removes it; the newest MAX_DRAFTS are kept.
 */
export function saveDraft(key, text, storage = globalThis.localStorage) {
  try {
    const drafts = loadDrafts(storage);
    drafts.delete(key);
    if (text) drafts.set(key, text);
    const kept = [...drafts].slice(-MAX_DRAFTS);
    if (kept.length) storage?.setItem(DRAFTS_KEY, JSON.stringify(Object.fromEntries(kept)));
    else storage?.removeItem(DRAFTS_KEY);
  } catch {}
}

/**
 * What was typed into the fields of an open mail draft card, per message: { chat, fields: { recipients: { value, base } } }.
 * `base` is the text the field was filled with, so an edit never covers a draft that was changed since.
 */
export const MAIL_EDITS_KEY = 'chat-mail-entwuerfe';
export function loadMailEdits(storage = globalThis.localStorage) {
  try {
    const saved = Object.entries(JSON.parse(storage?.getItem(MAIL_EDITS_KEY) || '{}'));
    return new Map(saved.filter(([, edit]) => typeof edit?.chat === 'string' && edit.fields && typeof edit.fields === 'object'));
  } catch {
    return new Map();
  }
}
/** Writes the edit of one draft beside those of other windows; none (null) removes it. */
export function saveMailEdit(id, edit, storage = globalThis.localStorage) {
  try {
    const all = loadMailEdits(storage);
    if (!edit && !all.has(id)) return;
    all.delete(id);
    if (edit) all.set(id, edit);
    if (all.size) storage?.setItem(MAIL_EDITS_KEY, JSON.stringify(Object.fromEntries([...all].slice(-MAX_DRAFTS))));
    else storage?.removeItem(MAIL_EDITS_KEY);
  } catch {}
}

/** The uploaded files of messages that are not sent yet, per chat, beside their text. Only what the server has (an id). */
export const FILES_KEY = 'chat-anhaenge';
const uploaded = files => files.filter(file => file?.id && !file.error).map(({ id, name, size, mediaType, files }) => ({ id, name, size, mediaType, files }));
export function loadFiles(storage = globalThis.localStorage) {
  try {
    const saved = Object.entries(JSON.parse(storage?.getItem(FILES_KEY) || '{}'));
    return new Map(saved.filter(([, files]) => Array.isArray(files)).map(([key, files]) => [key, uploaded(files)]).filter(([, files]) => files.length));
  } catch {
    return new Map();
  }
}
export function saveFiles(key, files, storage = globalThis.localStorage) {
  try {
    const all = loadFiles(storage), own = uploaded(files);
    if (!own.length && !all.has(key)) return;
    all.delete(key);
    if (own.length) all.set(key, own);
    if (all.size) storage?.setItem(FILES_KEY, JSON.stringify(Object.fromEntries([...all].slice(-MAX_DRAFTS))));
    else storage?.removeItem(FILES_KEY);
  } catch {}
}

// One entry per send so another window saving its own message cannot overwrite this one.
// Only the request and display metadata go to disk, never File objects or preview URLs.
export const OUTBOX = 'chat-outbox:';

export function saveSend(key, { body, files, reply, error, editing, posted }) {
  try {
    const metadata = files.map(({ id, name, size, mediaType, files }) => ({ id, name, size, mediaType, files }));
    localStorage.setItem(OUTBOX + body.clientId, JSON.stringify({ key, body, files: metadata, reply, error, editing, posted }));
    return true;
  } catch { return false; }
}

export function forgetSend(clientId) {
  try { localStorage.removeItem(OUTBOX + clientId); } catch {}
}

/** A reload during a request leaves the same manual retry as a lost response. */
export function loadSends() {
  const sends = new Map();
  try {
    for (const name of Object.keys(localStorage)) {
      if (!name.startsWith(OUTBOX)) continue;
      try {
        const { key, body, files, reply, error, editing, posted } = JSON.parse(localStorage.getItem(name));
        if (!/^(bot|group):.+/.test(key) || !/^[\w-]{1,80}$/.test(body?.clientId || '') || name !== OUTBOX + body.clientId || typeof body.text !== 'string') continue;
        if (!Array.isArray(files) || files.length !== (body.attachments?.length ?? 0) || !files.every((file, i) => file?.id && file.id === body.attachments[i] && typeof file.name === 'string')) continue;
        if (reply?.id !== body.replyTo || (reply && !Number.isSafeInteger(reply.id))) continue;
        if (!sends.has(key)) sends.set(key, []);
        // `posted`: the body last sent with its key; the same content may only ever go out under that key.
        const sent = /^[\w-]{1,80}$/.test(posted?.clientId || '') && typeof posted.text === 'string' ? posted : null;
        sends.get(key).push({ body, files, reply, error, editing: editing === true, posted: sent });
      } catch { /* Keep the other messages if one entry is broken. */ }
    }
  } catch { /* Storage unavailable. */ }
  return sends;
}
