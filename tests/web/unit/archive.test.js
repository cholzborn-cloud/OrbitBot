import { describe, expect, it } from 'vitest';
import { archiveOf, isArchived, isArchivedIn, useNewestMessage, withArchive } from '../../../crates/server/assets/core/archive.js';

describe('archived chats', () => {
  it('reads the setting as a map, also when it is missing or broken', () => {
    expect(archiveOf({ archived: { 'bot:a': 5 } })).toEqual({ 'bot:a': 5 });
    expect(archiveOf({})).toEqual({});
    expect(archiveOf({ archived: ['bot:a'] })).toEqual({});
    expect(archiveOf(null)).toEqual({});
  });

  it('keeps a chat archived until a newer message comes in', () => {
    const archived = { 'bot:a': 1000, 'group:b': 0 };
    expect(isArchivedIn(archived, 'bot:a', 1000)).toBe(true);
    expect(isArchivedIn(archived, 'bot:a', 999)).toBe(true);
    expect(isArchivedIn(archived, 'bot:a', 1001)).toBe(false); // a new message brings it back
    expect(isArchivedIn(archived, 'group:b', 0)).toBe(true); // archived without messages
    expect(isArchivedIn(archived, 'group:b', undefined)).toBe(true);
    expect(isArchivedIn(archived, 'group:b', 1)).toBe(false);
    expect(isArchivedIn(archived, 'bot:c', 0)).toBe(false);
  });

  it('archives at the newest message and restores without touching the other marks', () => {
    const start = { 'bot:a': 10 };
    const archived = withArchive(start, 'group:b', true, 2000.4);
    expect(archived).toEqual({ 'bot:a': 10, 'group:b': 2000 });
    expect(start).toEqual({ 'bot:a': 10 }); // a new object for the server
    expect(withArchive(archived, 'bot:a', false)).toEqual({ 'group:b': 2000 });
    expect(withArchive(null, 'bot:x', true, undefined)).toEqual({ 'bot:x': 0 });
  });

  it('answers for the menu with the newest message the sidebar knows', () => {
    useNewestMessage(key => (key === 'bot:a' ? 3000 : 0));
    expect(isArchived({ 'bot:a': 2000 }, 'bot:a')).toBe(false);
    expect(isArchived({ 'bot:a': 3000 }, 'bot:a')).toBe(true);
    useNewestMessage(() => 0);
  });
});
