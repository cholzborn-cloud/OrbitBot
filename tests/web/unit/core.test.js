import { describe, expect, it, vi } from 'vitest';
import { createStore } from '../../../crates/server/assets/core/app.js';
import { esc, germanError } from '../../../crates/server/assets/core/ui.js';

describe('esc', () => {
  it('escapes HTML special characters', () => {
    expect(esc(`<a href="x">'&'</a>`)).toBe('&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;');
  });

  it('turns null and undefined into an empty string', () => {
    expect(esc(null)).toBe('');
    expect(esc(undefined)).toBe('');
  });
});

describe('germanError', () => {
  it('keeps a plain German message', () => {
    expect(germanError('Das hat leider nicht geklappt.')).toBe('Das hat leider nicht geklappt.');
  });

  it('says that a model is not in the plan instead of blaming the connection', () => {
    expect(germanError('ActionRequiredError: Claude Opus 5.5 is not included in your weekly usage Buy credits or switch to a Grok model to continue.', 'x')).toContain('anderes Modell');
  });

  it('reads a named limit ("hit your 5-hour limit") as a used-up quota', () => {
    expect(germanError("You've hit your 5-hour limit · resets 9:50pm (Europe/Berlin)", 'x')).toContain('Limit');
  });

  it('replaces technical English text with the fallback', () => {
    expect(germanError(new Error('invalid json at /api/x'), 'Fallback.')).toBe('Fallback.');
  });
});

describe('createStore', () => {
  it('merges patches and notifies subscribers with old and new state', () => {
    const store = createStore({ a: 1 });
    const listener = vi.fn();
    const unsubscribe = store.subscribe(listener);
    store.set({ b: 2 });
    expect(store.get()).toEqual({ a: 1, b: 2 });
    expect(listener).toHaveBeenCalledWith({ a: 1, b: 2 }, { a: 1 });
    unsubscribe();
    store.set({ a: 3 });
    expect(listener).toHaveBeenCalledTimes(1);
  });
});
