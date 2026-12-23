// The English texts of the handoff line. The language is read once when core/i18n.js loads, so this file asks for English first (language.js).
import { beforeAll, describe, expect, it } from 'vitest';
import { inEnglish } from './language.js';

let mod;
beforeAll(async () => {
  mod = await inEnglish(() => import('../../../crates/server/assets/handoff-line.js'));
});

const names = { ava: 'Ava', bea: 'Bea', cy: 'Cy' };
const ctx = { nameOf: id => names[id] };
const hand = (id, extra = {}) => ({ id, rootId: 1, fromBot: 'ava', toBot: 'bea', say: 'Check the report', brief: 'b', reply: '', state: 'asked', createdAt: new Date(2026, 11, 7, 14, 59).getTime(), ...extra });
const sent = (id, handoff) => ({ id, role: 'sent', handoff });

describe('handoff line in English', () => {
  it('single, fan-out and worker lines', () => {
    expect(mod.lineText(mod.groupHandoffs([sent(1, hand(11))])[0], ctx).main).toBe('Message sent Bea');
    const group = mod.groupHandoffs([sent(1, hand(11)), sent(2, hand(12, { toBot: 'cy', state: 'replied' }))])[0];
    expect(mod.lineText(group, ctx).main).toBe('Message sent Bea and Cy');
    expect(mod.lineText(mod.groupHandoffs([{ id: 5, role: 'peer', handoff: hand(14) }])[0], ctx).main).toBe('Message from Ava');
  });
});
