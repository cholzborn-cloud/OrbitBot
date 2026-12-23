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
