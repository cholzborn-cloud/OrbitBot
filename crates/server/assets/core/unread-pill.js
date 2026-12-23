// The way back to the end of the chat (chat plan D22): a round button with a small arrow stands above the input bar while the
// end is out of sight. Messages that arrive meanwhile turn it into "↓ 3 neue Nachrichten". A click glides to the first of
// them, or to the end; reaching the end hides it, switching the chat resets the count. chat.js only reports arrivals and the
// open chat; everything else lives here.
import { t } from './i18n.js';
import { ms, reducedMotion } from './ui.js';
import { svg } from './icons.js';

/** Closer than this to the end counts as "at the end": the feed follows new messages, and the button is away (chat.js uses the same). */
export const NEAR_BOTTOM = 120;
/** The first unread message lands this far below the top edge of the feed (room for the chat header). */
const TOP_GAP = 96;
/** The glide takes this long however far it goes; what lies further away than this many screens is skipped. */
const GLIDE_MS = 420, GLIDE_SCREENS = 2.5;

export const labelFor = count => count === 1 ? t('1 neue Nachricht', '1 new message') : t(`${count} neue Nachrichten`, `${count} new messages`);

/** `feed` scrolls, `host` is the positioned chat view the button floats in, `composer` (optional) is lifted over.
 *  `onJump({ keyboard })` runs when a click starts the way down, `onArrive()` when it is over or the user took the feed back. */
/** The line that holds a handoff folded into it (a later row of a fan-out, a repeated reply). */
export const handoffLineOf = (root, id) => id == null ? null : [...root.querySelectorAll('[data-handoff-ids]')].find(el => el.dataset.handoffIds.split(' ').includes(String(id))) || null;

export function createUnreadPill({ feed, host, composer = null, onJump = null, onArrive = null }) {
  const root = document.createElement('div');
  root.className = 'unread-pill'; root.dataset.open = 'false';
  root.innerHTML = `<button type="button" class="unread-pill__jump" data-unread-jump><i>${svg('arrowup', 16)}</i><span class="unread-pill__text"><span data-unread-label></span></span></button>`;
  const button = root.firstElementChild;
  // aria-live lives on the label only, so a changed count is announced politely and nothing else is.
  const label = root.querySelector('[data-unread-label]');
  label.setAttribute('aria-live', 'polite'); label.setAttribute('aria-atomic', 'true');
  host.append(root);

  let key = '', count = 0, firstId = null, firstHandoff = null, glide = null;
  let frame = 0; // a look at the feed is due in the next frame
  const end = () => feed.scrollHeight - feed.clientHeight;
  const distance = () => end() - feed.scrollTop;
  const name = () => {
    const text = count ? labelFor(count) : t('Zum Ende des Chats', 'To the end of the chat');
    root.toggleAttribute('data-count', count > 0);
    if (count) label.textContent = text; // an old number stays readable while the button closes around it
    button.setAttribute('aria-label', text); button.title = text;
  };
  const sync = () => {
    frame = 0;
    if (glide) return;
    const away = distance() >= NEAR_BOTTOM;
    if (!away && count) { count = 0; firstId = null; firstHandoff = null; }
    if (away) { root.style.bottom = `${(composer?.offsetHeight || 0) + 12}px`; name(); } else if (root.dataset.open === 'true') name();
    root.dataset.open = String(away);
  };
  /** In the next frame: a card that grows or a new message at the end is out of sight only until the feed has followed. */
  const later = () => { if (!frame) frame = requestAnimationFrame(sync); };
  const stop = () => { if (!glide) return; cancelAnimationFrame(glide); glide = null; };
  const finish = () => { if (!glide) return; stop(); onArrive?.(); later(); };
  const reset = () => { count = 0; firstId = null; firstHandoff = null; name(); };
  name();

  /** Glides to `target()`, asked anew for every frame: the end moves while a picture loads or an Orbi writes. */
  function glideTo(target) {
    const goal = () => Math.max(0, Math.min(end(), target()));
    stop();
    const far = feed.clientHeight * GLIDE_SCREENS, way = goal() - feed.scrollTop;
    if (Math.abs(way) > far) feed.scrollTop = goal() - Math.sign(way) * far;
    if (reducedMotion()) { feed.scrollTop = goal(); onArrive?.(); later(); return; }
    const from = feed.scrollTop, began = performance.now(), length = ms(GLIDE_MS);
    const step = now => {
      const done = Math.min(1, Math.max(0, now - began) / length), to = goal();
      feed.scrollTop = from + (to - from) * (1 - (1 - done) ** 4);
      if (done < 1) glide = requestAnimationFrame(step); else { feed.scrollTop = to; finish(); }
    };
    glide = requestAnimationFrame(step);
  }
  button.addEventListener('click', event => {
    // A reply folded into its handoff line has no element of its own: the jump lands on the line that holds it.
    const id = firstId, handoff = firstHandoff;
    const first = () => id == null ? null : [...feed.querySelectorAll('[data-message-id]')].find(el => el.dataset.messageId === String(id))
      || handoffLineOf(feed, handoff);
    root.dataset.open = 'false';
    count = 0; firstId = null; firstHandoff = null;
    onJump?.({ keyboard: event.detail === 0 });
    glideTo(() => { const el = first(); return el ? feed.scrollTop + el.getBoundingClientRect().top - feed.getBoundingClientRect().top - TOP_GAP : end(); });
  });
  // The user takes the feed back at any moment.
  for (const type of ['wheel', 'touchstart', 'pointerdown', 'keydown']) feed.addEventListener(type, finish, { passive: true });
  feed.addEventListener('scroll', later, { passive: true });
  if (typeof ResizeObserver === 'function') {
    // The outer size: the chat sets the feed's padding from the height of the input bar, inside an observer of its own. Watching the inner
    // size would answer that in the same frame, and WebKit reports it ("ResizeObserver loop completed").
    const size = new ResizeObserver(later); for (const el of [feed, feed.firstElementChild, composer]) if (el) size.observe(el, { box: 'border-box' });
  }

  return {
    root, stop, reset,
    get count() { return count; },
    /** True while a click carries the feed down: nothing else may scroll it then. */
    get gliding() { return !!glide; },
    /** The open chat (a chat key, '' for none): another chat starts at zero. */
    chat(next) { if (next !== key) { key = next; stop(); reset(); later(); } },
    /** A message from the other side arrived in chat `chatKey`, call after the feed was updated.
     *  It only counts while the end is out of sight; `id` is the message's id; `handoffId` lets a folded reply jump to its handoff line. */
    arrived(chatKey, id, handoffId = null) {
      if (chatKey !== key) { key = chatKey; stop(); reset(); }
      if (glide || distance() < NEAR_BOTTOM) return;
      if (!count) { firstId = id; firstHandoff = handoffId; }
      count += 1; sync();
    },
  };
}
