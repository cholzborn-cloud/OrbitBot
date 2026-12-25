import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import {
  chatAttachmentGroupHtml, chatAttachmentHtml, createChatAttachment, createChatAttachmentGroup, createChatAttachmentInput,
  FOLDER_LIMITS, folderMeta, formatChatAttachmentSize, groupPickedFolder, inferChatAttachmentFileKind, inferChatAttachmentMediaType, isPlainPath, isSkippedPath, prepareFolder, readDroppedItems,
} from '../../../crates/server/assets/core/chat-attachment.js';
import css from '../../../crates/server/assets/core/chat-attachment.css?raw';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';

beforeAll(() => { const style = document.createElement('style'); style.textContent = tokens + css; document.head.append(style); });
afterEach(() => { document.body.innerHTML = ''; delete document.body.dataset.reduceMotion; document.documentElement.lang = 'de'; delete document.documentElement.dataset.motion; });

const PIXEL = 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';

describe('helpers', () => {
  it('infers the file kind from MIME type, then extension', () => {
    expect(inferChatAttachmentFileKind('application/pdf')).toBe('pdf');
    expect(inferChatAttachmentFileKind('', 'design.zip')).toBe('archive');
    expect(inferChatAttachmentFileKind('', 'q.xlsx')).toBe('spreadsheet');
    expect(inferChatAttachmentFileKind('', 'notes.docx')).toBe('document');
    expect(inferChatAttachmentFileKind('', 'index.tsx')).toBe('code');
    expect(inferChatAttachmentFileKind('audio/mpeg', 'x')).toBe('audio');
    expect(inferChatAttachmentFileKind('video/mp4')).toBe('video');
    expect(inferChatAttachmentFileKind('image/png')).toBe('image');
    expect(inferChatAttachmentFileKind('application/octet-stream', 'blob')).toBe('generic');
    expect(inferChatAttachmentMediaType('', 'a.zip')).toBe('document');
    expect(inferChatAttachmentMediaType('', 'a.tsx')).toBe('unknown');
  });

  it('formats sizes (HeroUI: 805 KB, 14.5 MB) and nothing without a size', () => {
    document.documentElement.lang = 'en';
    expect(formatChatAttachmentSize(824120)).toBe('805 KB');
    expect(formatChatAttachmentSize(14.5 * 1024 * 1024)).toBe('14.5 MB');
    expect(formatChatAttachmentSize(undefined)).toBe('');
  });
});

