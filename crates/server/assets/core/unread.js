// Unread counts: a chat's blue dot in the sidebar (a dot, never a number) and the total in the browser tab title, so a finished
// answer is noticed in another chat or another tab. Orbis and groups send `unread` as the number of new messages
// since the user last read the chat (docs/api.md).
import { t } from './i18n.js';

/** New messages of an Orbi or a group; an older `true` counts as one. */
export const unreadOf = chat => typeof chat?.unread === 'number' ? Math.max(0, Math.floor(chat.unread) || 0) : chat?.unread ? 1 : 0;

/** What the dot says to a screen reader and in its tooltip. */
export const unreadLabel = count => count > 1 ? t(`${count} neue Nachrichten`, `${count} new messages`) : t('Neue Nachricht', 'New message');

/** The tab title with the total in front, "(3) OrbitBot …", or the plain title without unread messages. */
export function titleWith(title, total) {
  const base = String(title || '').replace(/^\(\d+\+?\)\s*/, '');
  return total > 0 ? `(${total > 99 ? '99+' : total}) ${base}` : base;
}
