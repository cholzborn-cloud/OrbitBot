import { afterEach, expect, it, vi } from 'vitest';
import { uploadFile, uploadName } from '../../../crates/server/assets/core/composer-text.js';

afterEach(() => vi.unstubAllGlobals());

it('a long or odd file name is made one the server takes', () => {
  const long = uploadName(`${'ü'.repeat(230)}.pdf`);
  expect([...long]).toHaveLength(200);
  expect(long.endsWith('….pdf')).toBe(true);
  expect(uploadName('a\\b\n.txt')).toBe('a_b_.txt');
  expect(uploadName('Übersicht (1).png')).toBe('Übersicht (1).png');
});

/** A request the test drives by hand. */
function fakeRequest() {
  const made = [];
  vi.stubGlobal('XMLHttpRequest', class extends EventTarget {
    upload = new EventTarget(); aborted = false;
    constructor() { super(); made.push(this); }
    open() {} setRequestHeader() {} send() {}
    abort() { this.aborted = true; }
  });
  return made;
}
const answer = (request, status, body) => { Object.assign(request, { status, responseText: JSON.stringify(body) }); request.dispatchEvent(new Event('load')); };

it('a cancel on the way stops the upload', async () => {
  const made = fakeRequest(), control = new AbortController();
  const upload = uploadFile('/x', 'a', 'text/plain', { signal: control.signal });
  control.abort();
  await expect(upload).rejects.toMatchObject({ name: 'AbortError' });
  expect(made[0].aborted).toBe(true);
});

it('a cancel after the last byte hands over the file the server still stored', async () => {
  const made = fakeRequest(), control = new AbortController(), onLate = vi.fn();
  const upload = uploadFile('/x', 'a', 'text/plain', { signal: control.signal, onLate });
  made[0].upload.dispatchEvent(new Event('load'));
  control.abort();
  await expect(upload).rejects.toMatchObject({ name: 'AbortError' });
  expect(made[0].aborted).toBe(false);
  answer(made[0], 201, { id: 'a1' });
  expect(onLate).toHaveBeenCalledWith({ id: 'a1' });
});

it('an answer comes through, a refusal too', async () => {
  const made = fakeRequest(), good = uploadFile('/x', 'a', 'text/plain'), bad = uploadFile('/x', 'a', 'text/plain');
  answer(made[0], 201, { id: 'a1' }); answer(made[1], 413, { code: 'too_large' });
  expect(await good).toEqual({ response: { ok: true, status: 201 }, result: { id: 'a1' } });
  expect(await bad).toEqual({ response: { ok: false, status: 413 }, result: { code: 'too_large' } });
});
