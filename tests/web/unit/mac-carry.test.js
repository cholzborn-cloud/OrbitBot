import { describe, expect, it } from 'vitest';
import { DRAFTS_KEY, FILES_KEY, OUTBOX, loadDrafts, loadFiles, loadSends, saveDraft, saveFiles, saveSend } from '../../../crates/server/assets/core/composer-text.js';
import script from '../../../apps/macos/src/carry.js?raw';

// What the Mac app runs at the old and the new address when a server gets another local port (apps/macos/src/carry.rs).
const carry = new Function(`return (${script}\n)`)();

/** A storage of its own for each address; `Object.keys` lists its entries like the real one. */
function address(limit = Infinity) {
  return Object.defineProperties({}, {
    getItem: { value(name) { return this[name] ?? null; } },
    setItem: { value(name, text) { if (String(text).length > limit) throw new Error('QuotaExceededError'); this[name] = String(text); } },
    removeItem: { value(name) { delete this[name]; } },
  });
}
const move = (from, to) => carry.put(to, JSON.parse(JSON.stringify(carry.take(from))));

describe('unsent texts move to another local port', () => {
  it('takes drafts, their files and messages that were not sent', () => {
    const from = address(), to = address(), before = globalThis.localStorage;
    saveDraft('bot:a', 'Halb "fertig"\n\u2028 é', from);
    saveFiles('bot:a', [{ id: 'f1', name: 'x.pdf', size: 3, mediaType: 'application/pdf' }], from);
    from.setItem('orbi-look', 'other');
    try {
      Object.defineProperty(globalThis, 'localStorage', { value: from, configurable: true });
      saveSend('group:g', { body: { clientId: 'c1', text: 'Kommt an' }, files: [], reply: null });
      expect(move(from, to)).toBe(true);
      Object.defineProperty(globalThis, 'localStorage', { value: to, configurable: true });
      expect(loadSends().get('group:g')?.[0].body).toEqual({ clientId: 'c1', text: 'Kommt an' });
    } finally {
      Object.defineProperty(globalThis, 'localStorage', { value: before, configurable: true });
    }
    expect(loadDrafts(to).get('bot:a')).toBe('Halb "fertig"\n\u2028 é');
    expect(loadFiles(to).get('bot:a')[0].name).toBe('x.pdf');
    expect(to.getItem('orbi-look')).toBe(null);
    expect(loadDrafts(from).size).toBe(1); // a copy: another server may use the old address
  });

  it('keeps what other chats have at the new address, and goes on over broken storage', () => {
    const from = address(), to = address();
    saveDraft('bot:a', 'neu', from);
    saveDraft('bot:a', 'alt', to);
    saveDraft('bot:b', 'bleibt', to);
    to.setItem(FILES_KEY, '{');
    from.setItem(FILES_KEY, '[]');
    expect(move(from, to)).toBe(true);
    expect(Object.fromEntries(loadDrafts(to))).toEqual({ 'bot:a': 'neu', 'bot:b': 'bleibt' });
  });

  it('says when it did not fit, so the app tries again', () => {
    const from = address();
    saveDraft('bot:a', 'x'.repeat(100), from);
    expect(move(from, address(20))).toBe(false);
  });

  it('knows the names the page uses', () => expect([carry.names, carry.outbox]).toEqual([[DRAFTS_KEY, FILES_KEY], OUTBOX]));
});
