import { describe, expect, it } from 'vitest';
import { germanError, isReplacedDraft } from '../../../crates/server/assets/core/ui.js';

describe('replaced draft cards', () => {
  it('hides only a draft card whose status is replaced', () => {
    expect(isReplacedDraft({ card: { kind: 'draft', status: 'replaced' } })).toBe(true);
    for (const status of ['draft', 'sending', 'sent', 'discarded', 'error']) expect(isReplacedDraft({ card: { kind: 'draft', status } })).toBe(false);
    expect(isReplacedDraft({ card: { kind: 'question', status: 'replaced' } })).toBe(false);
    expect(isReplacedDraft({ text: 'hi' })).toBe(false);
  });
});

describe('why a draft did not go out', () => {
  // The texts and codes of outbound.rs and plugins.rs, as send_draft puts them on the card. In English: draft-reason-en.test.js.
  const reason = (message, code) => germanError({ message, code }, 'NOCHMAL');

  it('an unclear send never says "try again", also on a card without a code', () => {
    const text = 'Unklar, ob gesendet. Schau erst in deinen Gesendet-Ordner, bevor du es noch einmal sendest.';
    expect(reason(text, 'send_unclear')).toBe(text);
    expect(reason(text)).toBe(text);
  });

  it('without a mail account it says to connect one, for another app it does not', () => {
    expect(reason('No connected mail account can send this draft', 'no_sender')).toContain('Verbinde Gmail oder Outlook unter Einstellungen → Plugins');
    const other = reason('No connected plugin can send this WhatsApp draft yet', 'no_sender');
    expect(other).toContain('Kopiere den Text');
    expect(other).not.toContain('Mail');
  });

  it('an action that takes one file is not said to take none', () => {
    const code = 'draft_attachments_unsupported';
    expect(reason('Diese Aktion kann nur eine Datei senden', code)).toBe('Diese Aktion kann nur eine Datei senden. Entferne die übrigen und sende noch einmal.');
    expect(reason('Diese Aktion kann keine Anhänge senden', code)).toMatch(/^Diese Aktion kann keine Anhänge senden\. Entferne die Dateien/);
  });
});