describe('chatAttachmentHtml', () => {
  it('a document is a 64 px file card with icon, name and size', () => {
    document.body.innerHTML = chatAttachmentHtml({ name: 'brief.pdf', size: 2048, mimeType: 'application/pdf' });
    const el = document.querySelector('.chat-attachment');
    expect(el.dataset.variant).toBe('file');
    expect(el.dataset.mediaType).toBe('document');
    expect(el.getBoundingClientRect().height).toBe(64);
    expect(el.querySelector('.chat-attachment__icon svg')).not.toBeNull();
    expect(el.querySelector('.chat-attachment__name').textContent).toBe('brief.pdf');
    expect(el.querySelector('.chat-attachment__size').textContent).toBe('2 KB');
  });

  it('an image with src is a 64 px square thumbnail, name only on hover', () => {
    document.body.dataset.reduceMotion = 'true'; // no fade, read the end state
    document.body.innerHTML = chatAttachmentHtml({ name: 'a.png', mimeType: 'image/png', src: PIXEL });
    const el = document.querySelector('.chat-attachment');
    expect(el.dataset.variant).toBe('media');
    expect(el.querySelector('img.chat-attachment__preview-image').getAttribute('src')).toBe(PIXEL);
    const rect = el.getBoundingClientRect();
    expect([rect.width, rect.height]).toEqual([64, 64]);
    expect(getComputedStyle(el.querySelector('.chat-attachment__info')).opacity).toBe('0');
    el.dataset.hovered = 'true';
    expect(getComputedStyle(el.querySelector('.chat-attachment__info')).opacity).toBe('1');
  });

  it('video previews use a muted video element', () => {
    document.body.innerHTML = chatAttachmentHtml({ name: 'clip.mp4', mimeType: 'video/mp4', src: '/v.mp4' });
    const video = document.querySelector('video.chat-attachment__preview-video');
    expect(video.muted).toBe(true);
    expect(video.getAttribute('src')).toBe('/v.mp4#t=0.1'); // WebKit paints no frame without a time
  });

  it('root is a link with href, a button with open, a div with remove', () => {
    document.body.innerHTML = chatAttachmentHtml({ name: 'a.txt', href: '/api/x', download: true }) + chatAttachmentHtml({ name: 'b.png', open: true, attrs: { 'data-preview': '7' } }) + chatAttachmentHtml({ name: 'c.txt', href: '/x', removable: true, removeAttrs: { 'data-remove-file': 'L1' } });
    const [a, b, c] = document.querySelectorAll('.chat-attachment');
    expect(a.tagName).toBe('A');
    expect(a.getAttribute('download')).toBe('a.txt');
    expect(b.tagName).toBe('BUTTON');
    expect(b.dataset.preview).toBe('7');
    expect(c.tagName).toBe('DIV');
    expect(c.querySelector('.chat-attachment__remove').dataset.removeFile).toBe('L1');
  });

  it('pending shows a spinner, error marks the card invalid and replaces the size', () => {
    document.body.innerHTML = chatAttachmentHtml({ name: 'a.pdf', size: 10, pending: true }) + chatAttachmentHtml({ name: 'b.pdf', size: 10, error: 'Too big' });
    const [a, b] = document.querySelectorAll('.chat-attachment');
    expect(a.dataset.pending).toBe('true');
    expect(a.getAttribute('aria-busy')).toBe('true');
    expect(a.querySelector('.chat-attachment__spinner')).not.toBeNull();
    expect(b.dataset.invalid).toBe('true');
    expect(b.querySelector('.chat-attachment__size').textContent).toBe('Too big');
  });

  it('escapes every text', () => {
    document.body.innerHTML = chatAttachmentHtml({ name: '<img src=x onerror=alert(1)>', src: '"><script>', mimeType: 'image/png' });
    expect(document.body.querySelector('script')).toBeNull();
    expect(document.querySelector('.chat-attachment__name').textContent).toBe('<img src=x onerror=alert(1)>');
  });
});

describe('elements', () => {
  it('createChatAttachment calls onRemove and onOpen', () => {
    const onRemove = vi.fn(), onOpen = vi.fn();
    const removable = createChatAttachment({ name: 'a.pdf', removable: true, onRemove });
    const openable = createChatAttachment({ name: 'b.png', onOpen });
    document.body.append(removable, openable);
    removable.querySelector('.chat-attachment__remove').click();
    openable.click();
    expect(onRemove).toHaveBeenCalledWith(expect.objectContaining({ name: 'a.pdf' }), expect.any(Event));
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(openable.tagName).toBe('BUTTON');
    removable.destroy(); openable.destroy();
  });

  it('the group keeps unchanged rows and removes gone ones', () => {
    const group = createChatAttachmentGroup({ items: [{ id: '1', name: 'a.pdf' }, { id: '2', name: 'b.pdf' }], onRemove: vi.fn() });
    document.body.append(group.el);
    const first = group.el.firstElementChild;
    group.setItems([{ id: '1', name: 'a.pdf' }, { id: '3', name: 'c.pdf', pending: true }]);
    expect(group.el.firstElementChild).toBe(first);
    expect([...group.el.children].map(el => el.querySelector('.chat-attachment__name').textContent)).toEqual(['a.pdf', 'c.pdf']);
    expect(group.el.children[1].dataset.entering).toBe('true');
    expect(group.el.getAttribute('role')).toBe('list');
    group.destroy();
  });

  it('chatAttachmentGroupHtml makes list items', () => {
    document.body.innerHTML = chatAttachmentGroupHtml([{ name: 'a.pdf' }], { label: 'Files' });
    expect(document.querySelector('.chat-attachment-group').getAttribute('aria-label')).toBe('Files');
    expect(document.querySelector('.chat-attachment').getAttribute('role')).toBe('listitem');
  });
});

