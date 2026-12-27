import { describe, expect, it } from 'vitest';
import { switchSaves } from '../../../crates/server/assets/core/cell-switch.js';

/** A save that waits until the test answers it. */
function server() {
  const sent = [];
  const save = on => new Promise((done, fail) => sent.push({ on, done, fail }));
  return { sent, save };
}
const tick = () => new Promise(resolve => setTimeout(resolve));

describe('switches that save', () => {
  it('sends one after another, only the last press counts', async () => {
    const saves = switchSaves(), { sent, save } = server();
    const first = saves.set('a', true, save);
    saves.set('a', false, save);
    saves.set('a', true, save);
    saves.set('a', false, save);
    expect(saves.wanted('a')).toBe(false);
    expect(sent.map(call => call.on)).toEqual([true]);
    sent[0].done(); await tick();
    expect(sent.map(call => call.on)).toEqual([true, false]);
    sent[1].done(); await first;
    expect(saves.wanted('a')).toBeUndefined();
  });
  it('a press back to what is on its way sends nothing more', async () => {
    const saves = switchSaves(), { sent, save } = server();
    const first = saves.set('a', true, save);
    saves.set('a', false, save);
    saves.set('a', true, save);
    sent[0].done(); await first;
    expect(sent).toHaveLength(1);
  });
  it('a failure of an outdated save is no error: the last press is still sent', async () => {
    const saves = switchSaves(), { sent, save } = server();
    const first = saves.set('a', true, save);
    saves.set('a', false, save);
    sent[0].fail(new Error('first')); await tick();
    expect(sent.map(call => call.on)).toEqual([true, false]);
    sent[1].done(); await first;
  });
  it('rejects when the last press cannot be saved, and wants nothing then', async () => {
    const saves = switchSaves(), { sent, save } = server();
    const first = saves.set('a', true, save);
    sent[0].fail(new Error('no'));
    await expect(first).rejects.toThrow('no');
    expect(saves.wanted('a')).toBeUndefined();
    const again = saves.set('a', true, save); // the next press starts afresh
    sent[1].done(); await again;
  });
  it('keeps switches apart', () => {
    const saves = switchSaves(), { sent, save } = server();
    saves.set('a', true, save);
    saves.set('b', false, save);
    expect([saves.wanted('a'), saves.wanted('b'), sent.length]).toEqual([true, false, 2]);
  });
});
