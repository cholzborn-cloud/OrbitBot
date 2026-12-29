// The cards the user closed, kept in this browser. The Mac app shows every server under the same address, and servers
// count their messages on their own, as direct chats and groups do: a message number alone names no card.

export const CLOSED_KEY = 'chat-geschlossen';
const MAX_CLOSED = 500;

/** One card of one chat. Chat ids are random, so they differ between servers. */
export const cardKey = message => `${message.groupId ? `group:${message.groupId}` : `bot:${message.botId}`}:${message.id}`;

/** Entries of older versions are bare numbers. Nobody can say whose they are, and they would hide cards of another server. */
export function loadClosedCards(storage = globalThis.localStorage) {
  try {
    const saved = JSON.parse(storage?.getItem(CLOSED_KEY) || '[]');
    return new Set(Array.isArray(saved) ? saved.filter(key => typeof key === 'string' && /^(?:bot|group):.+:\d+$/.test(key)) : []);
  } catch {
    return new Set();
  }
}

export function saveClosedCards(closed, storage = globalThis.localStorage) {
  try { storage?.setItem(CLOSED_KEY, JSON.stringify([...closed].slice(-MAX_CLOSED))); } catch {}
}
