import { describe, expect, it } from 'vitest';
import { DRAFTS_KEY, joinDictation, loadDrafts, loadMailEdits, MAIL_EDITS_KEY, pastedFiles, recipientsOf, saveDraft, saveMailEdit } from '../../../crates/server/assets/core/composer-text.js';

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

describe('edits of mail drafts', () => {
  const edit = value => ({ chat: 'bot:a', fields: { recipients: { value, base: 'a@x.de' } } });
  it('keeps them per message, beside those of another window, and forgets one', () => {
    const storage = memory();
    saveMailEdit('7', edit('b@x.de'), storage);
    saveMailEdit('8', edit('c@x.de'), storage);
    expect(loadMailEdits(storage).get('7')).toEqual(edit('b@x.de'));
    saveMailEdit('7', null, storage);
    expect([...loadMailEdits(storage).keys()]).toEqual(['8']);
    saveMailEdit('8', null, storage);
    expect(storage.data.has(MAIL_EDITS_KEY)).toBe(false);
  });
  it('broken storage gives none and does not throw', () => {
    expect(loadMailEdits(memory({ [MAIL_EDITS_KEY]: '{kaputt' })).size).toBe(0);
    expect(loadMailEdits(memory({ [MAIL_EDITS_KEY]: '{"7":{"chat":"bot:a"},"8":null}' })).size).toBe(0);
    expect(() => saveMailEdit('7', edit('x'), null)).not.toThrow();
  });
});

describe('pastedFiles', () => {
  const paste = (text, ...names) => ({ files: names.map(name => new File(['x'], name)), getData: type => (type === 'text/plain' ? text : '') });
  const names = clipboard => pastedFiles(clipboard).map(file => file.name);
  it('leaves cells of a spreadsheet to the text field, although their picture comes along', () => {
    expect(names(paste('Miete\t900\nStrom\t80\n', 'image.png'))).toEqual([]);
  });
  it('attaches files copied in the Finder, whose text is their name or path', () => {
    expect(names(paste('Bericht.pdf', 'Bericht.pdf'))).toEqual(['Bericht.pdf']);
    expect(names(paste('U\u0308bersicht.pdf\r/Users/test/b.png', '\u00dcbersicht.pdf', 'b.png'))).toHaveLength(2);
    expect(names(paste('file:///Users/test/Mein%20Plan.pdf', 'Mein Plan.pdf'))).toEqual(['Mein Plan.pdf']);
  });
  it('attaches a screenshot, and finds nothing in plain text or no clipboard', () => {
    expect(names(paste('', 'image.png'))).toEqual(['image.png']);
    expect(names(paste('Hallo'))).toEqual([]);
    expect(pastedFiles(null)).toEqual([]);
  });
});

describe('recipientsOf', () => {
  it('sends an untouched field back as the list it came from', () => {
    for (const list of [['"Müller, Hans" <hans@example.com>'], ['Müller, Hans <hans@example.com>', 'a@example.com'], []]) expect(recipientsOf(list.join(', '), list)).toEqual(list);
  });
  it('keeps names with a comma whole when something else changes', () => {
    expect(recipientsOf('"Müller, Hans" <hans@example.com>; b@example.com', [])).toEqual(['"Müller, Hans" <hans@example.com>', 'b@example.com']);
    expect(recipientsOf('neu@example.com, Müller, Hans (Büro) <hans@example.com>', ['Müller, Hans (Büro) <hans@example.com>'])).toEqual(['neu@example.com', 'Müller, Hans (Büro) <hans@example.com>']);
  });
  it('splits an entry that holds several addresses, untouched or not', () => {
    const known = ['a@example.com, b@example.com'];
    expect(recipientsOf(known[0], known)).toEqual(['a@example.com', 'b@example.com']);
    expect(recipientsOf(`${known[0]}, c@example.com`, known)).toEqual(['a@example.com', 'b@example.com', 'c@example.com']);
    const mixed = ['Müller, Hans <hans@example.com>', 'a@example.com; b@example.com'];
    expect(recipientsOf(mixed.join(', '), mixed)).toEqual(['Müller, Hans <hans@example.com>', 'a@example.com', 'b@example.com']);
  });
  it('splits plain addresses, also after a quote nobody closed', () => {
    expect(recipientsOf(' a@example.com,, b@example.com ;')).toEqual(['a@example.com', 'b@example.com']);
    expect(recipientsOf('"a, b@example.com')).toEqual(['"a', 'b@example.com']);
  });
});
