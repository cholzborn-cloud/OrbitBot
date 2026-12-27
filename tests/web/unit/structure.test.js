import { describe, expect, it } from 'vitest';

// One implementation per building block (maintainer order 2026-11-30): the files below must not grow a second copy.
const sources = import.meta.glob('../../../crates/server/assets/**/*.js', { query: '?raw', import: 'default', eager: true });
const own = Object.entries(sources).filter(([file]) => !/orbicore|novnc/.test(file)).map(([file, text]) => [file.replace(/^.*assets\//, ''), text]);

describe('removed things stay removed', () => {
  it('the Pi program is gone from the web UI', () => {
    for (const [file, text] of own) {
      expect(text, file).not.toMatch(/openrouter/i);
      expect(text, file).not.toMatch(/['"]pi['"]\s*[:,\]]|\bpi:\s*[{'"]/);
    }
  });

  it('no personal name is hard-coded', () => {
    for (const [file, text] of own) expect(text, file).not.toContain(['Con', 'sti'].join(''));
  });

  it('the task dialog and its window event are gone', () => {
    for (const [file, text] of own) {
      expect(text, file).not.toContain('orbit:open-task');
      expect(text, file).not.toContain('openTask');
      expect(text, file).not.toMatch(/bots\/[^`'"]*\/task`/);
    }
  });

  it('the panel tabs have no slider of their own (core/slider.js moves every slider)', () => {
    for (const [file, text] of own) {
      if (file === 'core/slider.js') continue;
      expect(text, file).not.toContain('oo-slider');
      expect(text, file).not.toContain('moveSlider');
    }
  });
});

describe('one dialog, one confirmation', () => {
  it('only core/ui.js builds a dialog layer or a confirmation (search.js is the command palette, not a dialog)', () => {
    for (const [file, text] of own) {
      if (file === 'core/ui.js' || file === 'search.js') continue;
      expect(text, file).not.toMatch(/className\s*=\s*[`'"]modal/);
      expect(text, file).not.toMatch(/class="modal[ "]/);
      expect(text, file).not.toMatch(/\bdialog\(['"#.\w]/); // the old dialog(target, open) toggle
    }
  });
});

describe('takeover comes from the server', () => {
  it('orbis.js has no client-only takeover variable', () => {
    const text = own.find(([file]) => file === 'orbis.js')[1];
    expect(text).not.toContain('takeoverBot');
    expect(text).toContain('bot.takeover');
  });
});

describe('search settings entries', () => {
  it('every entry points at a final settings page', () => {
    const FINAL = ['general', 'appearance', 'profile', 'knowledge', 'programs', 'providers', 'workspace', 'skills', 'usage', 'security', 'vault'];
    const block = own.find(([file]) => file === 'search.js')[1].match(/const SETTINGS = \[([\s\S]*?)\n\];/)[1];
    // An entry starts with its title, plain or bilingual (`t('Allgemein', 'General')`), then the page.
    const pages = [...block.matchAll(/^\s*\[(?:'[^']*'|t\('[^']*', '[^']*'\)), '([a-z]+)',/gm)].map(match => match[1]);
    expect(pages.length).toBeGreaterThan(15);
    for (const page of pages) expect(FINAL).toContain(page);
    expect(block).not.toContain('Standardmodell');
  });
});

describe('every menu folds out the same way', () => {
  // Where a menu or choice list may be written: these fold through core/popover.js (openPopover, foldPanel; core/ui.js
  // placePop) and are opened one by one in tests/web/e2e/menu-motion.spec.js. A list built anywhere else would jump.
  const SHARED = ['core/cell-select.js', 'core/command.js', 'core/context-menu.js', 'core/emoji-picker.js', 'core/model-selector.js', 'core/popover.js', 'core/ui.js'];
  const code = text => text.split('\n').filter(line => !/^\s*(\/\/|\/?\*)/.test(line)).join('\n');

  it('no menu, list box or popover is built by hand, and no native select', () => {
    for (const [file, text] of own) {
      if (SHARED.includes(file)) continue;
      const body = code(text).replace(/<div class="chat-mentions popover-in-place"[^>]*>/, '');
      expect(body, `${file}: use openPopover / openContextMenu / dropdownHtml`).not.toMatch(/role=\\?["'](menu|listbox)["']|['"]role['"],\s*['"](menu|listbox)['"]|role: ['"](menu|listbox)['"]/);
      expect(body, `${file}: a popover of its own`).not.toMatch(/(className\s*=\s*|class=)[`'"](?:[^`'"]*\s)?popover[\s`'"]|showPopover\(|\spopover(=|\s*>)/);
      expect(body, `${file}: <select> and <datalist> do not move (dropdownHtml does)`).not.toMatch(/<(select|datalist)[\s>]|createElement\(['"](select|datalist)['"]\)/);
    }
  });

  it('the mention list, the one list that stands in the page, folds with foldPanel', () => {
    const chat = own.find(([file]) => file === 'chat.js')[1];
    expect(chat).toContain('class="chat-mentions popover-in-place"');
    expect(chat).not.toMatch(/(chatMentions'\)|\bbox)\.hidden = (true|false)/);
  });
});