describe('createChatAttachmentInput', () => {
  it('trigger opens the hidden picker, picks and drops reach onFilesSelected', () => {
    const onFilesSelected = vi.fn();
    const input = createChatAttachmentInput({ onFilesSelected, accept: '.pdf' });
    const trigger = document.createElement('button'), shell = document.createElement('div');
    document.body.append(input.input, trigger, shell);
    expect(getComputedStyle(input.input).display).toBe('none');
    const click = vi.spyOn(input.input, 'click').mockImplementation(() => {});
    input.bindTrigger(trigger);
    trigger.click();
    expect(click).toHaveBeenCalledTimes(1);
    input.bindDropzone(shell);
    const data = new DataTransfer();
    data.items.add(new File(['x'], 'a.pdf', { type: 'application/pdf' }));
    data.items.add(new File(['x'], 'b.exe', { type: '' }));
    shell.dispatchEvent(new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: data }));
    expect(shell.dataset.dropTarget).toBe('true');
    shell.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer: data }));
    expect(onFilesSelected.mock.calls[0][0].map(f => f.name)).toEqual(['a.pdf']);
    input.setDisabled(true);
    trigger.click();
    expect(click).toHaveBeenCalledTimes(1);
    input.destroy();
    expect(input.input.isConnected).toBe(false);
  });
});

