import { describe, expect, it } from 'vitest';
import { lang, pickLanguage } from '../../../crates/server/assets/core/i18n.js';

// English is the default; a German browser starts in German; a remembered choice always wins (maintainer, 2026-12-16).
describe('the starting language', () => {
  it('follows the browser when nothing is remembered', () => {
    for (const browser of ['de', 'de-DE', 'de-AT', 'DE-ch']) expect(pickLanguage(null, browser)).toBe('de');
    for (const browser of ['en', 'en-US', 'fr-FR', 'nl', '', undefined, null]) expect(pickLanguage(null, browser)).toBe('en');
  });

  it('keeps a remembered language, whatever the browser says', () => {
    expect(pickLanguage('de', 'en-US')).toBe('de');
    expect(pickLanguage('en', 'de-DE')).toBe('en');
  });

  it('ignores a remembered value that is no language', () => {
    expect(pickLanguage('fr', 'de-DE')).toBe('de');
    expect(pickLanguage('', 'en-GB')).toBe('en');
  });

  it('starts this test browser (de-DE, vitest.config.js) in German and marks the page', () => {
    expect(navigator.language.toLowerCase().startsWith('de')).toBe(true);
    expect(lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
  });
});
