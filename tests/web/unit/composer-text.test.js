import { describe, expect, it } from 'vitest';
import { DRAFTS_KEY, joinDictation, loadDrafts, saveDraft } from '../../../crates/server/assets/core/composer-text.js';

// Unit files share one localStorage, so the draft store is tested with its own small storage.
const memory = (initial = {}) => {
  const data = new Map(Object.entries(initial));
  return { getItem: key => (data.has(key) ? data.get(key) : null), setItem: (key, value) => data.set(key, String(value)), removeItem: key => data.delete(key), data };
};

describe('joinDictation', () => {
  it('puts exactly one space after typed text that already ends in a space', () => {
    expect(joinDictation('Hallo ', 'Bitte erinnere mich')).toBe('Hallo Bitte erinnere mich');
  });
  it('adds one space after typed text without one', () => {
    expect(joinDictation('Hallo', 'Bitte erinnere mich')).toBe('Hallo Bitte erinnere mich');
  });
  it('keeps a line break the user typed on purpose', () => {
    expect(joinDictation('Liste:\n', 'Milch')).toBe('Liste:\nMilch');
  });
  it('an empty or blank field takes the dictation alone', () => {
    expect(joinDictation('', ' Milch ')).toBe('Milch');
    expect(joinDictation(undefined, 'Milch')).toBe('Milch');
    expect(joinDictation('  ', 'Milch')).toBe('Milch');
  });
  it('an empty dictation leaves the typed text as it is', () => {
    expect(joinDictation('Hallo ', '  ')).toBe('Hallo ');
  });
});

describe('draft store', () => {
  it('keeps drafts across a reload (save, then load in a fresh page)', () => {
    const storage = memory();
    saveDraft('bot:a', 'Entwurf vor dem Neuladen 😀', storage);
    saveDraft('group:b', 'Hallo Gruppe', storage);
    expect([...loadDrafts(storage)]).toEqual([['bot:a', 'Entwurf vor dem Neuladen 😀'], ['group:b', 'Hallo Gruppe']]);
  });
  it('drops an emptied draft and clears the entry when none is left', () => {
    const storage = memory();
    saveDraft('bot:a', 'x', storage);
    saveDraft('bot:b', '', storage);
    expect(JSON.parse(storage.getItem(DRAFTS_KEY))).toEqual({ 'bot:a': 'x' });
    saveDraft('bot:a', '', storage);
    expect(storage.data.has(DRAFTS_KEY)).toBe(false);
  });
  it('keeps only the newest 50 drafts; a draft written again counts as new', () => {
    const storage = memory();
    for (let i = 0; i < 50; i++) saveDraft(`bot:${i}`, `t${i}`, storage);
    saveDraft('bot:0', 'again', storage);
    saveDraft('bot:50', 't50', storage);
    const loaded = loadDrafts(storage);
    expect(loaded.size).toBe(50);
    expect(loaded.has('bot:1')).toBe(false);
    expect(loaded.get('bot:0')).toBe('again');
  });
  it('a window saving one chat keeps what another window saved or cleared', () => {
    const storage = memory();
    saveDraft('bot:x', 'aus Fenster A', storage);
    saveDraft('bot:y', 'aus Fenster B', storage);
    expect([...loadDrafts(storage).keys()]).toEqual(['bot:x', 'bot:y']);
    saveDraft('bot:x', '', storage);
    saveDraft('bot:y', 'weiter', storage);
    expect([...loadDrafts(storage)]).toEqual([['bot:y', 'weiter']]);
  });
  it('broken or missing storage gives no drafts and does not throw', () => {
    expect(loadDrafts(memory({ [DRAFTS_KEY]: '{kaputt' })).size).toBe(0);
    expect(loadDrafts(memory({ [DRAFTS_KEY]: '["a"]' })).size).toBe(0);
    expect(loadDrafts(null).size).toBe(0);
    const throwing = { getItem() { throw new Error('blocked'); }, setItem() { throw new Error('full'); }, removeItem() {} };
    expect(loadDrafts(throwing).size).toBe(0);
    expect(() => saveDraft('bot:a', 'x', throwing)).not.toThrow();
  });
});
