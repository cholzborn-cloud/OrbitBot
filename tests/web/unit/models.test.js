import { describe, expect, it } from 'vitest';
import { groupModels, matchModels, modelName, niceModel, parseModel } from '../../../crates/server/assets/core/models.js';

const m = (label, id = label) => ({ id, label });
const labels = list => list.map(model => model.label);

describe('parseModel', () => {
  it('splits family and version', () => {
    expect(parseModel(m('Opus 5.5'))).toEqual({ family: 'opus', version: [5, 5] });
    expect(parseModel(m('Opus 4.8 1M'))).toEqual({ family: 'opus', version: [4, 8] });
  });
  it('reads ids and ignores dates', () => {
    expect(parseModel({ id: 'claude-opus-4-5-20250514' })).toEqual({ family: 'claude opus', version: [4, 5] });
    expect(parseModel({ id: 'gpt-5.2-codex' })).toEqual({ family: 'codex gpt', version: [5, 2] });
  });
});

describe('groupModels', () => {
  it('keeps only the highest version of a name on top (real Claude Code list)', () => {
    const list = [m('Opus 4.8'), m('Opus 5.5'), m('Opus 5'), m('Fable 5.1'), m('Fable 5.2'), m('Sonnet 5.5'), m('Haiku 5.5')];
    const { newest, older } = groupModels(list);
    expect(labels(newest)).toEqual(['Opus 5.5', 'Fable 5.2', 'Sonnet 5.5', 'Haiku 5.5']);
    expect(labels(older)).toEqual(['Opus 5', 'Opus 4.8', 'Fable 5.1']);
  });
  it('keeps variants of the top version on top and folds older ones, also across naming styles (Cursor)', () => {
    const { newest, older } = groupModels([m('Opus 5.5 1M'), m('Opus 5.5'), m('Opus 5 1M'), m('Opus 4.8')]);
    expect(labels(newest)).toEqual(['Opus 5.5 1M', 'Opus 5.5']);
    expect(labels(older)).toEqual(['Opus 5 1M', 'Opus 4.8']);
  });
  it('groups real Cursor names', () => {
    const list = [m('Claude Opus 5.5 1M Max'), m('claude-opus-5-5'), m('claude-opus-5-thinking'), m('Claude Opus 4.8 1M Max'), m('GPT-5.6 Sol 1M Max'), m('GPT-5.5 1M None'), m('gpt-5.5-extra'), m('Composer 2.5'), m('Composer 2.5 Fast')];
    const { newest, older } = groupModels(list);
    expect(labels(newest)).toEqual(['Claude Opus 5.5 1M Max', 'claude-opus-5-5', 'GPT-5.6 Sol 1M Max', 'GPT-5.5 1M None', 'gpt-5.5-extra', 'Composer 2.5', 'Composer 2.5 Fast']);
    expect(labels(older)).toEqual(['claude-opus-5-thinking', 'Claude Opus 4.8 1M Max']);
  });
  it('compares numbers, not text (5.10 > 5.9, 10 > 9)', () => {
    expect(labels(groupModels([m('GPT 5.9'), m('GPT 5.10')]).newest)).toEqual(['GPT 5.10']);
    expect(labels(groupModels([m('Grok 9'), m('Grok 10')]).newest)).toEqual(['Grok 10']);
  });
  it('keeps models without a number and equal versions on top, drops nothing', () => {
    const list = [m('Auto'), m('Composer'), m('Composer'), m('Gemini 3 Pro'), m('Gemini 2.5 Pro')];
    const { newest, older } = groupModels(list);
    expect(labels(newest)).toEqual(['Auto', 'Composer', 'Composer', 'Gemini 3 Pro']);
    expect(newest.length + older.length).toBe(list.length);
  });
  it('handles empty input', () => {
    expect(groupModels(null)).toEqual({ newest: [], older: [] });
  });
});

describe('matchModels', () => {
  it('searches label and id', () => {
    const list = [m('Opus 5.5', 'claude-opus-5-5'), m('Haiku 5.5', 'claude-haiku-5-5')];
    expect(labels(matchModels(list, 'HAIKU'))).toEqual(['Haiku 5.5']);
    expect(matchModels(list, 'claude')).toHaveLength(2);
    expect(matchModels(list, '  ')).toHaveLength(2);
  });
});

describe('niceModel', () => {
  it('gives one readable name for an id, the same on every screen', () => {
    expect(niceModel('claude-opus-5-5-20250514')).toBe('Opus 5.5');
    expect(niceModel('claude-opus-5-5[1m]')).toBe('Opus 5.5');
    expect(niceModel('gpt-5.2-codex')).toBe('GPT Codex 5.2');
    expect(niceModel('')).toBe('');
  });
});

describe('long context label', () => {
  it('leaves the long-context part out of the name', async () => {
    const { plainModelLabel, LONG_CONTEXT } = await import('../../../crates/server/assets/core/models.js');
    expect(plainModelLabel('Claude Opus 5.5 1M')).toBe('Claude Opus 5.5');
    expect(plainModelLabel('Sonnet 5 (1M context)')).toBe('Sonnet 5');
    expect(plainModelLabel('Sonnet 5')).toBe('Sonnet 5');
    expect(LONG_CONTEXT.test('Opus 5.5 1M')).toBe(true);
    expect(niceModel('claude-opus-5-5-1m')).toBe('Opus 5.5');
    expect(plainModelLabel('Claude Opus 5.5 (long context)')).toBe('Claude Opus 5.5');
  });
});

describe('modelName', () => {
  it('shows a readable name for labels and raw ids', () => {
    const name = (id, label = id) => modelName({ id, label });
    expect(name('gpt-6.2-sol', 'GPT-6.2-Sol')).toBe('GPT-6.2 Sol');
    expect(name('gpt-5.6-sol')).toBe('GPT-5.6 Sol');
    expect(name('gpt-5.4')).toBe('GPT-5.4');
    expect(name('claude-opus-5-5[1m]', 'Opus 5.5 1M')).toBe('Opus 5.5');
    expect(name('auto', 'Auto (default)')).toBe('Auto');
  });
});
