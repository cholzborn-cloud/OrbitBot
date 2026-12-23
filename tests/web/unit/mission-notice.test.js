import { describe, expect, it } from 'vitest';
import { noticeFor } from '../../../crates/server/assets/core/mission-notice.js';
import fixture from '../fixtures/missions.json';

const prefs = { enabled: true, direct: true, group: true, approval: true };
const event = (view, to, extra = {}) => ({ mission: view, changed: { from: 'running', to }, eventId: view.lastEventId, ...extra });
const names = { ava: 'Ava' };

describe('noticeFor', () => {
  it('announces done and failed with the chat name and the task title', () => {
    const done = noticeFor(event(fixture.done, 'done'), prefs, new Set(), names);
    expect(done.body).toContain(fixture.done.card.title);
    expect(done.title).toBe(fixture.done.chatName);
    const failed = noticeFor(event(fixture.failed, 'failed'), prefs, new Set(), names);
    expect(failed.body).toContain(fixture.failed.card.title);
  });

  it('a wait for the user announces nothing: the approval card that causes it notifies itself', () => {
    expect(noticeFor(event(fixture.waitingUser, 'waiting_user'), prefs, new Set(), names)).toBeNull();
  });

  it('counts an event once: the key is the mission id and its last event id', () => {
    const seen = new Set();
    expect(noticeFor(event(fixture.done, 'done'), prefs, seen, names)).not.toBeNull();
    expect(seen.has(`${fixture.done.id}:${fixture.done.lastEventId}`)).toBe(true);
    expect(noticeFor(event(fixture.done, 'done'), prefs, seen, names)).toBeNull();
    const later = { ...fixture.done, lastEventId: fixture.done.lastEventId + 1 };
    expect(noticeFor(event(later, 'done'), prefs, seen, names)).not.toBeNull();
  });

  it('a replay or a fetch (no change) announces nothing', () => {
    expect(noticeFor({ mission: fixture.done, changed: null, eventId: 1 }, prefs, new Set(), names)).toBeNull();
    expect(noticeFor({ mission: fixture.done, eventId: 1 }, prefs, new Set(), names)).toBeNull();
  });

  it('follows the existing preferences: direct, group and the master switch', () => {
    const direct = { ...fixture.failed, chatKey: 'bot:ava' };
    expect(noticeFor(event(direct, 'failed'), { ...prefs, direct: false }, new Set(), names)).toBeNull();
    expect(noticeFor(event(fixture.done, 'done'), { ...prefs, group: false }, new Set(), names)).toBeNull();
    expect(noticeFor(event(fixture.done, 'done'), { ...prefs, direct: false }, new Set(), names)).not.toBeNull(); // a group ignores `direct`
    expect(noticeFor(event(fixture.done, 'done'), { ...prefs, enabled: false }, new Set(), names)).toBeNull();
    expect(noticeFor(event(fixture.done, 'done'), null, new Set(), names)).toBeNull();
  });

  it('says nothing for other changes, cancelled missions and plain asks', () => {
    expect(noticeFor(event(fixture.running, 'running'), prefs, new Set(), names)).toBeNull();
    expect(noticeFor(event(fixture.cancelled, 'cancelled'), prefs, new Set(), names)).toBeNull();
    expect(noticeFor(event({ ...fixture.minimal, chatKey: 'bot:ava' }, 'done'), prefs, new Set(), names)).toBeNull();
  });

  it('a failed announcement does not use up the key', () => {
    const seen = new Set();
    noticeFor(event(fixture.done, 'done'), { ...prefs, group: false }, seen, names);
    expect(seen.size).toBe(0);
  });
});
