// The missions ("Aufträge") the browser knows: one store for the chat feed and the notices.
// The server sends one shape (`MissionView`, docs/api.md) and one live event
// `{type:'mission', mission, changed:{from,to}|null}`. Every event is a full snapshot, so a second copy of
// the same event does no harm. Screens read through the exports below; nothing else keeps mission state.
import { api, chatKey, onServerEvent, store, toast } from './app.js';
import { t } from './i18n.js';

const views = new Map();          // mission id -> newest MissionView
const listeners = new Set();
const loadedChats = new Set();    // chat keys fetched once
const inflight = new Map();       // chat key -> Promise

/** The key of a chat as the server writes it in `MissionView.chatKey`: `bot:<id>` or `group:<id>`. */
export const chatKeyOf = (type, id) => chatKey(type, id);

/** The missions of one chat, oldest first. */
export const missionsOf = key => [...views.values()].filter(view => view.chatKey === key).sort((a, b) => a.id - b.id);

/** Calls `listener(view, changed, eventId)` for every mission that arrives (live event or fetch). `changed` is
 *  `{from,to}` only for a live event whose write changed the status, else null. Returns the unsubscribe function. */
export function onMissions(listener) { listeners.add(listener); return () => listeners.delete(listener); }

function apply(view, changed = null) {
  if (!view || typeof view.id !== 'number') return;
  const known = views.get(view.id);
  if (known && known.serverNow > view.serverNow) return; // an older snapshot arrived late
  views.set(view.id, view);
  listeners.forEach(listener => { try { listener(view, changed, view.lastEventId); } catch (error) { console.error(error); } });
}

/** While live events keep the chat current, one successful fetch per resync is enough. */
export function loadChatMissions(key) {
  if (inflight.has(key)) return inflight.get(key);
  if (loadedChats.has(key) && store.get().connected) return Promise.resolve(missionsOf(key));
  const request = api(`missions?chat=${encodeURIComponent(key)}&limit=50`, 'GET', undefined, true)
    .then(list => {
      if (inflight.get(key) !== request || !Array.isArray(list)) return; // superseded by resync
      list.forEach(view => apply(view));
      loadedChats.add(key);
    })
    .catch(error => {
      // Keep the live views and let the next visit retry, but say so: the chat may miss older jobs.
      // Offline the connection banner already explains it.
      if (inflight.get(key) === request && store.get().connected) {
        console.warn('missions', key, error);
        toast(t('Die Aufträge dieses Chats konnten nicht geladen werden. Öffne den Chat noch einmal.', 'The tasks of this chat could not be loaded. Open the chat again.'), true);
      }
    })
    .finally(() => { if (inflight.get(key) === request) inflight.delete(key); })
    .then(() => missionsOf(key));
  inflight.set(key, request);
  return request;
}

onServerEvent(value => { if (value?.type === 'mission' && value.mission) apply(value.mission, value.changed || null); });

// The stream was down or lagged: drop everything, then fetch again only the open chat. Every other
// chat fetches its missions on the next visit. The fetched views carry no `changed`, so nothing is announced.
window.addEventListener('orbit:resync', () => {
  views.clear(); loadedChats.clear(); inflight.clear();
  const { current, currentType } = store.get();
  if (current?.id) loadChatMissions(chatKey(currentType, current.id));
});
