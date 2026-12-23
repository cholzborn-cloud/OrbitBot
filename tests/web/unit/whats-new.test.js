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

  it('opens what is new, one line per point', () => {
    openWhatsNew();
    expect(document.querySelector('.wn h2').textContent).toBe(`Neu in OrbitBot ${RELEASE.version}`);
    expect(document.querySelectorAll('.wn-list li')).toHaveLength(RELEASE.notes.length);
  });
});
