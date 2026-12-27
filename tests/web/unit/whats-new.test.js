import './orbi-core.js';
import { afterEach, describe, expect, it } from 'vitest';
import cargo from '../../../Cargo.toml?raw';
import changelog from '../../../docs/CHANGELOG.md?raw';
import { openWhatsNew, RELEASE } from '../../../crates/server/assets/core/whats-new.js';

afterEach(() => { document.body.innerHTML = ''; });

describe('the version of the app', () => {
  it('is the one that is built, with the date of its changelog', () => {
    expect(RELEASE.version).toBe(cargo.match(/^version = "([^"]+)"/m)[1]);
    expect(changelog).toContain(`## [${RELEASE.version}] - ${RELEASE.date}`);
  });

  it('opens one page per note, moved through by button, dot and arrow keys', () => {
    openWhatsNew();
    const dialog = document.querySelector('.wn');
    expect(dialog.querySelector('h2').textContent).toBe(`Neu in OrbitBot ${RELEASE.version}`);
    expect(dialog.querySelectorAll('.wn-words .wn-pane')).toHaveLength(RELEASE.notes.length);
    const current = () => dialog.querySelector('.wn-dots [aria-current]').getAttribute('aria-label');
    const next = dialog.querySelector('.wn-next'), total = RELEASE.notes.length;
    expect(current()).toBe(`Seite 1 von ${total}`);
    expect(document.activeElement).toBe(next);
    next.click();
    expect(current()).toBe(`Seite 2 von ${total}`);
    next.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    expect(current()).toBe(`Seite 3 von ${total}`);
    next.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true }));
    expect(current()).toBe(`Seite 2 von ${total}`);
    expect([...dialog.querySelectorAll('.wn-words .wn-pane')].map(pane => pane.inert).indexOf(false)).toBe(1);
    dialog.querySelector('.wn-dots [data-page="' + (total - 1) + '"]').click();
    expect(next.textContent).toBe('Los geht’s');
  });

  it('draws the picture a note names, plainly without one, and shows notes of another version', () => {
    openWhatsNew({ version: '9.9.9', notes: [['A', '', 'categories'], ['B', 'b', 'voice'], ['C', 'c', 'bell'], ['D', 'd']] });
    const panes = document.querySelectorAll('.wn-stage .wn-pane');
    expect(panes[0].querySelector('.wn-pic-list')).not.toBeNull();
    expect(panes[1].querySelector('.wn-mic')).not.toBeNull();
    expect(panes[2].querySelector('[data-sign="bell"]')).not.toBeNull();
    expect(panes[3].querySelector('.orbi')).not.toBeNull(); // what the server sends is a pair
    expect(document.querySelector('.wn-next').textContent).toBe('Weiter');
  });
});
