import { afterEach, describe, expect, it, vi } from 'vitest';
import { chatSourceHtml, chatSourcesHtml, createChatSource, createChatSources, createChatSourcesList, bindChatSources, domainOf, safeHref } from '../../../crates/server/assets/core/chat-source.js';
import { closeAllPopovers } from '../../../crates/server/assets/core/popover.js';

afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; vi.useRealTimers(); });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };
const SOURCES = [
  { href: 'https://heroui.com', title: 'HeroUI', description: 'UI library' },
  { href: 'https://react.dev', title: 'React' },
  { href: 'https://tailwindcss.com', title: 'Tailwind CSS' },
  { href: 'https://mdn.dev' },
  { title: 'brief.pdf', sourceType: 'document' },
];

describe('chat source chip', () => {
  it('a URL source is a new-tab link chip with the first-letter fallback', () => {
    const el = mount(chatSourceHtml({ href: 'https://www.heroui.com/docs' }));
    expect(el.matches('span.chat-source[data-slot="chat-source"][data-source-type="url"]')).toBe(true);
    const link = el.querySelector('a.chat-source__trigger.chat-source__trigger-link');
    expect(link.target).toBe('_blank');
    expect(link.rel).toBe('noopener noreferrer');
    expect(el.querySelector('.chat-source__title').textContent).toBe('heroui.com');
    expect(el.querySelector('.chat-source__icon-fallback').textContent).toBe('H');
    expect(el.dataset.preview).toBeUndefined(); // no title / description → no preview
  });

  it('a source without href is a plain document chip; no title reads "Source"', () => {
    const el = mount(chatSourceHtml({ title: 'notes.md' }));
    expect(el.dataset.sourceType).toBe('document');
    expect(el.querySelector('a')).toBeNull();
    expect(el.querySelector('svg.chat-source__document-icon')).not.toBeNull();
    expect(mount(chatSourceHtml({})).querySelector('.chat-source__title').textContent).toMatch(/Quelle|Source/);
  });

  it('only https becomes a link, text is escaped, favicons are images with a letter fallback', () => {
    expect(safeHref('javascript:alert(1)')).toBe('');
    expect(mount(chatSourceHtml({ href: 'javascript:alert(1)', title: 'x' })).querySelector('a')).toBeNull();
    expect(domainOf('https://www.a.example/x')).toBe('a.example');
    const el = mount(chatSourceHtml({ href: 'https://a.example', title: '<b>x</b>', faviconUrl: 'https://a.example/f.png' }));
    expect(el.querySelector('b')).toBeNull();
    expect(el.querySelector('img.chat-source__icon').getAttribute('alt')).toBe('');
  });

  it('a broken favicon becomes the first letter', async () => {
    const source = createChatSource({ href: 'https://a.example', title: 'Alpha', faviconUrl: '/does-not-exist.png' });
    document.body.append(source.el);
    await vi.waitFor(() => expect(source.el.querySelector('.chat-source__icon-fallback')?.textContent).toBe('A'));
    source.destroy();
  });
});

describe('hover preview', () => {
  it('opens after the delay on hover, shows domain, title and description, closes on leave', async () => {
    vi.useFakeTimers();
    const source = createChatSource(SOURCES[0]);
    document.body.append(source.el);
    const trigger = source.el.querySelector('.chat-source__trigger');
    trigger.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse' }));
    expect(document.querySelector('.chat-source__preview')).toBeNull();
    vi.advanceTimersByTime(450);
    const preview = document.querySelector('.popover.chat-source__preview');
    expect(preview).not.toBeNull();
    expect(preview.querySelector('.chat-source__preview-domain').textContent).toBe('heroui.com');
    expect(preview.querySelector('.chat-source__preview-title').textContent).toBe('HeroUI');
    expect(preview.querySelector('.chat-source__preview-description').textContent).toBe('UI library');
    expect(trigger.hasAttribute('aria-expanded')).toBe(false);
    trigger.dispatchEvent(new PointerEvent('pointerout', { bubbles: true, relatedTarget: document.body }));
    vi.advanceTimersByTime(400);
    expect(document.querySelector('.chat-source__preview:not([data-exiting])')).toBeNull();
    source.destroy();
  });

  it('opens on keyboard focus and closes with Escape', async () => {
    const source = createChatSource(SOURCES[0]);
    document.body.append(source.el);
    const trigger = source.el.querySelector('.chat-source__trigger');
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    trigger.focus();
    expect(document.querySelector('.chat-source__preview')).not.toBeNull();
    expect(trigger.dataset.focusVisible).toBe('true');
    trigger.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await vi.waitFor(() => expect(document.querySelector('.chat-source__preview:not([data-exiting])')).toBeNull());
    source.destroy();
  });
});

