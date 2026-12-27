// The next days of Apple Calendar or Reminders, for the server's own look (ADR 40). Argument:
// "events" or "reminders". It only reads, and only where the user already allowed it: asking for the
// state of a permission never shows a question of macOS, and nothing here requests one.
function run(argv) {
  ObjC.import('EventKit');
  const events = argv[0] === 'events';
  const entity = events ? 0 : 1;
  // 3 is full access.
  if (Number($.EKEventStore.authorizationStatusForEntityType(entity)) !== 3) return JSON.stringify({ denied: true });
  const store = $.EKEventStore.alloc.init;
  const all = store.calendarsForEntityType(entity);
  const calendars = $.NSMutableArray.array;
  for (let i = 0; i < all.count; i++) {
    const calendar = all.objectAtIndex(i);
    // 3 is a subscription. Holidays are no appointments of the user either.
    if (Number(calendar.type) === 3 || calendar.isSubscribed || /feiertag|holiday/i.test(calendar.title.js)) continue;
    calendars.addObject(calendar);
  }
  // No calendar would mean all of them to the predicate.
  if (!Number(calendars.count)) return JSON.stringify({ items: [] });
  const midnight = new Date();
  midnight.setHours(0, 0, 0, 0);
  const from = $.NSDate.dateWithTimeIntervalSince1970(midnight.getTime() / 1000);
  const to = $.NSDate.dateWithTimeIntervalSince1970(midnight.getTime() / 1000 + 3 * 86400);
  const items = [];
  if (events) {
    const found = store.eventsMatchingPredicate(store.predicateForEventsWithStartDateEndDateCalendars(from, to, calendars));
    for (let i = 0; i < found.count && items.length < 60; i++) {
      const event = found.objectAtIndex(i);
      if (Number(event.status) === 3 || declined(event)) continue; // 3 is cancelled
      items.push({
        title: event.title.js,
        start: event.startDate.timeIntervalSince1970,
        end: event.endDate.timeIntervalSince1970,
        allDay: Boolean(event.isAllDay),
        repeats: Boolean(event.hasRecurrenceRules),
      });
    }
  } else {
    const due = store.predicateForIncompleteRemindersWithDueDateStartingEndingCalendars(from, to, calendars);
    let done = false;
    store.fetchRemindersMatchingPredicateCompletion(due, found => {
      for (let i = 0; i < found.count && items.length < 40; i++) {
        const reminder = found.objectAtIndex(i);
        // A daily or weekly one would be "due tomorrow" every day.
        if (reminder.hasRecurrenceRules) continue;
        const parts = reminder.dueDateComponents;
        const date = $.NSCalendar.currentCalendar.dateFromComponents(parts);
        const hour = Number(parts.hour);
        items.push({ title: reminder.title.js, start: date.timeIntervalSince1970, allDay: !(hour >= 0 && hour < 24) });
      }
      done = true;
    });
    for (let waited = 0; !done && waited < 100; waited++) {
      $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(0.1));
    }
    if (!done) return JSON.stringify({ failed: true });
  }
  return JSON.stringify({ items });

  function declined(event) {
    const people = event.attendees;
    if (!people || !people.js) return false;
    for (let i = 0; i < people.count; i++) {
      const one = people.objectAtIndex(i);
      // 3 is declined.
      if (one.isCurrentUser && Number(one.participantStatus) === 3) return true;
    }
    return false;
  }
}
