import { expect, it } from 'vitest';
import { score } from '../../../crates/server/assets/core/search-text.js';

const item = (title, more = {}) => ({ title, subtitle: '', priority: 1000, ...more });

it('signs without a letter find only a name that holds them, not everything', () => {
  for (const text of ['🙂', '???', '—']) expect(score(item('Coder'), text), text).toBeNull();
  expect(score(item('Team 🙂'), '🙂').marks).toEqual([[5, 7]]);
  expect(score(item('Coder'), '  ').points).toBe(1000); // nothing typed: every row stays
});

it('other scripts are words too', () => {
  expect(score(item('Coder'), 'привет')).toBeNull();
  expect(score(item('Привет Мир'), 'мир').marks).toEqual([[7, 10]]);
  expect(score(item('Straße'), 'strasse').marks).toEqual([[0, 6]]);
});
