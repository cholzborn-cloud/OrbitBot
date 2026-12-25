import { beforeEach, expect, it } from 'vitest';
import { loadFiles, saveFiles } from '../../../crates/server/assets/core/composer-text.js';
import { prepareFolder, readDroppedItems } from '../../../crates/server/assets/core/chat-attachment.js';

beforeEach(() => localStorage.clear());

it('uploaded files of an unsent message are kept per chat, unfinished ones are not', () => {
  saveFiles('bot:1', [{ id: 'a', name: 'a.pdf', size: 3, mediaType: 'application/pdf', localId: 'x' }, { name: 'b.pdf', uploading: true }, { id: 'c', error: 'x' }]);
  saveFiles('bot:2', [{ id: 'd', name: 'd.txt', size: 1, mediaType: 'text/plain' }]);
  expect([...loadFiles()]).toEqual([
    ['bot:1', [{ id: 'a', name: 'a.pdf', size: 3, mediaType: 'application/pdf' }]],
    ['bot:2', [{ id: 'd', name: 'd.txt', size: 1, mediaType: 'text/plain' }]],
  ]);
  saveFiles('bot:1', []);
  expect([...loadFiles().keys()]).toEqual(['bot:2']);
  localStorage.setItem('chat-anhaenge', '{"x":7,"y":[null]}');
  expect(loadFiles().size).toBe(0);
});

it('a dropped folder that was read in part only is refused, never sent short', async () => {
  const entry = n => ({ isFile: true, name: `${n}.txt`, file: done => done(new File([new Uint8Array(1)], `${n}.txt`)) });
  const all = [{ ...entry('gross'), file: done => { const big = new File(['x'], 'gross.txt'); Object.defineProperty(big, 'size', { value: 26 * 1024 ** 2 }); done(big); } }, ...Array.from({ length: 1200 }, (_, n) => entry(n))];
  let read = false;
  const directory = { isDirectory: true, name: 'Viele', createReader: () => ({ readEntries: done => { const batch = read ? [] : all; read = true; done(batch); } }) };
  const { folders } = await readDroppedItems({ items: [{ kind: 'file', webkitGetAsEntry: () => directory, getAsFile: () => null }] });
  expect(prepareFolder(folders[0]).error).toContain('mehr als 1000 Dateien');
});
