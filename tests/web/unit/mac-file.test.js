import { describe, expect, test } from 'vitest';
import { fileOfPath, openOnMac, withoutCardChips } from '../../../crates/server/assets/core/mac-file.js';
import { markdownHtml } from '../../../crates/server/assets/core/markdown.js';

const onMac = { id: '1', name: 'Plan (1).pptx', macPath: '/Users/a/Schule/Aktuell /26:27/Plan (1).pptx', onlyOnMac: true };
const copy = { id: '2', name: 'bericht.pdf' };

describe('files on the Mac', () => {
  test('a chip belongs to a card by its own path, never by the name alone', () => {
    expect(fileOfPath(onMac.macPath, [onMac])).toBe(onMac);
    expect(fileOfPath('~/Schule/Aktuell /26:27/Plan (1).pptx', [onMac])).toBe(onMac);
    expect(fileOfPath('/Users/a/andere/Plan (1).pptx', [onMac])).toBeNull();
    expect(fileOfPath('~/\u00dcbung.pdf'.normalize('NFD'), [{ name: 'x', macPath: '/Users/a/\u00dcbung.pdf' }])).toBeTruthy();
    // A file of the same name further down is another file.
    expect(fileOfPath('~/Plan (1).pptx', [onMac])).toBeNull();
    expect(fileOfPath('~/Schule/a.pdf', [{ name: 'a.pdf', macPath: '/Volumes/Extern/lena/Schule/a.pdf' }])).toBeTruthy(); // a home on another disk
    expect(fileOfPath('/home/orbi/workspace/bericht.pdf', [copy])).toBe(copy);
    expect(fileOfPath('/Users/a/bericht.pdf', [copy])).toBeNull();
  });
  test('a line that is only the chip of a card goes, a chip in a sentence stays', () => {
    const link = `[Handout](datei:${onMac.macPath})`;
    expect(withoutCardChips(`Fertig.\n\n- ${link}.\n\nBis dann.`, [onMac])).toBe('Fertig.\n\nBis dann.');
    expect(withoutCardChips(`Ich habe ${link} gebaut und \`bericht.pdf\` geprüft.`, [onMac, copy])).toBe(`Ich habe ${link} gebaut und \`bericht.pdf\` geprüft.`);
    expect(withoutCardChips('```\nbericht.pdf\n```', [copy])).toBe('```\nbericht.pdf\n```');
    expect(withoutCardChips(link, [])).toBe(link);
  });
  test('the chip keeps a folder that ends like a line number and a name with brackets', () => {
    const html = markdownHtml(`[P](datei:${onMac.macPath}) und \`/Users/a/Aktuell/26:27\` und \`src/a.rs:12\``);
    expect(html).toContain(`data-path="${onMac.macPath}"`);
    expect(html).toContain('data-path="/Users/a/Aktuell/26:27"');
    expect(html).toContain('data-path="src/a.rs"');
  });
  test('a browser says where a file without a copy lies; a copy previews', () => {
    const said = [];
    expect(openOnMac(onMac, { invoke: null, toast: text => said.push(text) })).toBe(true);
    expect(said[0]).toContain('Mac');
    expect(openOnMac({ ...onMac, onlyOnMac: false }, { invoke: null })).toBe(false);
    const calls = [];
    expect(openOnMac(onMac, { invoke: (...args) => { calls.push(args); return Promise.resolve({}); } })).toBe(true);
    expect(calls).toEqual([['file_original', { id: '1', reveal: false }]]);
  });
  test('a Mac app from before opens the copy, or asks for its update', async () => {
    // What Tauri 2 answers for a command the app does not have.
    const invoke = () => Promise.reject('Command file_original not allowed by ACL');
    const said = [], shown = [];
    const press = (file, more) => { openOnMac(file, { invoke, toast: text => said.push(text), preview: () => shown.push(file.id), ...more }); return new Promise(done => setTimeout(done)); };
    await press({ ...onMac, onlyOnMac: false });
    expect([shown, said]).toEqual([['1'], []]);
    await press(onMac);
    await press({ ...onMac, onlyOnMac: false }, { reveal: true });
    expect(shown).toEqual(['1']);
    expect(said).toHaveLength(2);
    expect(said.join()).not.toContain('ACL');
  });
});
