import { afterEach, describe, expect, it } from 'vitest';
import { frontMatterAsCode, markdownHtml } from '../../../crates/server/assets/core/markdown.js';

// A Brain note read in the settings (Einstellungen → Wissen → Brain → Notizen ansehen) is shown as Markdown.
afterEach(() => { document.body.innerHTML = ''; });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };

describe('a Brain note with front matter', () => {
  const note = '---\ntags: [orbit]\nstatus: aktiv\n---\n# Plan\n\nText.\n';

  it('as plain Markdown the keys run into the text like a paragraph', () => {
    const el = mount(markdownHtml(note));
    expect(el.querySelector('.code-block')).toBeNull();
    expect(el.querySelector('p').textContent).toContain('status: aktiv');
  });

  it('shows the front matter as a YAML block and the rest as Markdown', () => {
    const el = mount(markdownHtml(frontMatterAsCode(note)));
    expect(el.querySelectorAll('hr, p')).toHaveLength(1); // only "Text."
    expect(el.querySelector('.code-block').dataset.language).toBe('yaml');
    expect(el.querySelector('.code-block').textContent).toContain('status: aktiv');
    expect(el.querySelector('h1').textContent).toBe('Plan');
  });

  it('leaves text without front matter and a later rule alone', () => {
    for (const text of ['# Plan\n\nText.', 'Text\n\n---\nmehr', '---\nnie geschlossen']) expect(frontMatterAsCode(text)).toBe(text);
    expect(frontMatterAsCode('---\r\na: 1\r\n---\r\nText')).toBe('```yaml\na: 1\n```\n\nText');
  });
});