describe('folders (ADR 27)', () => {
  const file = (name, size = 3, rel = '') => { const f = new File(['x'.repeat(Math.min(size, 10))], name); Object.defineProperty(f, 'size', { value: size }); if (rel) Object.defineProperty(f, 'webkitRelativePath', { value: rel }); return f; };

  it('shows a folder as one chip: name, then "N Dateien · size", no link', () => {
    const html = chatAttachmentHtml({ name: 'Projekt', mimeType: 'inode/directory', meta: folderMeta(3, 2048) });
    expect(inferChatAttachmentFileKind('inode/directory', 'Projekt.v2')).toBe('folder');
    const el = new DOMParser().parseFromString(html, 'text/html').body.firstElementChild;
    expect(el.tagName).toBe('DIV');
    expect(el.querySelector('.chat-attachment__name').textContent).toBe('Projekt');
    expect(el.querySelector('.chat-attachment__size').textContent).toBe('3 Dateien · 2 KB');
    expect(el.getAttribute('aria-label')).toBe('Projekt, 3 Dateien · 2 KB');
    expect(el.hasAttribute('href')).toBe(false);
    expect(folderMeta(1, 10)).toBe('1 Datei · 10 B');
  });

  it('opens a folder picker with webkitdirectory', () => {
    const picker = createChatAttachmentInput({ directory: true });
    expect(picker.input.webkitdirectory).toBe(true);
    expect(createChatAttachmentInput().input.webkitdirectory).toBe(false);
  });

  it('says so when a picked folder brings no file at all', () => {
    const onEmpty = vi.fn(), onFilesSelected = vi.fn();
    const picker = createChatAttachmentInput({ directory: true, onEmpty, onFilesSelected });
    Object.defineProperty(picker.input, 'files', { value: [] });
    picker.input.dispatchEvent(new Event('change'));
    expect(onEmpty).toHaveBeenCalledTimes(1);
    expect(onFilesSelected).not.toHaveBeenCalled();
  });

  it('groups a picked folder by the first part of the relative path', () => {
    const files = [file('a.txt', 1, 'Projekt/a.txt'), file('b.rs', 1, 'Projekt/src/b.rs'), file('c.txt', 1, 'Anderes/c.txt'), file('lose.txt')];
    const folders = groupPickedFolder(files);
    expect(folders.map(f => f.name)).toEqual(['Projekt', 'Anderes']);
    expect(folders[0].entries.map(e => e.path)).toEqual(['a.txt', 'src/b.rs']);
  });

  it('leaves out litter, secrets and odd paths, and counts them', () => {
    for (const path of ['.git/config', 'a/node_modules/x.js', '.DS_Store', 'a/__MACOSX/x', 'Thumbs.db', '.env', 'app/.env.local']) expect(isSkippedPath(path), path).toBe(true);
    for (const path of ['src/main.rs', 'environment.md', '.gitignore', 'target/debug/x']) expect(isSkippedPath(path), path).toBe(false);
    for (const path of ['', '../x', 'a/../b', '/abs', 'a\\b', 'a//b', 'C:/x', 'a\nb', `${'d/'.repeat(33)}f`]) expect(isPlainPath(path), JSON.stringify(path)).toBe(false);
    expect(isPlainPath('src/Büro ♥/a.rs')).toBe(true);
    // The server's rules, so a path it would refuse is left out here instead of failing the whole upload.
    expect(isPlainPath(`a/${'ä'.repeat(150)}`), 'a part of 300 bytes').toBe(false);
    expect(isPlainPath(`a/${'ä'.repeat(100)}`)).toBe(true);
    expect(isPlainPath('1:/x'), 'only a letter is a drive').toBe(true);
    const checked = prepareFolder({ name: 'P', entries: [
      { path: 'a.txt', file: file('a.txt', 5) }, { path: '.git/HEAD', file: file('HEAD') }, { path: '.env', file: file('.env') },
      { path: 'gross.bin', file: file('gross.bin', FOLDER_LIMITS.file + 1) }, { path: 'x\\y', file: file('y') },
    ] });
    expect(checked).toMatchObject({ size: 5, skipped: 3, tooBig: 1, error: '' });
    expect(checked.entries.map(e => e.path)).toEqual(['a.txt']);
  });

  it('refuses an empty folder, too many files and too much data with a German sentence', () => {
    expect(prepareFolder({ name: 'Leer', entries: [{ path: '.DS_Store', file: file('.DS_Store') }] }).error).toBe('Im Ordner „Leer“ ist keine Datei, die gesendet werden kann.');
    const many = Array.from({ length: FOLDER_LIMITS.files + 1 }, (_, n) => ({ path: `f${n}.txt`, file: file('f', 1) }));
    expect(prepareFolder({ name: 'Viele', entries: many }).error).toBe('Der Ordner „Viele“ hat mehr als 1000 Dateien. Wähle einen kleineren Ordner.');
    const heavy = Array.from({ length: 21 }, (_, n) => ({ path: `f${n}.bin`, file: file('f', 24 * 1024 ** 2) }));
    expect(prepareFolder({ name: 'Schwer', entries: heavy }).error).toBe('Der Ordner „Schwer“ ist größer als 500 MB. Wähle einen kleineren Ordner.');
  });

  it('reads a dropped folder through webkitGetAsEntry, in rounds of 100 until a round comes back empty', async () => {
    const fileEntry = name => ({ isFile: true, isDirectory: false, name, file: ok => ok(file(name)) });
    const dirEntry = (name, children) => ({ isFile: false, isDirectory: true, name, createReader() { let at = 0; return { readEntries(ok) { const round = children.slice(at, at + 100); at += 100; ok(round); } }; } });
    const children = [...Array.from({ length: 230 }, (_, n) => fileEntry(`f${n}.txt`)), dirEntry('sub', [fileEntry('deep.txt')])];
    const root = dirEntry('Projekt', children);
    const plain = file('einzeln.txt');
    const dataTransfer = { items: [
      { kind: 'file', webkitGetAsEntry: () => root, getAsFile: () => file('Projekt') },
      { kind: 'file', webkitGetAsEntry: () => ({ isFile: true, isDirectory: false, name: 'einzeln.txt' }), getAsFile: () => plain },
      { kind: 'string', getAsFile: () => null },
    ], files: [] };
    const { files, folders } = await readDroppedItems(dataTransfer);
    expect(files).toEqual([plain]);
    expect(folders).toHaveLength(1);
    expect(folders[0].name).toBe('Projekt');
    expect(folders[0].entries).toHaveLength(231);
    expect(folders[0].entries.at(-1).path).toBe('sub/deep.txt');
  });

  it('does not walk into node_modules or .git and stops after one file more than a folder may hold', async () => {
    let read = 0;
    const fileEntry = name => ({ isFile: true, isDirectory: false, name, file: ok => { read += 1; ok(file(name)); } });
    const dirEntry = (name, children) => ({ isFile: false, isDirectory: true, name, createReader() { let at = 0; return { readEntries(ok) { const round = children.slice(at, at + 100); at += 100; ok(round); } }; } });
    const heavy = dirEntry('node_modules', Array.from({ length: 5000 }, (_, n) => fileEntry(`x${n}.js`)));
    const root = dirEntry('P', [heavy, dirEntry('.git', [fileEntry('HEAD')]), fileEntry('a.txt'), fileEntry('.env')]);
    const { folders } = await readDroppedItems({ items: [{ kind: 'file', webkitGetAsEntry: () => root, getAsFile: () => null }], files: [] });
    expect(folders[0].entries.map(e => e.path)).toEqual(['a.txt']);
    expect(folders[0].skipped).toBe(3);
    expect(read).toBe(1);
    const flat = dirEntry('Viele', Array.from({ length: 3000 }, (_, n) => fileEntry(`f${n}.txt`)));
    read = 0;
    const many = await readDroppedItems({ items: [{ kind: 'file', webkitGetAsEntry: () => flat, getAsFile: () => null }], files: [] });
    expect(read).toBe(FOLDER_LIMITS.files + 1);
    expect(prepareFolder(many.folders[0]).error).toContain('mehr als 1000 Dateien');
  });

  it('one unreadable subfolder or file does not take the rest along, and it is counted', async () => {
    const fileEntry = name => ({ isFile: true, isDirectory: false, name, file: ok => ok(file(name)) });
    const dirEntry = (name, children) => ({ isFile: false, isDirectory: true, name, createReader() { let at = 0; return { readEntries(ok) { const round = children.slice(at, at + 100); at += 100; ok(round); } }; } });
    const locked = { ...dirEntry('geheim', []), createReader: () => ({ readEntries: (_, no) => no(new DOMException('no', 'NotReadableError')) }) };
    const gone = { ...fileEntry('weg.txt'), file: (_, no) => no(new DOMException('no', 'NotFoundError')) };
    const root = dirEntry('P', [fileEntry('a.txt'), locked, gone, dirEntry('b', [fileEntry('b.txt')]), fileEntry('z.txt')]);
    const drop = entry => readDroppedItems({ items: [{ kind: 'file', webkitGetAsEntry: () => entry, getAsFile: () => null }], files: [] });
    const { folders } = await drop(root);
    expect(folders[0].entries.map(entry => entry.path)).toEqual(['a.txt', 'b/b.txt', 'z.txt']);
    expect(prepareFolder(folders[0])).toMatchObject({ skipped: 2, error: '' });
    expect(prepareFolder((await drop(locked)).folders[0]).error).toContain('keine Datei');
  });

  it('falls back to the plain files without the entry API', async () => {
    const plain = file('a.txt');
    expect(await readDroppedItems({ files: [plain] })).toEqual({ files: [plain], folders: [] });
  });
});
