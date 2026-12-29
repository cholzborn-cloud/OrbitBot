// The page keeps unsent texts per address, and the address of a server is its local port. When that port has to change,
// `carry.rs` runs `take` at the old address and `put` at the new one. The names are those of core/composer-text.js.
({
  names: ['chat-entwuerfe', 'chat-anhaenge'],
  outbox: 'chat-outbox:',

  take(storage) {
    const kept = Object.keys(storage).filter(name => this.names.includes(name) || name.startsWith(this.outbox));
    return Object.fromEntries(kept.map(name => [name, storage.getItem(name)]));
  },

  /** What is at the new address already stays, except for the same chat. False when it did not fit. */
  put(storage, saved) {
    const chats = text => {
      try {
        const value = JSON.parse(text);
        return value && typeof value === 'object' && !Array.isArray(value) ? value : {};
      } catch { return {}; }
    };
    try {
      for (const [name, text] of Object.entries(saved)) {
        storage.setItem(name, this.names.includes(name) ? JSON.stringify({ ...chats(storage.getItem(name)), ...chats(text) }) : text);
      }
      return true;
    } catch { return false; }
  },
})
