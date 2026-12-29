// The pair page (pair.js): everything two Orbis ever wrote to each other, laid out like a chat. Pure functions: the handoffs the server
// sends (`GET /api/pairs/:a/:b`, see docs/api.md) become time-ordered rows, and the rows become HTML. Never shown: ids, paths, the
// brief's frame or the file list (the server strips them); the files the asked Orbi showed are the chat's file cards. Styles: pair.css (classes only).
import { esc } from './core/ui.js';
import { serverText, t } from './core/i18n.js';
import { markdownHtml } from './core/markdown.js';
import { dayBefore } from './core/plan-time.js';
import { gotAnswer, stateLabel, WAITING } from './handoff-line.js';
export { pairHash, pairOf, parsePairHash } from './handoff-line.js';

const GAP_MS = 30 * 60000; // a longer pause (or a new day) gets its own time label, like in the chat

/** Rows of the page, oldest first: `{ key, from, text, at, files?, pending? }` is a bubble (a brief, an answer with the files the asked Orbi showed,
 *  or a correction; `pending` while it has not reached the asked Orbi), `{ key, status, handoff, at }` a quiet
 *  line for a job that has no answer (yet): still waiting, working, or ended without one, also under the files it showed meanwhile. */
export function pairRows(handoffs) {
  const rows = [];
  for (const h of handoffs || []) {
    const start = Number(h.createdAt) || 0, end = Number(h.finishedAt) || start, files = h.files || [];
    if (h.brief) rows.push({ key: `b${h.id}`, from: h.fromBot, text: h.brief, at: start });
    for (const [i, note] of (h.notes || []).entries()) if (note.text) rows.push({ key: `n${h.id}-${i}`, from: h.fromBot, text: note.text, at: Number(note.at) || start, pending: note.delivered === false && WAITING.has(h.state) });
    // The answer, and the files the asked Orbi showed while it worked (a diff, a table): the chat's file cards under its bubble.
    if (h.reply || files.length) rows.push({ key: `r${h.id}`, from: h.toBot, text: h.reply || '', files, at: end });
    // No answer text: the quiet line says where the job stands (working, waiting for the approval, failed), under the files it
    // showed so far (same time, pushed after them). An answer without text that showed files needs none: the files are its answer.
    if (!h.reply && !(files.length && gotAnswer(h))) rows.push({ key: `s${h.id}`, status: h.state, handoff: h, at: WAITING.has(h.state) ? start : end });
  }
  return rows.map((row, index) => ({ ...row, index })).sort((x, y) => x.at - y.at || x.index - y.index);
}

/** "Heute 7:28": the label above a stretch of messages. */
export function timeLabel(at, locale, now = new Date()) {
  const date = new Date(at), yesterday = dayBefore(now);
  const day = date.toDateString() === now.toDateString() ? t('Heute', 'Today') : date.toDateString() === yesterday.toDateString() ? t('Gestern', 'Yesterday')
    : date.toLocaleDateString(locale, { day: 'numeric', month: 'long', year: date.getFullYear() !== now.getFullYear() ? 'numeric' : undefined });
  return `${day} ${date.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' })}`;
}

const md = text => markdownHtml(text, { sourceChips: true });

function statusHtml(row, ctx) {
  const h = row.handoff, name = ctx.nameOf?.(h.toBot) || t('Ein Orbi', 'An Orbi');
  let body;
  if (h.approval != null && WAITING.has(h.state)) body = `${esc(t(`${name} wartet auf deine Freigabe.`, `${name} is waiting for your approval.`))} <a class="pair-approval" href="#bot=${esc(h.toBot)}">${esc(t(`Zur Freigabe im Chat von ${name}`, `Open it in ${name}'s chat`))}</a>`;
  else if (WAITING.has(h.state)) body = esc(h.state === 'working' ? t(`${name} arbeitet daran …`, `${name} is working on it …`) : t(`${name} hat die Nachricht noch nicht gelesen …`, `${name} has not read the message yet …`));
  else body = esc(serverText(h.reason) || stateLabel(h.state));
  return `<div class="pair-status" data-handoff-state="${esc(h.state)}" data-handoff-id="${esc(h.id)}" role="note">${body}</div>`;
}

/** The whole conversation as HTML. `ctx`: `nameOf(botId)`, `botOf(botId)`, `orb(bot, size)`, `colorOf(bot)` (the palette name of the Orbi's colour), `fileHtml(file)` (chat.js: the file card), `locale`, `now` (a Date, for tests). */
export function pairHtml(handoffs, ctx = {}) {
  const rows = pairRows(handoffs), out = [];
  let run = null, lastAt = null;
  const close = () => {
    if (!run) return;
    const color = run.color ? ` data-color="${esc(run.color)}"` : '';
    out.push(`<div class="pair-run" data-sender="${esc(run.from)}"${color}>${run.avatar}<div class="pair-col"><b class="pair-name"${color}>${esc(run.name)}</b>${run.items.join('')}</div></div>`);
    run = null;
  };
  for (const row of rows) {
    if (lastAt == null || row.at - lastAt > GAP_MS || new Date(row.at).toDateString() !== new Date(lastAt).toDateString()) { close(); out.push(`<div class="pair-time">${esc(timeLabel(row.at, ctx.locale, ctx.now))}</div>`); }
    lastAt = row.at;
    if (row.status) { close(); out.push(statusHtml(row, ctx)); continue; }
    if (!run || run.from !== row.from) {
      close();
      const bot = ctx.botOf?.(row.from);
      run = { from: row.from, name: ctx.nameOf?.(row.from) || t('Ein Orbi', 'An Orbi'), color: bot && ctx.colorOf ? ctx.colorOf(bot) : '', avatar: `<span class="pair-avatar" aria-hidden="true">${bot && ctx.orb ? ctx.orb(bot, 28) : ''}</span>`, items: [] };
    }
    const bubble = row.text ? `<div class="chat-bubble bot" tabindex="0">${md(row.text)}</div>` : '';
    const files = row.files?.length && ctx.fileHtml ? `<div class="pair-files">${row.files.map(file => ctx.fileHtml(file)).join('')}</div>` : '';
    // A correction the asked Orbi has not received yet (it comes with its next step): said quietly under the bubble.
    const pending = row.pending ? `<small class="pair-pending">${esc(t('Kommt beim nächsten Schritt an', 'Arrives with the next step'))}</small>` : '';
    run.items.push(`<article class="pair-entry" data-pair-row="${esc(row.key)}">${bubble}${files}${pending}</article>`);
  }
  close();
  return out.join('');
}
