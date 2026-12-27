import { describe, expect, it } from 'vitest';
import { macMoveRows } from '../../../crates/server/assets/core/mac-moves.js';

const move = { id: 'a1', orbi: 'Mira', name: 'film.mp4', size: 1_500_000_000, state: 'failed', note: 'Voll.' };
const acts = row => row.actions.map(([act]) => act);

describe('files not on the Mac yet', () => {
  it('a living Orbi can try again or cancel, never delete', () => {
    const [row] = macMoveRows([move]);
    expect(row.text).toEqual(['Mira · 1.5 GB', 'Voll.']);
    expect(acts(row)).toEqual(['retry', 'cancel']);
  });
  it('a deleted Orbi can be saved or deleted', () => {
    const [row] = macMoveRows([{ ...move, orbi: null }]);
    expect(acts(row)).toEqual(['retry', 'delete']);
  });
  it('nothing to show without a list', () => {
    expect(macMoveRows(undefined)).toEqual([]);
  });
});
