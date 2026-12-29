// The handoff line in the chat (step 6 chat plan, D3/D4/D11/D13/D14). An Orbi that asks another Orbi for help leaves ONE quiet
// line in its chat: "Nachricht gesendet ‹orb› Bea" (answer: "Nachricht von ‹orb› Bea"), no box, no chevron. The only state word is
// "angehalten": no handoff ends silently (maintainer, 2026-12-29). While the other Orbi works, "Anhalten" stands beside it.
// The line is a quiet button: it opens the pair page (pair.js), every message the two Orbis ever wrote to each other, like a chat.
// Pure functions build the HTML from the messages the server sends (`message.handoff`, see docs/api.md); chat.js only places the
// blocks and calls `bindHandoffLines` once. Texts are German in the Orbi's voice, `t(de, en)` for English.
// Never shown: ids, paths, the file list or the brief's frame (the server strips them). Styles: handoff-line.css (classes only).
import { esc } from './core/ui.js';
import { t } from './core/i18n.js';
import { markdownHtml } from './core/markdown.js';
import { closeMenuAt, openContextMenu } from './core/context-menu.js';

const ENTRY_MS = 220;          // a line younger than this still plays its entry (a re-render continues it)
const MAX_AVATARS = 3;         // the avatar stack of a fan-out

/** Handoff states the server sends. `asked` and `working` are the live ones: the other Orbi still owes an answer. */
export const WAITING = new Set(['asked', 'working']);
export const STATES = ['asked', 'working', 'replied', 'quiet', 'failed', 'stopped', 'expired'];
const isWaiting = handoff => WAITING.has(handoff.state);

const openLines = new Set();   // line keys the person opened: a re-render keeps them open
export const isOpen = key => openLines.has(String(key));

/** The other Orbi answered, with text (`replied`) or without (`quiet`). */
export const gotAnswer = handoff => handoff.state === 'replied' || handoff.state === 'quiet';

/** Folds the messages of a chat into render items. `sent` rows with the same `handoff.rootId` that follow each other become one line,
 *  and so do `reply` rows that follow each other with the same outcome (answers together, "Keine Antwort" apart).
 *  Items: `{ kind: 'message', message }` (anything else), `{ kind: 'line', role, key, messages, handoffs }` (role `sent`, `peer` or
 *  `reply`; `handoffs` is empty for an old row without `handoff`, D14). A `reply` row is its own line at its own time ("Nachricht von Bea"). */
export function groupHandoffs(messages) {
  const list = messages || [];
  const items = [], answered = new Set();
  for (const message of list) {
    const role = message.role;
    if (role !== 'sent' && role !== 'peer' && role !== 'reply') { items.push({ kind: 'message', message }); continue; }
    const handoff = message.handoff && typeof message.handoff === 'object' ? message.handoff : null;
    // One answer line per handoff: the line shown when the answer reached the asker stays; the later `[task done]` row of the same handoff adds none.
    if (role === 'reply' && handoff) { if (answered.has(handoff.id)) continue; answered.add(handoff.id); }
    const last = items[items.length - 1];
    // A fan-out (same root) is one line; answers that arrive right after each other are one line too, in any order ("2 Orbis").
    // Lines that would read the same become one: "Nachricht von Orbi" three times in a row is one line (first live user test).
    // A sent row with its own sentence keeps its own line, or the sentence would be lost.
    const merges = last?.kind === 'line' && last.role === role && (handoff && last.handoffs.length
      ? role === 'reply' && (last.handoffs[0].state === 'replied') === (handoff.state === 'replied')
        || role === 'sent' && (last.handoffs[0].rootId != null && last.handoffs[0].rootId === handoff.rootId || last.handoffs[0].toBot === handoff.toBot && !handoff.say)
        || role === 'peer' && last.handoffs.every(h => h.fromBot === handoff.fromBot)
      : role === 'peer' && !handoff && !last.handoffs.length && !!message.fromBot && last.messages[0].fromBot === message.fromBot);
    if (merges) {
      last.messages.push(message);
      if (!handoff) continue;
      if (!last.handoffs.some(h => h.id === handoff.id)) last.handoffs.push(handoff);
      continue;
    }
    items.push({ kind: 'line', role, key: String(message.id), messages: [message], handoffs: handoff ? [handoff] : [] });
  }
  // A stop stands in the chat once: the answer line "Angehalten: Bea" says it, then the sent line above does not say it too.
  const told = new Set(items.filter(item => item.role === 'reply' && allStopped(item.handoffs)).flatMap(item => item.handoffs.map(h => h.id)));
  if (told.size) for (const item of items) if (item.role === 'sent') item.told = told;
  return items;
}
const allStopped = hands => hands.length > 0 && hands.every(h => h.state === 'stopped');

