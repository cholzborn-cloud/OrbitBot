import { describe, expect, it } from 'vitest';
import { badgeText, titleWith, unreadLabel, unreadOf } from '../../../crates/server/assets/core/unread.js';

// W8: a chat's unread count at its sidebar dot and the total in the browser tab title.
describe('unread counts', () => {
  it('reads the count of an Orbi or a group; an older true is one, nothing is zero', () => {
    expect(unreadOf({ unread: 3 })).toBe(3);
    expect(unreadOf({ unread: 0 })).toBe(0);
    expect(unreadOf({ unread: true })).toBe(1);
    expect(unreadOf({ unread: false })).toBe(0);
    expect(unreadOf({})).toBe(0);
    expect(unreadOf(null)).toBe(0);
    expect(unreadOf({ unread: -2 })).toBe(0);
  });

  it('writes a number into the dot from two messages on, at most 99+', () => {
    expect(badgeText(0)).toBe('');
    expect(badgeText(1)).toBe('');
    expect(badgeText(2)).toBe('2');
    expect(badgeText(99)).toBe('99');
    expect(badgeText(100)).toBe('99+');
  });

  it('names the count for screen readers', () => {
    expect(unreadLabel(1)).toBe('Neue Nachricht');
    expect(unreadLabel(4)).toBe('4 neue Nachrichten');
  });

  it('puts the total in front of the tab title and takes an older total off first', () => {
    const base = 'OrbitBot · Dein Team aus Orbis';
    expect(titleWith(base, 0)).toBe(base);
    expect(titleWith(base, 3)).toBe(`(3) ${base}`);
    expect(titleWith(`(3) ${base}`, 5)).toBe(`(5) ${base}`);
    expect(titleWith(`(3) ${base}`, 0)).toBe(base);
    expect(titleWith(base, 120)).toBe(`(99+) ${base}`);
    expect(titleWith(`(99+) ${base}`, 2)).toBe(`(2) ${base}`);
  });
});
