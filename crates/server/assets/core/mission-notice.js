// What the Mac app announces about a mission (step 6 phase 3, package D; plan D10). No new setting: the
// existing notification preferences decide.
//   done / failed  -> the chat's own switch: `direct` for a direct chat, `group` for a group
//   waiting_user   -> nothing: the approval card that makes a mission wait notifies by itself (onboarding.js)
import { approvalLabel } from './approval-text.js';
import { serverText, t } from './i18n.js';

const short = text => String(text || '').replace(/\s+/g, ' ').trim();

/** The notification for a live mission event, or null for none.
 *  `event` is `{mission, changed, eventId}`, `prefs` the notification settings, `seen` the Set of keys
 *  `${id}:${lastEventId}` already announced, `names` is kept for the callers and unused.
 *  Only events with `changed` count, so a replay or a fetch after `orbit:resync` announces nothing.
 *  A returned notice is added to `seen`. */
export function noticeFor(event, prefs, seen, _names) {
  const view = event?.mission, to = event?.changed?.to;
  if (!view || !to || !prefs?.enabled) return null;
  const key = `${view.id}:${event.eventId ?? view.lastEventId}`;
  if (seen?.has(key)) return null;
  const title = short(view.card?.title);
  const group = String(view.chatKey || '').startsWith('group:');
  let notice = null;
  if ((to === 'done' || to === 'failed') && (group ? prefs.group : prefs.direct)) {
    if (view.minimal) return null; // a plain ask has no report: nothing to announce
    notice = { title: short(view.chatName) || 'OrbitBot', body: to === 'done' ? t(`Auftrag fertig: ${title}`, `Task finished: ${title}`) : t(`Auftrag fehlgeschlagen: ${title}`, `Task failed: ${title}`) };
  }
  if (!notice?.body) return null;
  seen?.add(key);
  if (seen && seen.size > 500) seen.delete(seen.values().next().value);
  return notice;
}

/** A card in a chat that waits for the user's answer. */
export const waitsForUser = card => !!card && ['question', 'handoff', 'approval', 'batch', 'draft', 'secureForm', 'payCard', 'connect'].includes(card.kind)
  && !card.next && card.picked == null && card.answer == null && !card.skipped && !card.confirmed && (!card.status || ['pending', 'draft'].includes(card.status));

/** The body of the notification for an open card in a chat (a question, handoff or approval).
 *  An overwrite card (`card.overwrite`) keeps the reason `loeschen` and its label "Endgültig
 *  löschen", but replaces something: it says what it overwrites, as the chat title does. */
export function cardNoticeBody(card) {
  if (card?.kind === 'approval' && card.overwrite) return short(serverText(card.text)) || t('Will etwas überschreiben', 'Wants to overwrite something');
  if (card?.kind === 'payCard') return short(t(`Bezahlen bei ${card.shop}: ${card.total}`, `Pay at ${card.shop}: ${card.total}`));
  if (card?.kind === 'connect') return t('Ein Konto muss verbunden werden', 'An account needs to be connected');
  return short(serverText(card?.question) || approvalLabel(card?.label) || card?.reason || t('Braucht deine Antwort', 'Needs your answer'));
}