/** The ids of the "Angehalten" rows whose stop a handoff line of the same chat says already: the stop ended that handoff a moment before the row. */
export function toldStops(messages) {
  const ended = messages.filter(m => m.role === 'sent' && m.handoff?.state === 'stopped').map(m => Number(m.handoff.finishedAt) || 0);
  return new Set(messages.filter(m => m.msgKind === 'stopped' && ended.some(at => at <= m.at && m.at - at < 10_000)).map(m => String(m.id)));
}

/** The lines of a group chat (D15). A `handoff` row is the line of a delegation an Orbi started in a group turn. A `route` row is the
 *  routing line of one request: it names the voice and opens to the texts of the members that spoke without it (`msgKind` `member`, same
 *  `requestId`), which are not bubbles of their own. Items: `{ kind: 'message', message }`, `{ kind: 'line', role: 'sent', key, messages, handoffs }`
 *  and `{ kind: 'route', key, message, members }`. */
export function groupChatItems(messages) {
  const list = messages || [];
  const byRequest = new Map();
  for (const message of list) {
    if (message.msgKind !== 'member' || message.requestId == null) continue;
    if (!byRequest.has(message.requestId)) byRequest.set(message.requestId, []);
    byRequest.get(message.requestId).push(message);
  }
  const items = [];
  for (const message of list) {
    if (message.msgKind === 'member') continue; // shown inside the routing line of its request
    if (message.kind === 'handoff') {
      const handoff = message.handoff && typeof message.handoff === 'object' ? message.handoff : null;
      items.push({ kind: 'line', role: 'sent', key: String(message.id), messages: [message], handoffs: handoff ? [handoff] : [] });
    } else if (message.kind === 'route') {
      items.push({ kind: 'route', key: `route-${message.id}`, message, members: byRequest.get(message.requestId) || [] });
    } else items.push({ kind: 'message', message });
  }
  return items;
}

/** The asked Orbi waits for the person: an approval card for this job is open in its own chat, also after it answered "blocked". */
export const needsApproval = handoff => handoff.approval != null;

/** "Bea wartet auf deine Freigabe" under the line in the chat the person asked in; it leads to the card. */
function approvalHtml(group, ctx) {
  if (group.role !== 'sent') return '';
  return [...new Set(group.handoffs.filter(needsApproval).map(h => h.toBot))].map(id => {
    const name = ctx.nameOf?.(id) || t('Ein Orbi', 'An Orbi');
    return `<a class="hl-stop hl-approval" href="#bot=${esc(encodeURIComponent(id))}">${esc(t(`${name} wartet auf deine Freigabe`, `${name} is waiting for your approval`))}</a>`;
  }).join('');
}

