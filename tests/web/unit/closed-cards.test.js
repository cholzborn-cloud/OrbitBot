import { describe, expect, it } from 'vitest';
import { CLOSED_KEY, cardKey, loadClosedCards, saveClosedCards } from '../../../crates/server/assets/core/closed-cards.js';

const storage = value => { const data = new Map(value === undefined ? [] : [[CLOSED_KEY, value]]); return { getItem: key => data.get(key) ?? null, setItem: (key, text) => data.set(key, text) }; };

describe('closed cards', () => {
  it('a card closed on one server closes none of another server or chat', () => {
    const store = storage(), closed = loadClosedCards(store);
    closed.add(cardKey({ id: 12, botId: 'a1' }));
    saveClosedCards(closed, store);
    const again = loadClosedCards(store);
    expect(again.has(cardKey({ id: 12, botId: 'a1' }))).toBe(true);
    expect(again.has(cardKey({ id: 12, botId: 'b2' }))).toBe(false);
    expect(again.has(cardKey({ id: 12, groupId: 'a1', botId: 'a1' }))).toBe(false);
  });

  it('bare numbers of an older version and broken storage hide nothing', () => {
    expect([...loadClosedCards(storage('["12",12,"bot:a1:3"]'))]).toEqual(['bot:a1:3']);
    for (const broken of ['{', '{"a":1}', 'null', '7']) expect(loadClosedCards(storage(broken)).size).toBe(0);
  });

  it('keeps the newest 500', () => {
    const store = storage();
    saveClosedCards(new Set(Array.from({ length: 501 }, (_, id) => cardKey({ id, botId: 'a' }))), store);
    const kept = loadClosedCards(store);
    expect([kept.size, kept.has('bot:a:0'), kept.has('bot:a:500')]).toEqual([500, false, true]);
  });
});
