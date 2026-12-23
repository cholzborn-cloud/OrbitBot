import { describe, expect, it } from 'vitest';
import { excerpt, markings, score } from '../../../crates/server/assets/core/search-text.js';

// The global search (search.js, core/search-text.js): which rows match and what they mark (Nutzertest step 8, bundle "rf-suche-einst").
const orbi = job => ({ type: 'orbi', title: 'Kai', subtitle: '', detail: job });
const markedText = (text, marks) => marks.map(([start, end]) => text.slice(start, end));

describe('ß and ss are one spelling', () => {
  it('"strasse" finds "Straße" in a job, and "straße" finds "Strasse", with the word marked', () => {
    const hit = score(orbi('Kennt jede Straße in Köln'), 'strasse');
    expect(hit).not.toBeNull();
    expect(markedText(hit.line.text, hit.line.marks)).toEqual(['Straße']);
    const back = score(orbi('Kennt jede Strasse in Köln'), 'straße');
    expect(back).not.toBeNull();
    expect(markedText(back.line.text, back.line.marks)).toEqual(['Strasse']);
    expect(score(orbi('Spielt gern Fußball'), 'fussball')).not.toBeNull();
    expect(score(orbi('Mag es heiß'), 'heiss')).not.toBeNull();
  });
  it('only ß and ss are equal: other double s stay apart from a single s', () => {
    expect(score(orbi('Ich glaube das nicht'), 'dass')).toBeNull();
    expect(score(orbi('Hat ein bißchen Zeit'), 'biss')).not.toBeNull();
    expect(score(orbi('Kommt bis morgen'), 'biss')).toBeNull();
    expect(score(orbi('Hört gern Musik'), 'muss')).toBeNull();
    expect(score(orbi('Kocht gern Pasta'), 'pass')).toBeNull();
    expect(score(orbi('Kauft Käse ein'), 'kasse')).toBeNull();
    expect(score(orbi('Kauft Käse ein'), 'ss')).toBeNull();
    expect(markedText('Das und dass', markings('Das und dass', ['dass'], false))).toEqual(['dass']);
    expect(markings('Hört gern Musik', ['muss'], false)).toEqual([]);
  });
  it('a word typed half way marks the ß it reaches', () => {
    expect(markedText('Straße', markings('Straße', ['stras'], false))).toEqual(['Straß']);
    expect(score(orbi('Kennt jede Straße'), 'stras')).not.toBeNull();
  });
  it('a typo in a name is marked like wordScore finds it: the start of a word, else the whole word', () => {
    expect(markedText('Strasse', markings('Strasse', ['strsse']))).toEqual(['Strasse']);
    expect(markedText('Straßenbahn', markings('Straßenbahn', ['strassenbhn']))).toEqual(['Straßenbahn']);
    expect(markings('Strasse', ['strsse'], false)).toEqual([]);
  });
  it('a typo found through ß is marked in a name', () => {
    const hit = score({ type: 'orbi', title: 'Straße', subtitle: '', detail: '' }, 'strsse');
    expect(hit).not.toBeNull();
    expect(markedText('Straße', hit.marks)).toEqual(['Straße']);
  });
  it('a letter too few or too many at the start of a longer name is forgiven, also ß typed as one s', () => {
    const name = title => ({ type: 'orbi', title, subtitle: '', detail: '' });
    for (const query of ['fusball', 'fusba', 'fusssball']) {
      const hit = score(name('Fußballtrainer'), query);
      expect(hit, query).not.toBeNull();
      expect(markedText('Fußballtrainer', hit.marks)[0], query).toMatch(/^Fußba/);
    }
    expect(score(name('Fußballtrainer'), 'fusbx')).toBeNull();
    expect(score(orbi('Ist Fußballtrainer'), 'fusball')).toBeNull();
  });
  it('free text still forgives no typo', () => {
    expect(score(orbi('Hilft mir bei Python'), 'hilfe')).toBeNull();
  });
});

describe('a mark sits where the word was found', () => {
  it('a short search word marks the start of a word, not the middle of another one', () => {
    expect(markedText('Happy Python helper', markings('Happy Python helper', ['py'], false))).toEqual(['Py']);
    const hit = score(orbi('Happy Python helper'), 'py');
    expect(markedText(hit.line.text, hit.line.marks)).toEqual(['Py']);
  });
  it('a longer word is still found inside a word when no word starts with it', () => {
    expect(markedText('Rechnungsprüfung', markings('Rechnungsprüfung', ['prufung'], false))).toEqual(['prüfung']);
  });
});

describe('excerpt', () => {
  it('never cuts an emoji in half at the end, and no mark covers the ellipsis', () => {
    const text = `${'a'.repeat(239)}🙂 Ende`;
    const cut = excerpt(text, [[0, 5], [236, 245]]);
    expect(cut.text).toBe(`${'a'.repeat(239)}…`);
    expect(cut.text).not.toMatch(/[\ud800-\udbff](?![\udc00-\udfff])/);
    expect(cut.marks).toEqual([[0, 5], [236, 239]]);
  });
});

describe('a routine found by its instruction', () => {
  it('keeps its Orbi in front, marked when the search names the Orbi too', () => {
    const routine = { type: 'routine', title: 'Morgens', subtitle: 'Mail-Orbi · Täglich 8:00', owner: 'Mail-Orbi', detail: 'Fasse die Zeitung zusammen' };
    const hit = score(routine, 'mail zeitung');
    expect(hit.line.text).toBe('Mail-Orbi: Fasse die Zeitung zusammen');
    expect(markedText(hit.line.text, hit.line.marks)).toEqual(['Mail', 'Zeitung']);
  });
});