describe('ChatSources', () => {
  it('trigger: heading > button with aria-expanded and aria-controls; stacked favicons and count', () => {
    const group = createChatSources({ sources: SOURCES.slice(0, 3) });
    document.body.append(group.el);
    const trigger = group.el.querySelector('h3.chat-sources__heading > button.chat-sources__trigger');
    expect(trigger.getAttribute('aria-expanded')).toBe('false');
    const content = document.getElementById(trigger.getAttribute('aria-controls'));
    expect(content.classList.contains('chat-sources__content')).toBe(true);
    expect(content.hasAttribute('inert')).toBe(true);
    expect(group.el.querySelectorAll('.chat-sources__favicon').length).toBe(3);
    expect(trigger.textContent).toMatch(/3 (Quellen|sources)/);
  });

  it('click toggles the panel and calls onExpandedChange; controlled mode only reports', () => {
    const onExpandedChange = vi.fn();
    const group = createChatSources({ sources: SOURCES, onExpandedChange });
    document.body.append(group.el);
    group.el.querySelector('.chat-sources__trigger').click();
    expect(group.el.dataset.expanded).toBe('true');
    expect(group.el.querySelector('.chat-sources__trigger').getAttribute('aria-expanded')).toBe('true');
    expect(group.el.querySelector('.chat-sources__content').hasAttribute('inert')).toBe(false);
    expect(onExpandedChange).toHaveBeenLastCalledWith(true);
    const controlled = createChatSources({ sources: SOURCES, isExpanded: false, onExpandedChange });
    document.body.append(controlled.el);
    controlled.el.querySelector('.chat-sources__trigger').click();
    expect(controlled.el.dataset.expanded).toBeUndefined();
    controlled.setExpanded(true);
    expect(controlled.el.dataset.expanded).toBe('true');
  });

  it('maxVisible shows the first sources and a "+N more" chip that toggles; chips stay mounted', () => {
    const onShowAllChange = vi.fn();
    const list = createChatSourcesList({ sources: SOURCES, maxVisible: 3.7, onShowAllChange });
    document.body.append(list.el);
    const chips = [...list.el.querySelectorAll('.chat-source')];
    const first = chips[0];
    expect(chips.filter(chip => chip.hidden).length).toBe(2);
    const toggle = list.el.querySelector('button.chat-sources__toggle');
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(toggle.textContent).toMatch(/^\+2 (weitere|more) (Quellen|sources)$/);
    toggle.click();
    expect(list.el.querySelectorAll('.chat-source[hidden]').length).toBe(0);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    expect(toggle.textContent).toMatch(/Weniger anzeigen|Show less/);
    expect(onShowAllChange).toHaveBeenLastCalledWith(true);
    expect(list.el.querySelector('.chat-source')).toBe(first);
  });

  it('renderToggle names the chip; negative maxVisible counts as 0; no toggle when nothing is hidden', () => {
    const list = createChatSourcesList({ sources: SOURCES, maxVisible: 3, renderToggle: ({ hiddenCount, showAll }) => showAll ? 'Weniger' : `${hiddenCount} weitere Quellen` });
    document.body.append(list.el);
    expect(list.el.querySelector('.chat-sources__toggle').textContent).toBe('2 weitere Quellen');
    expect(mount(chatSourcesHtml({ sources: SOURCES, maxVisible: -2 })).querySelectorAll('.chat-source[hidden]').length).toBe(5);
    expect(mount(chatSourcesHtml({ sources: SOURCES.slice(0, 2), maxVisible: 3 })).querySelector('.chat-sources__toggle')).toBeNull();
  });

  it('bindChatSources wires HTML-string groups and cleans up', () => {
    document.body.innerHTML = `<div id="feed">${chatSourcesHtml({ sources: SOURCES })}</div>`;
    const feed = document.getElementById('feed');
    const off = bindChatSources(feed);
    const trigger = feed.querySelector('.chat-sources__trigger');
    trigger.click();
    expect(feed.querySelector('.chat-sources').dataset.expanded).toBe('true');
    off();
    trigger.click();
    expect(feed.querySelector('.chat-sources').dataset.expanded).toBe('true');
  });
});
