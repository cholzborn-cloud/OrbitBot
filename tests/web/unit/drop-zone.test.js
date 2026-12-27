import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import {
  bindFileDrop, createDropZone, dropZoneHtml, fileFormatIconHtml, fileItemHtml, formatBytes, formatColor, formatFormat, matchesAccept,
} from '../../../crates/server/assets/core/drop-zone.js';
import css from '../../../crates/server/assets/core/drop-zone.css?raw';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';

beforeAll(() => { const style = document.createElement('style'); style.textContent = tokens + css; document.head.append(style); });
afterEach(() => { document.body.innerHTML = ''; document.documentElement.lang = 'de'; });

const file = (name, type, size = 10) => new File([new Uint8Array(size)], name, { type });
const drag = (target, type, files = []) => {
  const data = new DataTransfer();
  for (const f of files) data.items.add(f);
  if (!files.length) data.items.add(file('x.txt', 'text/plain'));
  const event = new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data });
  target.dispatchEvent(event);
  return event;
};

describe('helpers', () => {
  it('matchesAccept understands extensions, wildcards and exact types', () => {
    expect(matchesAccept({ name: 'a.PDF', type: '' }, '.pdf')).toBe(true);
    expect(matchesAccept({ name: 'a.png', type: 'image/png' }, 'image/*')).toBe(true);
    expect(matchesAccept({ name: 'a.txt', type: 'text/plain' }, 'image/*,.pdf')).toBe(false);
    expect(matchesAccept({ name: 'a.txt', type: 'text/plain' }, '')).toBe(true);
  });

  it('formats bytes like HeroUI, with a German comma', () => {
    document.documentElement.lang = 'en';
    expect([formatBytes(500), formatBytes(824120), formatBytes(14.5 * 1024 * 1024), formatBytes(3 * 1024 ** 3)]).toEqual(['500 B', '805 KB', '14.5 MB', '3.0 GB']);
    document.documentElement.lang = 'de';
    expect(formatBytes(2.4 * 1024 * 1024)).toBe('2,4 MB');
    expect(formatBytes(undefined)).toBe('');
  });

  it('derives the badge from the file name', () => {
    expect(formatFormat('Report.final.pdf')).toBe('PDF');
    expect(formatFormat('noext')).toBe('');
    expect([formatColor('PDF'), formatColor('png'), formatColor('DOCX'), formatColor('mp4'), formatColor('zip'), formatColor('xyz')]).toEqual(['red', 'green', 'blue', 'purple', 'orange', 'gray']);
    document.body.innerHTML = fileFormatIconHtml('<b>', 'red');
    expect(document.querySelector('.drop-zone__file-format-icon-badge').textContent).toBe('<B>');
  });
});

describe('markup', () => {
  it('renders the documented parts', () => {
    document.body.innerHTML = dropZoneHtml({ label: 'Drop', description: 'Any', accept: 'image/*', multiple: true });
    for (const part of ['drop-zone', 'drop-zone__area', 'drop-zone__icon', 'drop-zone__label', 'drop-zone__description', 'drop-zone__trigger', 'drop-zone__input', 'drop-zone__file-list']) expect(document.querySelector(`.${part}`), part).not.toBeNull();
    const input = document.querySelector('.drop-zone__input');
    expect(input.accept).toBe('image/*');
    expect(input.multiple).toBe(true);
    expect(getComputedStyle(document.querySelector('.drop-zone__area')).borderStyle).toBe('dashed');
  });

  it('file rows show status, progress and the right triggers', () => {
    document.body.innerHTML = [
      fileItemHtml({ id: 'a', name: 'a.pdf', size: 2048, status: 'uploading', progress: 40 }),
      fileItemHtml({ id: 'b', name: 'b.png', size: 2048, status: 'complete' }),
      fileItemHtml({ id: 'c', name: '<c>.mp4', size: 2048, status: 'failed' }),
      fileItemHtml({ id: 'd', name: 'd.mp4', status: 'uploading', progress: 68 }, { compact: true }),
    ].join('');
    const [a, b, c, d] = document.querySelectorAll('.drop-zone__file-item');
    expect(a.dataset.status).toBe('uploading');
    expect(a.querySelector('[role="progressbar"]').getAttribute('aria-valuenow')).toBe('40');
    expect(b.querySelector('[role="progressbar"]').getAttribute('aria-valuenow')).toBe('100');
    expect(c.querySelector('[data-retry-file="c"]')).not.toBeNull();
    expect(c.querySelector('.drop-zone__file-name').textContent).toBe('<c>.mp4');
    expect(getComputedStyle(c).borderColor).not.toBe(getComputedStyle(a).borderColor);
    expect(d.querySelector('[role="progressbar"]')).toBeNull();
    expect(d.textContent).toContain('68\u00a0%');
    expect(a.querySelector('[data-remove-file="a"]').getAttribute('aria-label')).toContain('a.pdf');
  });
});

