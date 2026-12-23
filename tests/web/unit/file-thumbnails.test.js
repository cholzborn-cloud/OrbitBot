import { afterEach, expect, it, vi } from 'vitest';
import { fileThumbnailHtml, forgetThumbnails, observeFileThumbnails } from '../../../crates/server/assets/core/file-preview.js';

// One shared cache: a re-render reuses the finished thumbnail or the running job; a failure is tried again.
const csv = id => ({ id, name: `${id}.csv`, size: 20, mediaType: 'text/csv' });
const body = text => new Response(text, { status: 200, headers: { 'content-type': 'text/csv' } });
function mount(files) {
  document.body.innerHTML = `<div class="right"><div id="list">${files.map(fileThumbnailHtml).join('')}</div></div>`;
  return observeFileThumbnails(document.getElementById('list'), files);
}
afterEach(() => { vi.unstubAllGlobals(); document.body.innerHTML = ''; });

it('a re-render reuses the running job and the finished picture instead of fetching again', async () => {
  let release;
  vi.stubGlobal('fetch', vi.fn(() => new Promise(resolve => { release = () => resolve(body('a,b\n1,2')); })));
  const file = csv('reuse');
  const stop = mount([file]);
  await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
  stop(); // the list is rebuilt while the job runs: the job is not cancelled
  const again = mount([file]);
  release();
  await vi.waitFor(() => expect(document.querySelector('.fp-paper td')).not.toBeNull());
  again();
  mount([file]);
  await vi.waitFor(() => expect(document.querySelector('.fp-paper td')).not.toBeNull());
  expect(fetch).toHaveBeenCalledTimes(1);
});

it('a failed thumbnail keeps the type icon and is tried again on the next render', async () => {
  vi.stubGlobal('fetch', vi.fn().mockRejectedValueOnce(new Error('offline')).mockResolvedValue(body('x,y\n3,4')));
  const file = csv('retry');
  const stop = mount([file]);
  await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(document.querySelector('[data-thumbnail="retry"]').dataset.ready).toBeUndefined();
  stop();
  mount([file]);
  await vi.waitFor(() => expect(document.querySelector('.fp-paper td')).not.toBeNull());
  expect(fetch).toHaveBeenCalledTimes(2);
});

it('a deleted file and a file without a picture are not kept: the next render asks again', async () => {
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(body('')).mockResolvedValue(body('p,q\n5,6')));
  const empty = csv('later');
  let stop = mount([empty]);
  await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
  await new Promise(resolve => setTimeout(resolve, 20));
  stop();
  stop = mount([empty]); // nothing to show the first time (an empty file): tried again, now with content
  await vi.waitFor(() => expect(document.querySelector('.fp-paper td')).not.toBeNull());
  stop();
  forgetThumbnails('later'); // the event attachmentDeleted
  mount([empty]);
  await vi.waitFor(() => expect(fetch).toHaveBeenCalledTimes(3));
});
