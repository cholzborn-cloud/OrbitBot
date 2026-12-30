import { afterEach, describe, expect, it } from 'vitest';
import prelude from '../../../crates/server/assets/preview-prelude.js?raw';
import { CSV_MAX_COLUMNS, CSV_MAX_ROWS, csvRows, decodeText, fileSizeLabel, fillPreview, prettyJson, previewKind } from '../../../crates/server/assets/core/file-preview.js';

afterEach(() => { document.body.innerHTML = ''; });

describe('previewKind', () => {
  const kind = (name, mediaType = 'application/octet-stream') => previewKind({ name, mediaType });
  it('the media type counts first, then the extension', () => {
    expect(kind('a.bin', 'image/gif')).toBe('image');
    expect(kind('a.heic')).toBe('image');
    expect(kind('logo.svg', 'image/svg+xml')).toBe('image');
    expect(kind('a.pdf', 'application/pdf')).toBe('pdf');
    expect(kind('a.pdf')).toBe('none'); // the server would send this one as a download, not into the frame
    expect(previewKind({ name: 'a.pdf' })).toBe('pdf');
    expect(kind('a.mov', 'video/quicktime')).toBe('video');
    expect(kind('a.m4a')).toBe('audio');
    expect(kind('notes.md', 'text/plain')).toBe('markdown');
    expect(kind('t.csv', 'text/csv')).toBe('csv');
    expect(kind('t.tsv')).toBe('tsv');
    expect(kind('d.json', 'application/json')).toBe('json');
    expect(kind('p.html', 'text/html')).toBe('html');
    expect(kind('main.rs')).toBe('text');
    expect(kind('x.txt', 'text/plain')).toBe('text');
  });
  it('office and iWork files are their own kind, unknown files have none', () => {
    for (const name of ['a.docx', 'a.xlsx', 'a.pptx', 'a.pages', 'a.numbers', 'a.key', 'a.rtf']) expect(kind(name)).toBe('office');
    expect(kind('a.zip', 'application/zip')).toBe('none');
    expect(kind('noext')).toBe('none');
  });
});

describe('csvRows', () => {
  it('reads quoted fields, doubled quotes and line breaks inside quotes', () => {
    const { rows, cut } = csvRows('a,b\r\n"x, y","say ""hi"""\n"two\nlines",z\n');
    expect(rows).toEqual([['a', 'b'], ['x, y', 'say "hi"'], ['two\nlines', 'z']]);
    expect(cut).toBe(false);
  });
  it('supports other separators and skips blank lines', () => {
    expect(csvRows('a\tb\n\n1\t2', '\t').rows).toEqual([['a', 'b'], ['1', '2']]);
  });
  it('caps rows and columns and says so', () => {
    const many = Array.from({ length: CSV_MAX_ROWS + 5 }, (_, i) => `r${i}`).join('\n');
    const rows = csvRows(many);
    expect(rows.rows).toHaveLength(CSV_MAX_ROWS);
    expect(rows.cut).toBe(true);
    const wide = csvRows(Array.from({ length: CSV_MAX_COLUMNS + 10 }, (_, i) => i).join(','));
    expect(wide.rows[0]).toHaveLength(CSV_MAX_COLUMNS);
    expect(wide.cut).toBe(true);
  });
});

describe('prettyJson', () => {
  it('indents valid JSON and leaves broken or cut-off text as it is', () => {
    expect(prettyJson('{"a":[1,2]}')).toBe('{\n  "a": [\n    1,\n    2\n  ]\n}');
    expect(prettyJson('{"a":[1,')).toBe('{"a":[1,');
  });
});

describe('fileSizeLabel', () => {
  afterEach(() => { document.documentElement.lang = 'de'; });
  it('writes bytes, KB and MB', () => {
    expect(fileSizeLabel(10)).toBe('10 B');
    expect(fileSizeLabel(2048)).toBe('2 KB');
  });
  it('writes the decimal mark of the UI language, like the chat bubble of the same file', () => {
    document.documentElement.lang = 'de';
    expect(fileSizeLabel(18559795)).toBe('17,7 MB');
    document.documentElement.lang = 'en';
    expect(fileSizeLabel(18559795)).toBe('17.7 MB');
  });
});