describe('createDropZone', () => {
  it('drag over the area sets data-drop-target, drop delivers accepted files', () => {
    const onDrop = vi.fn(), onReject = vi.fn();
    const zone = createDropZone({ accept: 'image/*', multiple: true, onDrop, onReject });
    document.body.append(zone.el);
    expect(drag(zone.area, 'dragenter').defaultPrevented).toBe(true);
    expect(zone.area.dataset.dropTarget).toBe('true');
    drag(zone.area, 'drop', [file('a.png', 'image/png'), file('b.txt', 'text/plain')]);
    expect(zone.area.dataset.dropTarget).toBeUndefined();
    expect(onDrop.mock.calls[0][0].map(f => f.name)).toEqual(['a.png']);
    expect(onReject).toHaveBeenCalledWith([expect.objectContaining({ name: 'b.txt' })], 'type');
  });

  it('rejects files over maxSize and extra files when not multiple', () => {
    const onDrop = vi.fn(), onReject = vi.fn();
    const zone = createDropZone({ maxSize: 50, onDrop, onReject });
    document.body.append(zone.el);
    drag(zone.area, 'drop', [file('big.bin', '', 100), file('a.bin', '', 10), file('b.bin', '', 10)]);
    expect(onReject).toHaveBeenCalledWith([expect.objectContaining({ name: 'big.bin' })], 'size');
    expect(onReject).toHaveBeenCalledWith([expect.objectContaining({ name: 'b.bin' })], 'count');
    expect(onDrop.mock.calls[0][0].map(f => f.name)).toEqual(['a.bin']);
  });

  it('dragleave of nested children keeps the target until the last leave', () => {
    const zone = createDropZone({});
    document.body.append(zone.el);
    drag(zone.area, 'dragenter'); drag(zone.area.querySelector('.drop-zone__label'), 'dragenter');
    drag(zone.area, 'dragleave');
    expect(zone.area.dataset.dropTarget).toBe('true');
    drag(zone.area, 'dragleave');
    expect(zone.area.dataset.dropTarget).toBeUndefined();
  });

  it('the trigger opens the picker; disabled blocks picker and drop', () => {
    const zone = createDropZone({ onDrop: vi.fn() });
    document.body.append(zone.el);
    const click = vi.spyOn(zone.input, 'click').mockImplementation(() => {});
    zone.el.querySelector('.drop-zone__trigger').click();
    expect(click).toHaveBeenCalledTimes(1);
    zone.setDisabled(true);
    expect(zone.area.dataset.disabled).toBe('true');
    expect(zone.el.querySelector('.drop-zone__trigger').disabled).toBe(true);
    zone.open();
    expect(click).toHaveBeenCalledTimes(1);
    drag(zone.area, 'dragenter');
    expect(zone.area.dataset.dropTarget).toBeUndefined();
  });

  it('without a trigger the area is a keyboard button', () => {
    const zone = createDropZone({ trigger: false, label: 'Drop here' });
    document.body.append(zone.el);
    const click = vi.spyOn(zone.input, 'click').mockImplementation(() => {});
    expect(zone.area.getAttribute('role')).toBe('button');
    expect(zone.area.getAttribute('aria-label')).toBe('Drop here');
    zone.area.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    zone.area.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    expect(click).toHaveBeenCalledTimes(2);
  });

  it('picked files go through the same filters', () => {
    const onDrop = vi.fn(), onSelect = vi.fn();
    const zone = createDropZone({ accept: '.pdf', onDrop, onSelect });
    document.body.append(zone.el);
    const data = new DataTransfer(); data.items.add(file('a.pdf', 'application/pdf'));
    zone.input.files = data.files;
    zone.input.dispatchEvent(new Event('change'));
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onDrop.mock.calls[0][0][0].name).toBe('a.pdf');
  });

  it('setFiles updates rows in place and remove / retry call back with the id', () => {
    document.documentElement.dataset.motion = 'reduce';
    const onRemove = vi.fn(), onRetry = vi.fn();
    const zone = createDropZone({ area: false, files: [{ id: '1', name: 'a.pdf', status: 'uploading', progress: 10 }], onRemove, onRetry });
    document.body.append(zone.el);
    zone.setFiles([{ id: '1', name: 'a.pdf', status: 'failed' }, { id: '2', name: 'b.png', status: 'complete' }]);
    expect([...zone.list.children].map(row => row.dataset.status)).toEqual(['failed', 'complete']);
    zone.list.querySelector('[data-retry-file="1"]').click();
    zone.list.querySelector('[data-remove-file="2"]').click();
    expect(onRetry).toHaveBeenCalledWith('1');
    expect(onRemove).toHaveBeenCalledWith('2');
    zone.setFiles([{ id: '2', name: 'b.png', status: 'complete' }]);
    expect(zone.list.children.length).toBe(1);
    delete document.documentElement.dataset.motion;
  });
});

describe('bindFileDrop', () => {
  it('ignores drags without files and cleans up', () => {
    const target = document.createElement('div'), onDrop = vi.fn();
    document.body.append(target);
    const off = bindFileDrop(target, { onDrop });
    const text = new DragEvent('dragenter', { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() });
    target.dispatchEvent(text);
    expect(target.dataset.dropTarget).toBeUndefined();
    drag(target, 'dragenter');
    expect(target.dataset.dropTarget).toBe('true');
    off();
    expect(target.dataset.dropTarget).toBeUndefined();
    drag(target, 'drop', [file('a.txt', 'text/plain')]);
    expect(onDrop).not.toHaveBeenCalled();
  });
});