/** "14:59": the clock time (local) of a timestamp in ms. */
export function formatClock(at) {
  const date = new Date(Number(at));
  if (Number.isNaN(date.getTime())) return '';
  return `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
}

/** What the person reads for a state, short, after the dot: "wartet", "Antwort da". */
export function stateLabel(state) {
  switch (state) {
    case 'asked': case 'working': return t('wartet', 'waiting');
    case 'replied': return t('Antwort da', 'answer is in');
    case 'quiet': return t('ohne Antwort', 'no answer');
    case 'failed': return t('hat nicht geklappt', 'did not work');
    case 'stopped': return t('angehalten', 'stopped');
    case 'expired': return t('abgelaufen', 'expired');
    default: return '';
  }
}

/** The hash of the page for two Orbis, and back. `#pair=<a>,<b>`; `a` is the Orbi of the chat the person came from. */
export const pairHash = (a, b) => `#pair=${encodeURIComponent(a)},${encodeURIComponent(b)}`;
export function parsePairHash(hash) {
  const match = String(hash || '').match(/^#pair=([^,]+),(.+)$/);
  if (!match) return null;
  try { return { a: decodeURIComponent(match[1]), b: decodeURIComponent(match[2]) }; } catch { return null; }
}

/** The two Orbis of a handoff line: the Orbi of the chat first, the other Orbi second. In the asked Orbi's chat (`peer`) the asked one is
 *  "me"; everywhere else (asked, answered, group) the asker comes first. An old row without a handoff names the other Orbi in `fromBot`. */
export function pairOf(group) {
  const hand = group.handoffs?.[0];
  if (hand?.fromBot && hand.toBot && hand.fromBot !== hand.toBot) return group.role === 'peer' ? [hand.toBot, hand.fromBot] : [hand.fromBot, hand.toBot];
  const row = group.messages?.[0];
  return row?.botId && row.fromBot && row.botId !== row.fromBot ? [row.botId, row.fromBot] : null;
}

/** Every pair of a line, one per asked Orbi of a fan-out (or per asker of several `peer` rows), in the order of the line. */
export function pairsOf(group) {
  const seen = new Set(), out = [];
  for (const hand of group.handoffs || []) {
    if (!hand?.fromBot || !hand.toBot || hand.fromBot === hand.toBot) continue;
    const pair = group.role === 'peer' ? [hand.toBot, hand.fromBot] : [hand.fromBot, hand.toBot];
    if (!seen.has(pair.join())) { seen.add(pair.join()); out.push(pair); }
  }
  if (!out.length) { const one = pairOf(group); if (one) out.push(one); }
  return out;
}

const botIdsOf = group => [...new Set(group.handoffs.map(h => group.role === 'peer' ? h.fromBot : h.toBot))];
const joinNames = items => items.length <= 1 ? items[0] || '' : `${items.slice(0, -1).join(', ')} ${t('und', 'and')} ${items[items.length - 1]}`;

/** What the line says as plain text (for the label of screen readers and tests): `{ main }`. "Nachricht gesendet Bea", "Nachricht gesendet 3 Orbis",
 *  "Nachricht von Bea", for a stopped one "Nachricht gesendet Bea · angehalten". No other state words and no times: the line is quiet. In a group the asker is named: "Ava Nachricht gesendet Bea". */
export function lineText(group, ctx = {}) {
  const hands = group.handoffs, ids = botIdsOf(group);
  const known = ids.map(id => ctx.nameOf?.(id) || '').filter(Boolean);
  const who = ids.length > 2 ? t(`${ids.length} Orbis`, `${ids.length} Orbis`) : joinNames(known.length === ids.length ? known : []) || t('einem Orbi', 'an Orbi');
  const ended = stoppedNote(group);
  if (group.role === 'peer' || group.role === 'reply') return { main: `${prefixOf(group)} ${who}${ended}` };
  const asker = ctx.group ? ctx.nameOf?.(hands[0]?.fromBot) : '';
  return { main: `${asker ? `${asker} ` : ''}${t('Nachricht gesendet', 'Message sent')} ${who}${ended}`.trim() };
}

/** " · angehalten" in both chats; of several handoffs in one line also how many. An answer line says it in front (`prefixOf`), and then only there. */
function stoppedNote({ role, handoffs, told }) {
  const count = role === 'reply' ? 0 : handoffs.filter(h => h.state === 'stopped' && !told?.has(h.id)).length;
  if (!count) return '';
  return ` · ${count < handoffs.length ? t(`${count} von ${handoffs.length} `, `${count} of ${handoffs.length} `) : ''}${stateLabel('stopped')}`;
}

/** The words before the name(s). A reply row of a handoff that ended without an answer says so kindly, in the same quiet grey (no red,
 *  no error): "Keine Antwort von Bea", "Angehalten: Bea". The asking Orbi then tells the person what happens next in its own bubble. */
const NO_ANSWER = new Set(['quiet', 'failed', 'expired']);
export function prefixOf(group) {
  if (group.role === 'sent') return t('Nachricht gesendet', 'Message sent');
  const hands = group.handoffs;
  if (group.role === 'reply' && hands.length) {
    if (allStopped(hands)) return t('Angehalten:', 'Stopped:');
    if (hands.every(h => NO_ANSWER.has(h.state) || h.state === 'stopped')) return t('Keine Antwort von', 'No answer from');
  }
  return t('Nachricht von', 'Message from');
}

const initial = name => esc(String(name || '?').trim().slice(0, 1).toUpperCase());
function orbHtml(botId, size, ctx) {
  const bot = ctx.botOf?.(botId);
  if (bot && ctx.orb) return ctx.orb(bot, size);
  return `<span class="hl-dot" aria-hidden="true">${initial(ctx.nameOf?.(botId))}</span>`;
}

const whoHtml = (ids, ctx, size = 16) => ids.length > 2
  ? `<span class="hl-who"><span class="hl-stack" aria-hidden="true">${ids.slice(0, MAX_AVATARS).map(bot => orbHtml(bot, size, ctx)).join('')}</span>${esc(t(`${ids.length} Orbis`, `${ids.length} Orbis`))}</span>`
  : ids.map(bot => `<span class="hl-who">${orbHtml(bot, size, ctx)}${esc(ctx.nameOf?.(bot) || t('Ein Orbi', 'An Orbi'))}</span>`).join(` ${esc(t('und', 'and'))} `);

/** One line (a group from `groupHandoffs`): a quiet centred sentence with the orb(s) inline. `ctx`: `sayBubble(text, botId, toIds, key)` (chat.js: the asker's sentence as a bubble, the asked Orbis' names as inline mentions; `key` is the line's own, for the focus), `nameOf(botId)`, `botOf(botId)`, `orb(bot, size)` (chat.js: `orbOf`), `age` (ms since the line appeared, for the entry), `fileHtml(file)` (a card for a file of `handoff.files`), `group` (a group chat names the asker). */
export function handoffLineHtml(group, ctx = {}) {
  const first = group.messages[0], id = esc(group.key);
  const entry = Number.isFinite(ctx.age) && ctx.age >= 0 && ctx.age < ENTRY_MS ? ` chat-entry-in" data-entry-age="${Math.round(ctx.age)}` : '';
  const hands = group.handoffs, text = lineText(group, ctx);
  const state = hands.length === 1 ? hands[0].state : hands.some(isWaiting) ? 'working' : 'replied';
  // One pair opens at once; a fan-out (several asked Orbis) opens a small menu with one conversation per Orbi.
  const pairs = pairsOf(group), pair = pairs[0] || null;
  const open = pair ? ` data-handoff-pair="${pairs.map(p => esc(pairHash(...p))).join(' ')}"${pairs.length > 1 ? ` aria-haspopup="menu" data-handoff-names="${esc(pairs.map(p => ctx.nameOf?.(p[1]) || '').join('\n'))}"` : ''}` : '';
  const hint = esc(t('Unterhaltung öffnen', 'Open the conversation'));
  if (!hands.length) {
    // D14: an old row has no handoff. A quiet line with the old words; it opens the pair page when both Orbis are known.
    const other = ctx.nameOf?.(first.fromBot), label = `${group.role === 'sent' ? t('Nachricht gesendet an', 'Message sent to') : t('Nachricht von', 'Message from')} ${other || t('einem Orbi', 'an Orbi')}`;
    const inner = pair ? `<button type="button" class="hl-button"${open} title="${hint}"><span class="hl-text"><em>${esc(label)}</em></span></button>` : `<span><em>${esc(label)}</em></span>`;
    return `<div class="chat-system chat-peer hl-line hl-legacy${entry}" data-message-id="${esc(first.id)}" data-handoff-line="${id}" role="${pair ? 'group' : 'note'}"${pair ? ` aria-label="${esc(label)}"` : ''}>${inner}</div>`;
  }
  const ids = botIdsOf(group);
  const asker = ctx.group && group.role === 'sent' ? `<span class="hl-who">${orbHtml(hands[0].fromBot, 16, ctx)}${esc(ctx.nameOf?.(hands[0].fromBot) || '')}</span> ` : '';
  const prefix = prefixOf(group);
  const busy = hands.some(isWaiting) ? ' aria-busy="true"' : '';
  // The asking Orbi's one sentence ("Das ist Schulkram, also geb ich's an @Schule weiter.") is a normal bubble above the quiet line; the brief never is.
  const say = group.role === 'sent' ? String(hands[0].say || '').trim() : '';
  const bubble = say && ctx.sayBubble ? ctx.sayBubble(say, hands[0].fromBot, ids, group.key) : '';
  // Exactly this line's open handoffs end; an answer that is in cannot be stopped any more.
  const waiting = group.role === 'reply' ? [] : hands.filter(isWaiting);
  const stop = waiting.length ? `<button type="button" class="hl-stop" data-handoff-stop="${waiting.map(h => esc(h.id)).join(' ')}" aria-label="${esc(t(`Anhalten: ${text.main}`, `Stop: ${text.main}`))}">${esc(t('Anhalten', 'Stop'))}</button>` : '';
  return `${bubble}<div class="chat-system chat-peer hl-line${entry}" data-message-id="${esc(first.id)}" data-handoff-line="${id}" data-handoff-ids="${hands.map(h => esc(h.id)).join(' ')}" data-handoff-state="${esc(state)}" data-handoff-role="${esc(group.role)}" role="group" aria-label="${esc(text.main)}"${busy}>`
    + `<button type="button" class="hl-button"${open} title="${hint}"><span class="hl-text"><span class="hl-main">${asker}${esc(prefix)}</span> ${whoHtml(ids, ctx)}${esc(stoppedNote(group))}</span></button>${approvalHtml(group, ctx)}${stop}</div>`;
}

/** The routing line of a group request: "Bea übernimmt, Nova hat mitgedacht", closed by default; opened it lists the texts of the members
 *  that spoke without the voice (D15). `ctx`: as `handoffLineHtml`, `age`, `fileHtml(file)` for the files of a member's text. */
export function routeLineHtml(item, ctx = {}) {
  const message = item.message, id = esc(item.key), open = isOpen(item.key), body = `hl-${id}`;
  const entry = Number.isFinite(ctx.age) && ctx.age >= 0 && ctx.age < ENTRY_MS ? ` chat-entry-in" data-entry-age="${Math.round(ctx.age)}` : '';
  const label = String(message.text || '').trim();
  const rows = item.members.map(member => {
    const name = ctx.nameOf?.(member.sender) || t('Ein Orbi', 'An Orbi');
    const text = String(member.text || '').trim();
    const files = member.attachments?.length && ctx.fileHtml ? `<div class="hl-part hl-files">${member.attachments.map(file => ctx.fileHtml(file)).join('')}</div>` : '';
    return `<div class="hl-row" data-member-id="${esc(member.id)}">${orbHtml(member.sender, 20, ctx)}<div class="hl-row-body"><b class="hl-name">${esc(name)}</b>${text ? `<div class="hl-part">${markdownHtml(text, { sourceChips: true })}</div>` : ''}${files}</div></div>`;
  }).join('');
  if (!rows) return `<div class="chat-system chat-peer hl-line hl-route${entry}" data-message-id="${esc(message.id)}" data-route-line="${id}" role="note"><span><em>${esc(label)}</em></span></div>`;
  return `<div class="chat-system chat-peer hl-line hl-route${entry}" data-message-id="${esc(message.id)}" data-route-line="${id}" data-request-id="${esc(message.requestId)}" role="group" aria-label="${esc(label)}">`
    + `<button type="button" class="hl-button" aria-expanded="${open}" aria-controls="${body}" data-handoff-toggle="${id}"><span class="hl-text"><span class="hl-main">${esc(label)}</span></span></button>`
    + `<div class="hl-panel" id="${body}" role="region" aria-label="${esc(label)}"><div class="hl-inner">${rows}</div></div></div>`;
}

const bound = new WeakSet();
/** A handoff line opens the pair page, its "Anhalten" calls `stop(id)`; a routing line opens and closes its panel. Call once on a stable element (the message column); a re-render of its content keeps working, and a routing line the person opened stays open (`isOpen`). */
export function bindHandoffLines(root, { stop } = {}) {
  if (!root || bound.has(root)) return;
  bound.add(root);
  root.addEventListener('click', event => {
    const halt = event.target.closest?.('[data-handoff-stop]');
    if (halt && root.contains(halt)) {
      halt.disabled = true; // the changed state draws the line anew
      Promise.all(halt.dataset.handoffStop.split(' ').map(id => stop?.(id))).catch(() => { halt.disabled = false; });
      return;
    }
    const pair = event.target.closest?.('[data-handoff-pair]');
    if (pair && root.contains(pair)) {
      const hashes = pair.dataset.handoffPair.split(' '), names = (pair.dataset.handoffNames || '').split('\n');
      if (hashes.length === 1) { location.hash = hashes[0]; return; }
      if (closeMenuAt(pair)) return; // a second press on the line closes its menu
      openContextMenu(pair, {
        label: t('Unterhaltung öffnen', 'Open the conversation'), placement: 'bottom center',
        items: hashes.map((hash, i) => ({ id: hash, label: t(`Mit ${names[i] || 'einem Orbi'}`, `With ${names[i] || 'an Orbi'}`) })),
        onAction: hash => { location.hash = hash; },
      });
      return;
    }
    const button = event.target.closest?.('[data-handoff-toggle]');
    if (!button || !root.contains(button)) return;
    const key = button.dataset.handoffToggle, next = button.getAttribute('aria-expanded') !== 'true';
    button.setAttribute('aria-expanded', String(next));
    if (next) openLines.add(key); else openLines.delete(key);
  });
}

/** The Orbi's own text bubble of this request right before a handoff line already announces it: an interim, or the final
 *  that took the interim's place. */
export const saidBefore = (before, sent) => before?.role === 'bot' && !before.error && !before.card && Boolean(String(before.text || '').trim())
  && (before.msgKind === 'interim'
    ? before.requestId == null || sent?.requestId == null || before.requestId === sent.requestId
    // A final counts only as the promoted interim of this request: the same request when both say so, else written moments before
    // the handoff (a promoted row keeps the interim's time). An earlier turn's answer is not the announcement.
    : before.msgKind === 'final' && (before.requestId != null && sent?.requestId != null
      ? before.requestId === sent.requestId
      : Math.abs(Number(sent?.createdAt) - Number(before.createdAt)) <= 20000));
/** A text of an Orbi: its bubble in a direct chat (role 'bot'), a member's line in a group (a sender, no status row, no hidden member text, no handoff row). */
export const fromOrbi = message => message.role === 'bot' || (message.role == null && message.sender != null && !message.kind && message.msgKind !== 'member' && message.msgKind !== 'handoff');

/** Work the user stopped ends with one quiet line (the server stores it), never a bubble. */
export function stopLineHtml(message) {
  return `<div class="chat-system" data-message-id="${esc(message.id)}" data-stopped role="note"><span><em>${esc(t('Angehalten', 'Stopped'))}</em></span></div>`;
}
