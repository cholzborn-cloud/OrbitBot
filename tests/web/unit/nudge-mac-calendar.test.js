// The script the server runs on the Mac for its own look (ADR 40), against a made-up EventKit.
import { describe, expect, it } from 'vitest';
import source from '../../../crates/server/src/nudge/mac_calendar.js?raw';

const list = items => ({ count: items.length, objectAtIndex: i => items[i], js: items });
const date = seconds => ({ timeIntervalSince1970: seconds });

function run(kind, { status = 3, calendars = [], events = [] } = {}) {
  const asked = [];
  const kept = [];
  const store = {
    calendarsForEntityType: () => list(calendars),
    predicateForEventsWithStartDateEndDateCalendars: () => 'events',
    eventsMatchingPredicate: () => list(events),
  };
  const $ = {
    EKEventStore: {
      authorizationStatusForEntityType: () => status,
      alloc: {
        get init() {
          asked.push('store');
          return store;
        },
      },
    },
    NSMutableArray: {
      array: {
        get count() {
          return kept.length;
        },
        addObject: one => kept.push(one.title.js),
      },
    },
    NSDate: { dateWithTimeIntervalSince1970: date },
  };
  const out = new Function('ObjC', '$', `${source}\nreturn run(['${kind}']);`)({ import() {} }, $);
  return { out: JSON.parse(out), asked, kept };
}

const calendar = (title, extra = {}) => ({ title: { js: title }, type: 1, isSubscribed: false, ...extra });
const event = (title, extra = {}) => ({
  title: { js: title },
  status: 0,
  startDate: date(100),
  endDate: date(200),
  isAllDay: false,
  attendees: null,
  ...extra,
});

describe('mac calendar look', () => {
  it('without the permission it opens no store and asks for nothing', () => {
    for (const status of [0, 1, 2, 4]) {
      const { out, asked } = run('events', { status });
      expect(out).toEqual({ denied: true });
      expect(asked).toEqual([]);
    }
    expect(source).not.toMatch(/requestFullAccess|requestAccess/);
  });

  it('leaves out subscribed and holiday calendars', () => {
    const { kept } = run('events', {
      calendars: [
        calendar('Privat'),
        calendar('Schule'),
        calendar('Verein', { type: 3 }),
        calendar('Liga', { isSubscribed: true }),
        calendar('Feiertage in Deutschland'),
      ],
    });
    expect(kept).toEqual(['Privat', 'Schule']);
  });

  it('leaves out cancelled and declined appointments', () => {
    const declined = list([{ isCurrentUser: true, participantStatus: 3 }]);
    const { out } = run('events', {
      calendars: [calendar('Privat')],
      events: [event('Mathe'), event('Fällt aus', { status: 3 }), event('Abgesagt', { attendees: declined })],
    });
    expect(out.items).toEqual([{ title: 'Mathe', start: 100, end: 200, allDay: false, repeats: false }]);
  });

  it('marks what repeats', () => {
    const { out } = run('events', {
      calendars: [calendar('Schule')],
      events: [event('Sport', { hasRecurrenceRules: true })],
    });
    expect(out.items[0].repeats).toBe(true);
  });

  it('reads nothing when no calendar of the user is left', () => {
    expect(run('events', { calendars: [calendar('Feiertage')] }).out).toEqual({ items: [] });
  });
});
