// The parts of the routine form that not every routine needs.
import { describe, expect, it } from 'vitest';
import { store } from '../../../crates/server/assets/core/app.js';
import { checkField, lookedLine, modelOptions, nextField, nextLine, placesOf } from '../../../crates/server/assets/routine-options.js';

const cache = new Map([
  ['claude', { models: [{ id: 'claude-haiku-5-5', name: 'Haiku 5.5', aliases: ['haiku'] }, { id: 'claude-haiku-5', name: 'Haiku 5' }] }],
  ['codex', { models: [{ id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol' }] }],
]);
const owner = { id: 'a', name: 'Mia', harness: 'claude', model: 'claude-haiku-5-5' };

describe('the model of a routine', () => {
  it('offers the model of the Orbi first, then the newest ones of every program', () => {
    const options = modelOptions(owner, null, ['claude', 'codex'], cache);
    expect(options[0][0]).toBe('');
    expect(options[0][1]).toContain('Mia');
    expect(options.map(([key]) => key)).toContain('codex::gpt-6.2-sol');
    expect(options.map(([key]) => key)).not.toContain('claude::claude-haiku-5');
  });

  it('keeps showing a stored model that is not in the list', () => {
    const own = { harness: 'codex', model: 'gpt-5', effort: null };
    expect(modelOptions(owner, own, ['claude'], cache).at(-1)[0]).toBe('codex::gpt-5');
  });
});

describe('the look before a run', () => {
  it('says what the last look found, and why it failed', () => {
    expect(lookedLine({ script: 'x', last: null })).toBe('Hat noch nicht nachgesehen.');
    expect(lookedLine({ script: 'x', last: { at: 0, result: 'nothing', text: '' } })).toMatch(/^Zuletzt .*: Nichts Neues$/);
    expect(lookedLine({ script: 'x', last: { at: 0, result: 'error', text: 'Kein Netz' } })).toMatch(/Hat nicht geklappt\. Kein Netz$/);
  });

  it('shows the script as text and only takes it away when switched off', () => {
    expect(checkField({ check: null }).el.hidden).toBe(true);
    const field = checkField({ check: { script: '<b>echo</b>', last: null } });
    document.body.append(field.el);
    expect(field.el.querySelector('pre').textContent).toBe('<b>echo</b>');
    expect(field.patch()).toEqual({});
    field.el.querySelector('input').click();
    expect(field.patch()).toEqual({ check: null });
    field.el.remove();
  });
});

describe('the Orbis after a routine', () => {
  const bots = [owner, { id: 'b', name: 'Bea' }, { id: 'c', name: 'Carl' }];
  it('names them in order, also one that is gone', () => {
    store.set({ bots });
    expect(nextLine({ next: [{ botId: 'b' }, { botId: 'c' }] })).toBe('Danach macht weiter: Bea, dann Carl');
    expect(nextLine({ next: [{ botId: 'x' }] })).toContain('Gelöschter Orbi');
    expect(nextLine({ next: [] })).toBe('');
  });

  it('says that an Orbi of the list is gone instead of naming a chat that does not exist', () => {
    store.set({ bots });
    const said = botId => nextField({ next: [{ botId, brief: 'Prüf es' }] }, owner).el.textContent;
    expect(said('b')).toContain('im Chat von Bea');
    expect(said('x')).toContain('gibt es nicht mehr');
    expect(said('x')).not.toContain('im Chat von');
  });

  it('opens the part it stands in when a job is missing', () => {
    store.set({ bots });
    const field = nextField({ next: [{ botId: 'b', brief: '' }] }, owner);
    document.body.append(field.el);
    let opened = 0;
    expect(field.check(() => { opened += 1; })).toBe(false);
    expect(opened).toBe(1);
    field.el.remove();
  });

  it('sends the list only when it changed and never without a job', () => {
    store.set({ bots });
    const field = nextField({ next: [{ botId: 'b', brief: 'Prüf es' }] }, owner);
    document.body.append(field.el);
    expect(field.patch()).toEqual({});
    field.el.querySelector('[data-add]').click();
    expect(field.check()).toBe(false);
    const jobs = field.el.querySelectorAll('textarea');
    jobs[1].value = ' Schreib es auf ';
    jobs[1].dispatchEvent(new Event('input'));
    expect(field.check()).toBe(true);
    const { next } = field.patch();
    expect(next[0]).toEqual({ botId: 'b', brief: 'Prüf es' });
    expect(next[1].brief).toBe('Schreib es auf');
    expect(next[1].botId).not.toBe('b'); // nobody hands on to itself
    field.el.remove();
  });
});

describe('the places in the open list', () => {
  it('a paused routine stays where it is, a new one comes in at its time, a deleted one goes', () => {
    expect(placesOf(null, ['a', 'b', 'c'])).toEqual(['a', 'b', 'c']);
    expect(placesOf(['a', 'b', 'c'], ['a', 'c', 'b'])).toEqual(['a', 'b', 'c']); // b paused: sorted last, shown in place
    expect(placesOf(['a', 'b', 'c'], ['a', 'x', 'c', 'b', 'y'])).toEqual(['a', 'x', 'b', 'y', 'c']);
    expect(placesOf(['a', 'b'], ['x', 'b'])).toEqual(['x', 'b']);
  });
});
