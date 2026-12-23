import { describe, expect, it } from 'vitest';
import { isReplacedDraft } from '../../../crates/server/assets/core/ui.js';

describe('replaced draft cards', () => {
  it('hides only a draft card whose status is replaced', () => {
    expect(isReplacedDraft({ card: { kind: 'draft', status: 'replaced' } })).toBe(true);
    for (const status of ['draft', 'sending', 'sent', 'discarded', 'error']) expect(isReplacedDraft({ card: { kind: 'draft', status } })).toBe(false);
    expect(isReplacedDraft({ card: { kind: 'question', status: 'replaced' } })).toBe(false);
    expect(isReplacedDraft({ text: 'hi' })).toBe(false);
  });
});
