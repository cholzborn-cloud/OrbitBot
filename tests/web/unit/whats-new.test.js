import './orbi-core.js';
import { afterEach, describe, expect, it } from 'vitest';
import cargo from '../../../Cargo.toml?raw';
import changelog from '../../../docs/CHANGELOG.md?raw';
import { newsList, notesList, openWhatsNew, RELEASE } from '../../../crates/server/assets/core/whats-new.js';

afterEach(() => { document.body.innerHTML = ''; });

describe('the version of the app', () => {
  it('is the one that is built, with the date of its changelog', () => {
    expect(RELEASE.version).toBe(cargo.match(/^version = "([^"]+)"/m)[1]);
    expect(changelog).toContain(`## [${RELEASE.version}] - ${RELEASE.date}`);
  });

  it('opens what is new, one line per point', () => {
    openWhatsNew();
    expect(document.querySelector('.wn h2').textContent).toBe(`Neu in OrbitBot ${RELEASE.version}`);
    expect(document.querySelectorAll('.wn-list li')).toHaveLength(RELEASE.notes.length);
  });

  it('gives every note its own sign, and a check mark where none or an unknown one is named', () => {
    for (const [, , icon] of RELEASE.notes) expect(icon).toBeTruthy();
    document.body.innerHTML = newsList([['A', 'a', 'bell'], ['B', 'b'], ['C', 'c', 'nothing-like-this'], ['D', 'd', 'toString']]);
    expect([...document.querySelectorAll('.wn-sign')].map(el => el.dataset.sign)).toEqual(['bell', 'check', 'check', 'check']);
    expect(notesList([['A', 'a']])).toContain('<svg'); // what the server sends is a pair
  });
});
