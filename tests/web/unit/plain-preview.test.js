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
  it('shows a formula as plain letters, never its TeX', () => {
    expect(plainPreview('Die Lösungen sind $x_1=3$ und $x_2=2$.')).toBe('Die Lösungen sind x1=3 und x2=2.');
    expect(plainPreview('$$x=\\frac{-b\\pm\\sqrt{b^2-4ac}}{2a}$$')).toBe('x=(-b± √(b²-4ac))/2a');
    expect(plainPreview('Es gilt $a^2+b^2=c^2$, also $\\alpha \\leq 90$')).toBe('Es gilt a²+b²=c², also α ≤ 90');
    expect(plainPreview('Die Lösungen sind $x1=3$ und $x2=…')).toBe('Die Lösungen sind x1=3 und …');
    expect(plainPreview(`${'Wort '.repeat(20)}und $x=\\frac{5\\pm1}{2}`.slice(0, 120).padEnd(120, '1'))).toBe(`${'Wort '.repeat(20)}und …`);
  });
  it('keeps prices and shell variables', () => {
    expect(plainPreview('Kostet 5 $ oder $10, siehe $HOME')).toBe('Kostet 5 $ oder $10, siehe $HOME');
  });
  it('handles empty input', () => {
    expect(plainPreview('')).toBe('');
    expect(plainPreview(undefined)).toBe('');
  });
  it('keeps the number of a date, one line or several', () => {
    expect(plainPreview('31. Dezember passt mir gut.')).toBe('31. Dezember passt mir gut.');
    expect(plainPreview('3. Januar: A\n7. Januar: B')).toBe('3. Januar: A 7. Januar: B');
  });
});
