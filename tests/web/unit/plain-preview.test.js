import { describe, expect, it } from 'vitest';
import { plainPreview } from '../../../crates/server/assets/core/markdown.js';

describe('plainPreview', () => {
  it('strips headings, emphasis, code, list markers and links to one plain line', () => {
    expect(plainPreview('### Ergebnis\n\nZwei **Summen** mit `code`:\n- eins\n- [Link](https://x.de)\n1. zwei')).toBe('Ergebnis Zwei Summen mit code: eins Link zwei');
  });
  it('shows a file link only by its name, also with spaces in the path', () => {
    expect(plainPreview('Steht in [Notiz.md](datei:/Users/jemand/Second Brain/Notiz.md).')).toBe('Steht in Notiz.md.');
  });
  it('keeps ordinary text, snake_case and a lone star', () => {
    expect(plainPreview('Datei my_file_name.txt, 3 * 4')).toBe('Datei my_file_name.txt, 3 * 4');
  });
  it('handles empty input', () => {
    expect(plainPreview('')).toBe('');
    expect(plainPreview(undefined)).toBe('');
  });
});