describe('fillPreview is safe', () => {
  it('Markdown never brings a script or an event handler into the page', async () => {
    const text = '# Titel\n\n<script>window.__pwn = 1</script>\n\n<img src=x onerror="window.__pwn = 2">\n\n[x](javascript:window.__pwn=3)';
    const original = globalThis.fetch;
    globalThis.fetch = async () => new Response(text);
    try {
      const box = document.body.appendChild(document.createElement('div'));
      await fillPreview(box, { id: 'a', name: 'n.md', mediaType: 'text/markdown', size: text.length });
      expect(box.querySelector('script')).toBeNull();
      expect(box.querySelector('[onerror]')).toBeNull();
      expect(box.innerHTML).not.toMatch(/href="javascript:/i);
      expect(box.querySelector('h1')?.textContent).toBe('Titel');
      await new Promise(resolve => setTimeout(resolve, 50));
      expect(window.__pwn).toBeUndefined();
    } finally { globalThis.fetch = original; }
  });
  it('HTML runs only in a sealed-off frame of its own, never as an element of this page', async () => {
    const html = '<p>hi</p><script>window.__pwn = 4</script>';
    const original = globalThis.fetch;
    globalThis.fetch = async () => new Response(html);
    const page = {};
    try {
      const box = document.body.appendChild(document.createElement('div'));
      await fillPreview(box, { id: 'b', name: 'p.html', mediaType: 'text/html', size: html.length }, { page });
      const frame = box.querySelector('iframe');
      expect(frame.getAttribute('sandbox')).toBe('allow-forms allow-scripts allow-pointer-lock');
      expect(frame.getAttribute('src')).toBe('/api/attachments/b/preview');
      expect(frame.hasAttribute('allow')).toBe(false);
      expect(box.querySelector('script, p')).toBeNull();
      page.running.stop();
      expect(box.querySelector('iframe')).toBeNull();
      expect(window.__pwn).toBeUndefined();
    } finally { globalThis.fetch = original; page.running?.stop(); }
  });
  it('a form reaches the submit handler of the page inside that frame', async () => {
    const page = {}, box = document.body.appendChild(document.createElement('div'));
    await fillPreview(box, { id: 'f', name: 'p.html', mediaType: 'text/html', size: 5 }, { page });
    const sandbox = box.querySelector('iframe').getAttribute('sandbox');
    page.running.stop();
    const heard = new Promise(done => { addEventListener('message', event => { if (event.data === 'submit') done(true); }); setTimeout(() => done(false), 2000); });
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', sandbox);
    frame.srcdoc = `<form onsubmit="event.preventDefault();parent.postMessage('submit','*')"><button id="go"></button></form><script>go.click()</script>`;
    document.body.append(frame);
    expect(await heard).toBe(true);
  });
  it('a link to elsewhere stays in the page and is told as missing; one within the page or with its own handler is not', async () => {
    const words = [], frame = document.createElement('iframe');
    addEventListener('message', event => { if (event.source === frame.contentWindow && event.ports[0]) event.ports[0].onmessage = ({ data }) => words.push(data); });
    frame.setAttribute('sandbox', 'allow-scripts');
    const run = ids => { frame.srcdoc = `<script>${prelude}</script><a id="out" href="http://127.0.0.1:9/">a</a><a id="down" href="#x">b</a><a id="own" href="http://127.0.0.1:9/" onclick="event.preventDefault()">c</a><p id="x"></p><script>for(const id of ${JSON.stringify(ids)})document.getElementById(id).click()</script>`; };
    run(['down', 'own']);
    document.body.append(frame);
    await new Promise(resolve => setTimeout(resolve, 500));
    expect(words).toEqual([]);
    run(['out', 'out']);
    await expect.poll(() => words).toEqual(['missing', 'missing']);
  });
  it('an office file is a card with no frame in the browser', async () => {
    const box = document.body.appendChild(document.createElement('div'));
    await fillPreview(box, { id: 'c', name: 'a.docx', mediaType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document', size: 5 });
    expect(box.querySelector('.fp-card')).not.toBeNull();
    expect(box.querySelector('iframe, img')).toBeNull();
  });
  it('the Mac thumbnail is asked only for a known office extension, and a message ending in a dot gets no second one', async () => {
    const box = document.body.appendChild(document.createElement('div'));
    let asked = 0;
    await fillPreview(box, { id: 'd', name: 'odd', mediaType: 'application/rtf', size: 5 }, { thumbnail: async () => { asked++; return 'data:image/png;base64,AA=='; } });
    expect(asked).toBe(0);
    expect(box.querySelector('.fp-card')).not.toBeNull();
    await fillPreview(box, { id: 'e', name: 'a.docx', mediaType: 'x/y', size: 5 }, { thumbnail: async () => { throw 'Die App kann die Datei nicht laden.'; } });
    expect(box.querySelector('.fp-card').textContent).toContain('laden.');
    expect(box.querySelector('.fp-card').textContent).not.toContain('..');
  });
});

describe('the PDF preview', () => {
  const pdf = { id: 'p', name: 'a.pdf', mediaType: 'application/pdf', size: 5 };
  it('offers a new tab in the browser, not in the Mac app, whose browser is not signed in', async () => {
    const box = document.body.appendChild(document.createElement('div'));
    await fillPreview(box, pdf);
    expect(box.querySelector('a[target="_blank"]')).not.toBeNull();
    await fillPreview(box, pdf, { thumbnail: async () => '' });
    expect(box.querySelector('iframe')).not.toBeNull();
    expect(box.querySelector('a')).toBeNull();
  });
});

describe('decodeText', () => {
  const bytes = (...values) => new Uint8Array(values).buffer;
  const utf8 = text => new TextEncoder().encode(text);
  it('reads UTF-8 with and without a mark, UTF-16 with one, and Windows-1252 as Excel saves it', () => {
    expect(decodeText(utf8('Müller;Köln').buffer)).toBe('Müller;Köln');
    expect(decodeText(utf8('\uFEFFMüller').buffer)).toBe('Müller');
    expect(decodeText(bytes(0x4d, 0xfc, 0x6c, 0x6c, 0x65, 0x72, 0x3b, 0x80))).toBe('Müller;€');
    expect(decodeText(bytes(0xff, 0xfe, 0x4d, 0, 0xfc, 0))).toBe('Mü');
    expect(decodeText(bytes(0xfe, 0xff, 0, 0x4d, 0, 0xfc))).toBe('Mü');
    expect(decodeText(bytes())).toBe('');
  });
  it('a UTF-8 text cut in the middle of a letter stays UTF-8', () => {
    expect(decodeText(utf8('Köln Mü').slice(0, -1).buffer)).toBe('Köln M');
  });
  it('the preview window reads through it', async () => {
    const real = window.fetch;
    window.fetch = async () => new Response(new Uint8Array([0x4d, 0xfc, 0x3b, 0x31]));
    try {
      const box = document.body.appendChild(document.createElement('div'));
      await fillPreview(box, { id: 'c', name: 'a.csv', mediaType: 'text/csv', size: 4 });
      expect(box.querySelector('th').textContent).toBe('Mü');
    } finally { window.fetch = real; }
  });
});
