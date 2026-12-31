import { api, botById, can, currentBot, groupById, failure, nav, store, stateIsLoaded, applyAppSettings, paysSelf, toast, selectChat, putBot, putGroup, putSavedBot, hasNative, nativeInvoke, chatInView, resync, RESYNC_RETRY_MS, REOPEN_MAX_MS } from './core/app.js';
import { dayBefore, onNewDay } from './core/plan-time.js';
import { $, esc, loadingRing, copyText, closePops, reducedMotion, confirmDialog, modal, germanError, isReplacedCard, ghost, ghostFadeOut, ms, curve, setBusy, ringWhile, closeButton, composing, dropdownHtml, watchRows } from './core/ui.js';
import { brandLogo, svg } from './core/icons.js';
import { batchCardHtml, batchEvent, createBatchState, syncBatchCard } from './core/batch-card.js';
import { approvalCardHtml, clickAction, createState, focusQuestion, isConfirmation, keyAction, normalizeQuestions, optionOf, reduce, syncCard } from './core/approval-card.js';
import { chatVoice, lang, serverText, speak, t } from './core/i18n.js';
import { mountAll, orb, O, setState, liven } from './core/orbi.js';
import { HARNESS_LABELS, approvalMode, approvalModeItems, canAlwaysAllow } from './core/models.js';
import { loadAuth, openLogin } from './login.js';
import { dictationSource, refreshMacDictation, macDictationProblem, transcribeOnMac } from './core/dictation.js';
import { EFFORT, PROGRAM, closeModelPicker, loadProgramModels, modelCache, modelLabel, modelLogo, mountModelPicker, saveEffort, startEffort } from './core/model-picker.js';
import { namesAsMentions, pillify } from './core/mentions.js';
import { bindMarkdown, inlineMarkdown, markdownHtml, plainPreview } from './core/markdown.js';
import { fileOfPath, openOnMac, withoutCardChips } from './core/mac-file.js';
import { bindChatSources } from './core/chat-source.js';
import { setText as setShimmerText, textShimmerHtml } from './core/text-shimmer.js';
import { emojiReactionButtonHtml, reactionLabel } from './core/emoji-reaction-button.js';
import { FOLDER_TYPE, chatAttachmentGroupHtml, createChatAttachmentGroup, createChatAttachmentInput, folderMeta, groupPickedFolder, prepareFolder, readDroppedItems } from './core/chat-attachment.js';
import { closeMenuAt, contextMenuHtml, moveMenuAnchor, openContextMenu, openMenuAnchor } from './core/context-menu.js';
import { openEmojiPicker } from './core/emoji-picker.js';
import { closeAllPopovers, foldPanel, isKeyboardModality, listNavigation, openPopover, pressStates } from './core/popover.js';
import { bindFileDrop, ignoreStrayDrops } from './core/drop-zone.js';
import { loadChatMissions } from './core/missions.js';
import { answerOf, drawRows, redrawRow, sameRequest } from './core/feed-rows.js';
import { createUnreadPill, handoffLineOf, NEAR_BOTTOM } from './core/unread-pill.js';
import { approvalLabel, cutNote, deletionTitle, fileNotes, readableDetail } from './core/approval-text.js';
import { COUNTRIES, SECRET_FIELDS, readableSiteName, vaultFieldError } from './core/secret-fields.js';
import { cardKey, loadClosedCards, saveClosedCards } from './core/closed-cards.js';
import { forgetSend, joinDictation, pastedFiles, recipientsOf, DRAFTS_KEY, FILES_KEY, OUTBOX, loadDrafts, loadFiles, loadMailEdits, loadSends, saveDraft, saveFiles, saveMailEdit, saveSend, uploadFile, uploadName } from './core/composer-text.js';
import { blockHtml, blockParts, hydrate as hydrateBlocks, wire as wireBlocks, SHOP_KINDS } from './core/blocks.js';
import { askCart, cartOf, setCart } from './core/cart.js';
import { createCartPill, openCart } from './core/cart-window.js';
import { brandOf, cardBrand, logoHtml as brandLogoHtml } from './core/brand-logos.js';
import { MARKS } from './core/brand-marks.js';
import { bindHandoffLines, fromOrbi, groupChatItems, groupHandoffs, handoffLineHtml, routeLineHtml, saidBefore, stopLineHtml, toldStops } from './handoff-line.js';
import { decodeText, extensionOf, fileSizeLabel, fileThumbnailHtml, observeFileThumbnails, openFilePreview, previewKind } from './core/file-preview.js';
import { deleteTarget, groupFigure, liveMembers, onServerEvent, openGroupEditor, orbOf, lookOf, showContextMenu } from './orbis.js';

// Chat area 1:1 from Figma "Orbit · App 1:1": frames 01_01-01_06 (chat window) and 02.01-02.16
// (cards, menus, model picker, composer states). Layout numbers live in chat.css.
const HIDDEN = new Set(['wake', 'event', 'group', 'checkin']);
/** The mark on the start line of a routine run by hand that found nothing: not a card of its own. */
const onlyQuiet = card => card.quiet === true && !card.kind;
const isHidden = message => HIDDEN.has(message.role) || message.card?.kind === 'moved' || message.cardAnswer === true || isReplacedCard(message); // a card answer shows inside its card only
/** The one button of an error message (card {kind:'error', fix}): its label per fix id; the click is in the feed handler. */
const ERROR_FIXES = { login: () => t('Anmelden', 'Sign in'), key: () => t('Schlüssel ändern', 'Change key'), model: () => t('Modell wählen', 'Choose model'), retry: () => t('Erneut versuchen', 'Try again') };
const SYSTEM_ROLES = new Set(['routine', 'peer', 'reply', 'sent']);
const QUICK = ['👍', '❤️', '😂', '🎉', '🙏', '👀'];
/** Saved address and card facts for the forms (`secrets/{id}/form-values`), loaded once per entry. */
const formValues = new Map();
/** A failed read is asked for again with a later redraw, but not with every one. */
const READ_AGAIN_MS = 10_000;
const forgetLater = (map, id) => setTimeout(() => map.delete(id), READ_AGAIN_MS);
function formValuesOf(id) {
  if (!id) return null;
  if (!formValues.has(id)) {
    formValues.set(id, null);
    api(`secrets/${encodeURIComponent(id)}/form-values`, 'GET', undefined, true).then(entry => { formValues.set(id, entry.values); scheduleRender(); }).catch(() => forgetLater(formValues, id));
  }
  return formValues.get(id);
}
const PAY_STATES = {
  paying: () => t('Wird bezahlt …', 'Paying …'), paid: () => t('Bezahlt', 'Paid'), declined: () => t('Karte abgelehnt, nichts bezahlt', 'Card declined, nothing paid'),
  screen: () => t('Bitte selbst auf dem Bildschirm bezahlen', 'Please pay on the screen yourself'), expired: () => t('Abgelaufen, nichts bezahlt', 'Expired, nothing paid'),
  cancelled: () => t('Abgebrochen', 'Cancelled'), readdress: () => t('Andere Adresse – der Orbi stellt den Kauf neu zusammen', 'Another address – the Orbi prepares the purchase again'),
  price_changed: () => t('Preis geändert, neue Karte unten', 'Price changed, new card below'),
  replaced: () => t('Ersetzt, neue Karte unten', 'Replaced, new card below'),
  confirming: () => t('Danke, der Orbi trägt es ein', 'Thanks, the Orbi is recording it'),
  unknown: () => paysSelf() ? t('Bestellung nicht bestätigt, bitte im Shop nachsehen', 'Order not confirmed, please check the shop') : t('Unklar, ob bezahlt. Prüf Bank oder Bestellmail.', 'Unclear whether paid. Check your bank or order mail.'), failed: () => t('Nicht abgeschickt, nichts bezahlt', 'Not sent, nothing paid'),
};
// payChoice: the card picked in a pay card (entry id or 'new'); payNoSave: new cards the user does not want kept;
// payDefaultAddress: pay cards whose typed address the user wants for later purchases too.
const payErrors = new Map(), payChoice = new Map(), payNoSave = new Set(), payAddressBusy = new Set(), payOpen = new Map(), payNewAddress = new Set(), payDefaultAddress = new Set();
// What the user chose and typed for the card while giving a new address: the Orbi sends a new pay card for it, which
// starts with the same card (or the typed card fields). Only in this page's memory, never sent; dropped after 30 minutes.
let payCarry = null;
// Orbi colours (Figma "orbi/<farbe>"): light and dark body colour of every palette entry.
const COLORS = {
  rot: ['#d93a3d', '#e84447'], orange: ['#df6521', '#e87031'], gelborange: ['#cf811e', '#e9993a'], limette: ['#8fb82f', '#a5d046'],
  gruen: ['#43a561', '#5ac078'], tuerkis: ['#43a191', '#55b5a4'], himmel: ['#199ecd', '#32b3e6'], blau: ['#3378ec', '#3e82f4'],
  indigo: ['#4f5ae0', '#626df5'], violett: ['#8152eb', '#895df3'], fuchsia: ['#b53acb', '#c849e4'], pink: ['#de3a8e', '#e74897'],
  braun: ['#8a6038', '#996e42'], grau: ['#6b7483', '#7d8797'], weiss: ['#ffffff', '#e8e8ea'],
};
const MAX_FILE = 25 * 1024 * 1024;
const MAX_FILES = 20;
const MAX_DRAFT_FILES = 10;
const draftUploads = new Set();
const busyCards = new Map(); // ids of cards whose request is on its way -> the pressed button: it turns and the others stay off, also over a re-render
const waits = (id, what) => { const on = busyCards.get(id); return { cls: on === what ? ' busy' : '', attrs: on ? ` disabled${on === what ? ' aria-busy="true"' : ''}` : '' }; };
// An empty Bcc row stays out of the way (only An and Cc show) until the send menu adds it; a filled one always shows.
const ccOpened = new Set(), bccOpened = new Set();
const isMail = card => /mail|outlook/i.test(card.channel || '');
const bccShownOf = message => !!message.card.bcc?.length || bccOpened.has(String(message.id)) || !!mailEdits.get(String(message.id))?.fields.bcc?.value;
const ccShownOf = message => !!message.card.cc?.length || ccOpened.has(String(message.id)) || !!mailEdits.get(String(message.id))?.fields.cc?.value;
// What was typed into an open draft, over a change of the chat and a reload: what the card shows is what "Senden" sends.
const mailEdits = loadMailEdits();
function setMailEdit(id, edit) { if (edit) mailEdits.set(id, edit); else mailEdits.delete(id); saveMailEdit(id, edit); }
/** Keeps what stands in a draft field now; the draft's own text is no edit. */
function noteMailEdit(field) {
  const id = field.closest('[data-message-id]')?.dataset.messageId; if (!id) return;
  const { [field.dataset.df]: old, ...fields } = mailEdits.get(id)?.fields || {};
  if (isTyped(field)) fields[field.dataset.df] = { value: field.value, base: field.defaultValue };
  else if (!old) return;
  setMailEdit(id, Object.keys(fields).length ? { chat: activeKey, fields } : null);
}
/** Puts it back into a card that is drawn again, unless the draft itself has another text since. */
function showMailEdit(field) {
  const edit = mailEdits.get(field.closest('[data-message-id]')?.dataset.messageId)?.fields[field.dataset.df];
  if (!edit) return;
  if (edit.base === field.defaultValue) field.value = edit.value;
  else noteMailEdit(field);
}
const emptyGroup = cur => cur?.type === 'group' && !liveMembers(cur.chat).length;
const addMemberText = t('Füge zuerst einen Orbi zur Gruppe hinzu.', 'Add an Orbi to the group first.');
const keyOf = (type, id) => `${type}:${id}`;
const current = () => {
  const state = store.get();
  const chat = state.currentType === 'group' ? groupById(state.current?.id) : botById(state.current?.id);
  return chat ? { chat: { ...state.current, ...chat }, type: state.currentType, key: keyOf(state.currentType, chat.id) } : null;
};
const locale = lang === 'en' ? 'en-GB' : 'de-DE';
const when = at => new Date(at).toLocaleString(locale, { dateStyle: 'medium', timeStyle: 'short' });
const safeUrl = value => {
  try { const url = new URL(value); return url.protocol === 'https:' ? esc(url.href) : '#'; } catch { return '#'; }
};
const rgb = hex => { const value = String(hex || '').replace('#', ''); const full = value.length === 3 ? [...value].map(c => c + c).join('') : value; return [0, 2, 4].map(i => parseInt(full.slice(i, i + 2), 16) || 0); };
export function colorOf(bot) {
  const look = lookOf(bot), hex = look.color || O.BASE_COLORS?.[O.shapeOf(look.shape)]?.light || '#de3a8e', [r, g, b] = rgb(hex);
  let best = 'pink', distance = Infinity;
  for (const [name, values] of Object.entries(COLORS)) for (const value of values) {
    const [r2, g2, b2] = rgb(value), d = (r - r2) ** 2 + (g - g2) ** 2 + (b - b2) ** 2;
    if (d < distance) { distance = d; best = name; }
  }
  return best;
}
const closedCards = loadClosedCards();
// Maintainer rule: no server codes, English error texts, IDs, paths or JSON in the UI.
const humanKey = key => String(key).replace(/([a-z])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').trim().replace(/^\w/, c => c.toUpperCase());
/** Approval details: tool names and JSON arguments become plain "Feld: Wert" lines. */
function readable(text) {
  let value = String(text || '').trim().replace(/^[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+\s*[:(]?\s*/, '');
  const start = value.indexOf('{');
  if (start >= 0) {
    try {
      const data = JSON.parse(value.slice(start).replace(/\)\s*$/, ''));
      const lines = [];
      const walk = (object, prefix = '') => Object.entries(object || {}).forEach(([key, item]) => {
        if (item && typeof item === 'object' && !Array.isArray(item)) walk(item, `${prefix}${humanKey(key)} · `);
        else lines.push(`${prefix}${humanKey(key)}: ${Array.isArray(item) ? item.join(', ') : item}`);
      });
      walk(data);
      value = [value.slice(0, start).trim(), ...lines].filter(Boolean).join('\n');
    } catch {}
  }
  return value;
}
const PLUGIN_NAMES = { gmail: 'Gmail', googlecalendar: t('Google Kalender', 'Google Calendar'), googledrive: 'Google Drive', slack: 'Slack', github: 'GitHub', notion: 'Notion', todoist: 'Todoist', outlook: 'Outlook', whatsapp: 'WhatsApp', linear: 'Linear', spotify: 'Spotify', figma: 'Figma', '1password': '1Password' };
function closeCard(message) {
  closedCards.add(cardKey(message));
  saveClosedCards(closedCards);
}

// Chat text is the HeroUI Markdown (core/markdown.js: code blocks, path chips, tables, task lists, https-only links;
// bare https links become Chat Source chips). One delegated handler copies code and paths (bindMarkdown in build()).
const markdown = text => markdownHtml(text, { sourceChips: true });

const detailsOpen = new Map(); // detailsKey → the user opened or closed the "Details" of a card; a redraw keeps that
/** The state is part of it: "Details" read before "Erlauben" do not keep the decided card open. */
const detailsKey = details => { const card = details.closest('[data-message-id]'); return `${activeKey}:${card?.dataset.messageId}:${card ? stateOf(card) : ''}`; };
const collapsing = new Map();
const SETTLE_MS = 500; // how long a card that was just decided counts as settling (its height, its tick)
const CARDS = ':is(.chat-card, .approval-card)[data-message-id]';
/** What a card waits for: the user ('open'), something on its way ('busy': sending, paying) or nothing any more ('done'). */
/** A still copy of what a card says, to fade out when the card changes. Not of one with typed values. */
function contentGhost(card) {
  const content = card.matches('.approval-card') && !card.querySelector('input, textarea, select') && card.querySelector(':scope > .approval-card__content');
  if (!content) return null;
  const copy = ghost(content, card);
  for (const el of [copy, ...copy.querySelectorAll('*')]) for (const name of ['id', 'data-approval', 'data-focus-key']) el.removeAttribute(name);
  copy.classList.add('card-ghost');
  return copy;
}
const stateOf = card => { const result = card.querySelector('.chat-result'); return !result ? (card.matches('.batch-card[data-done]') ? 'done' : 'open') : result.hasAttribute('data-busy') ? 'busy' : 'done'; };
const messages = new Map(), loaded = new Set(), hasMore = new Map(), drafts = loadDrafts(), replies = new Map(), attachments = new Map();
/** The unsent text of chat `key`; it is kept in this browser too, so a reload does not lose it. An empty text removes it. */
function setDraft(key, value) {
  drafts.delete(key);
  if (value) drafts.set(key, value);
  saveDraft(key, value);
  const edit = editingSend(key);
  if (edit && !value && !replies.has(key) && !attachments.get(key)?.length) removeSend(key, edit);
}
const live = new Map(), seen = new Map(), animated = new Map();
const PAGE = 200; // the server's default page of messages (docs/api.md); a full page means there may be older ones
const BACK_PAGE = 500; // the most the server gives in one page: for reading back to a given message
const oldestId = list => list.reduce((id, message) => Math.min(id, message.id), Infinity);
const messagesPath = chat => `${chat.type === 'group' ? 'groups' : 'bots'}/${chat.chat.id}/messages`;
const loadErrors = new Map(), olderErrors = new Set(), outbox = loadSends(), connectOpened = new Map(), pluginInfo = new Map();
const editingSend = key => outbox.get(key)?.find(item => item.editing);
for (const [key, files] of loadFiles()) attachments.set(key, files.map(file => ({ ...file, localId: crypto.randomUUID() }))); // uploaded before a reload, not sent yet
for (const [key, items] of outbox) {
  const item = items.find(entry => entry.editing);
  if (!item) continue;
  if (item.reply) replies.set(key, item.reply);
  attachments.set(key, item.files.map(file => ({ ...file, localId: crypto.randomUUID() })));
}
const ENTRY_MS = 220, NEW_MS = 900, LIVE_MS = 220, STAGGER_MS = 420; // entry animation of a new message; minimum gap between messages of the Orbi
let cartPill = null; // how much is in the open Orbi's cart (core/cart-window.js)
let unreadPill = null; // the round button back to the end of the chat, with the count of new messages (core/unread-pill.js)
let resyncTimer = 0, resyncDelay = RESYNC_RETRY_MS; // a resync that could not read the open chat
let activeKey = '', shownKey = '', loadSequence = 0, resyncSequence = 0, loadingOlder = false, connectTimer = null;
const connectedPlugins = { list: [], at: 0 };

function mapFor(key, create = false) {
  if (!messages.has(key) && create) messages.set(key, new Map());
  return messages.get(key);
}
function listFor(key) {
  return [...(mapFor(key)?.values() || [])].sort((a, b) => a.at - b.at || (typeof a.id === 'number' && typeof b.id === 'number' ? a.id - b.id : typeof a.id === 'number' ? -1 : 1));
}
function groupAvatar(group, size = 28) { return groupFigure(size, group); }
function avatar(chat, type, size = 28) { return type === 'bot' ? orbOf(chat, size) : groupAvatar(chat, size); }
function currentMessages() { return mapFor(activeKey); }
const batchStates = new Map(); // approvalId -> what this window has ticked and typed on a batch card
const batchStateOf = id => batchStates.get(id) || batchStates.set(id, createBatchState()).get(id);
const deciding = new Map(); // approvalId -> the answer on its way ('allow' | 'deny' | 'always'): no tick before the server's
const groupSteps = new Map(); // question card set (chat key + first card id) -> approval-card state { step, value, sent, swapAt }
const answerMessages = new Set(); // messages carrying a question group's answers: shown in the card, not in the chat
const messageById = id => currentMessages()?.get(Number(id)) || currentMessages()?.get(id);

function build() {
  const main = $('.main');
  if (!main || $('#chatView')) return;
  const top = document.createElement('header'); top.className = 'top chat-top';
  // No menu button of its own in a narrow window: the window bar's sidebar button (sidebar.js toggleSide) opens the navigation there.
  top.innerHTML = `<button class="identity" id="pill" title="${t('Details ein- oder ausblenden', 'Show or hide details')}" aria-expanded="false"><span id="chatAvatarNew"></span><span class="identity-copy"><b id="chatName">OrbitBot</b></span><span class="identity-arrow" aria-hidden="true">${svg('chevr', 14)}</span></button>
    <div class="top-actions"><span class="connection" id="connection" title="${t('Live-Verbindung', 'Live connection')}"><i></i><span>${t('Verbinde …', 'Connecting …')}</span></span><button type="button" class="round glass" id="chatMore" title="${t('Menü für diesen Chat', 'Menu for this chat')}" aria-label="${t('Menü für diesen Chat', 'Menu for this chat')}" aria-haspopup="menu" hidden>${svg('dots', 16)}</button></div>`;
  main.prepend(top);
  const pill = $('#pill');

  const view = document.createElement('section'); view.id = 'chatView'; view.className = 'chat-view';
  view.dataset.dropLabel = t('Dateien oder Ordner hier loslassen', 'Drop files or folders here');
  view.innerHTML = `
    <div class="chat-group-hint" id="chatGroupHint" hidden><span></span><button type="button" class="btn small" data-group-hint="add">${t('Orbi hinzufügen', 'Add Orbi')}</button><button type="button" class="btn small danger" data-group-hint="delete">${t('Gruppe löschen', 'Delete group')}</button></div>
    <div class="chat-scroll" id="chatFeed" data-history role="log" aria-label="${t('Chatverlauf', 'Chat history')}" aria-live="off"><div id="chatColumn"></div></div>
    <div class="sr-only" id="chatAnnounce" role="status" aria-live="polite" aria-atomic="true"></div>
    <div class="chat-composer" id="chatComposer"><div class="chat-composer-inner">
      <p class="chat-error" id="chatError" role="alert" hidden></p>
      <div class="chat-paused" id="chatPaused" role="status"></div>
      <form class="chat-bar" id="chatForm"><div class="chat-mentions popover-in-place" id="chatMentions" role="listbox" aria-label="${t('Erwähnen', 'Mention')}" hidden></div>
        <div class="chat-reply" id="chatReply">${svg('reply', 14)}<span class="chat-reply-copy" id="chatReplyText"></span>${closeButton({ label: t('Doch nicht darauf antworten', 'Do not reply to this'), attrs: `id="chatReplyX" title="${t('Doch nicht darauf antworten', 'Do not reply to this')}"`, small: true })}</div>
        <div class="chat-attachment-list" id="chatAttachments" aria-label="${t('Anhänge', 'Attachments')}"></div>
        <div class="chat-bar-row" id="chatRow">
        <button type="button" class="chat-round" id="chatAttach" title="${t('Anhängen', 'Attach')}" aria-label="${t('Anhängen', 'Attach')}" aria-haspopup="menu" aria-expanded="false">${svg('plus', 18)}</button>
        <button type="button" class="chat-round" id="chatMode" aria-haspopup="menu" aria-expanded="false" hidden>${svg('lockOpen', 16)}</button>
        <div class="chat-input-field"><div class="chat-marked" id="chatMarked" aria-hidden="true"></div><textarea id="chatInput" rows="1" autocomplete="off" placeholder="${t('Nachricht schreiben', 'Write a message')}" aria-label="${t('Nachricht', 'Message')}" aria-autocomplete="list" aria-controls="chatMentions"></textarea></div>
        <button type="button" class="chat-model" id="chatModel" title="${t('Modell wählen', 'Choose a model')}" aria-label="${t('Modell wählen', 'Choose a model')}" aria-haspopup="dialog" hidden></button>
        <button type="button" class="chat-round" id="chatMic" title="${t('Diktieren', 'Dictate')}" aria-label="${t('Diktieren', 'Dictate')}">${svg('mic', 18)}</button>
        <button type="submit" class="chat-round" id="chatSend" data-mode="send" title="${t('Senden', 'Send')}" aria-label="${t('Senden', 'Send')}"><i class="ico-send">${svg('arrowup', 18)}</i><i class="ico-stop">${svg('stop', 14)}</i></button>
        <div class="chat-dictation" id="chatDictation" aria-live="polite" inert>
          ${closeButton({ label: t('Diktat verwerfen', 'Discard dictation'), attrs: `data-dictation-discard title="${t('Diktat verwerfen', 'Discard dictation')}"`, small: true })}
          <span class="chat-wave" aria-hidden="true">${'<i></i>'.repeat(32)}</span>
          <span class="chat-dictation-status"><span class="chat-dictation-time">0:00</span></span>
          <button type="button" class="chat-round chat-dictation-ok" data-dictation-ok title="${t('Diktat einfügen', 'Insert dictation')}" aria-label="${t('Diktat einfügen', 'Insert dictation')}">${svg('check', 16)}</button>
        </div>
        </div>
      </form>
    </div></div>`;
  main.append(view);

  pill.addEventListener('click', event => {
    const cur = current(); if (!cur) return;
    event.preventDefault();
    const open = !!nav.get().panel; // the same for an Orbi and a group: the right panel; the menu is behind "…" and the right click
    nav.setPanel(open ? null : 'overview');
  });
  nav.subscribe(state => pill.setAttribute('aria-expanded', String(!!state.panel))); // however the panel was opened or closed
  $('#chatGroupHint').addEventListener('click', event => {
    const cur = current(), action = event.target.closest('[data-group-hint]')?.dataset.groupHint;
    if (cur?.type !== 'group') return;
    if (action === 'add') openGroupEditor(cur.chat);
    else if (action === 'delete') deleteTarget('group', cur.chat.id);
  });
  $('#chatMore').addEventListener('click', event => {
    const cur = current(); if (!cur) return;
    event.preventDefault();
    showContextMenu(cur.type, cur.chat.id, { anchor: $('#chatMore') });
  });
  // Only the pill itself has the menu; a right-click on the free room around it does nothing.
  document.addEventListener('contextmenu', event => {
    const cur = current();
    if (!cur || !event.target.closest?.('#pill')) return;
    event.preventDefault(); event.stopPropagation();
    showContextMenu(cur.type, cur.chat.id, { x: event.clientX, y: event.clientY });
  }, true);
  window.addEventListener('orbit:compose', composeText);
  window.addEventListener('orbit:approval-mode', event => saveApprovalMode(event.detail.id, event.detail.mode)); // Settings > Freigaben
  window.addEventListener('orbit:card-send', event => {
    const cur = current(), text = event.detail?.text?.trim();
    if (!cur || cur.key !== activeKey || !text) return;
    // A card's request goes only to the chat the card is in. A dialog opened from it can stay open while another chat
    // opens (⌘K, a link): then nothing is sent, and the dialog says why.
    if (event.detail.chat !== cur.key) { event.detail.moved = true; return; }
    event.preventDefault();
    // Card requests never inherit the composer draft, reply or pending uploads. They go through the
    // outbox like a typed message: one clientId, kept across a reload and retried without a duplicate.
    // A card that tries again passes the same clientId: the earlier send is retried, not doubled.
    // `detail.sent` resolves to { sent, clientId } once the server answered, so the card closes only after it has the message.
    const { clientId, replaces } = event.detail, list = outbox.get(cur.key) || [];
    const stale = replaces && list.find(entry => entry.body.clientId === replaces && !entry.sending);
    if (stale) removeSend(cur.key, stale);
    let item = clientId && (outbox.get(cur.key) || []).find(entry => entry.body.clientId === clientId);
    if (item?.sending) { event.detail.sent = item.delivery; return; }
    if (!item) {
      item = { body: sendBody(text, [], null, clientId || undefined), files: [], reply: null };
      outbox.set(cur.key, [...(outbox.get(cur.key) || []), item]);
    }
    // The key can change on the way (409 client_id_reused gives the retry a new one): report the current one.
    event.detail.sent = item.delivery = deliver(cur, item).then(() => ({ sent: !outbox.get(cur.key)?.includes(item), clientId: item.body.clientId }));
  });
  $('#chatReplyX').onclick = () => setReply(null);
  // HeroUI Chat Attachment input: the plus button opens a small menu that opens the hidden pickers; files and folders dragged onto the
  // feed or the composer land in the composer too (drop-zone, ADR 27). In the Mac app one system dialog takes files and folders at
  // once (WebKit allows both for `webkitdirectory`: a plain file then has no relative path). A browser's folder dialog takes only
  // folders, so there the two stay two rows.
  const picker = createChatAttachmentInput({ onFilesSelected: addFiles });
  picker.input.id = 'chatFile';
  const folderPicker = createChatAttachmentInput({
    directory: true,
    onFilesSelected: files => {
      const single = files.filter(file => !file.webkitRelativePath);
      if (single.length) addFiles(single);
      groupPickedFolder(files).forEach(folder => addFolder(folder));
    },
    onEmpty: () => toast(t('Im Ordner ist keine Datei, die gesendet werden kann.', 'The folder holds no file that can be sent.'), true),
  });
  folderPicker.input.id = 'chatFolder';
  $('#chatForm').prepend(picker.input, folderPicker.input);
  pressStates($('#chatAttach'));
  pressStates($('#chatMode'));
  let barMenu = null;
  const openBarMenu = (event, items, label) => {
    event.preventDefault();
    const button = event.currentTarget, again = barMenu?.open && barMenu.anchor === button; // a second press on the button closes the menu
    barMenu?.close();
    barMenu = null;
    const bot = currentBot(); // the Orbi the menu was opened for, also if another chat opens meanwhile
    if (again) return;
    button.setAttribute('aria-expanded', 'true');
    const menu = openContextMenu(button, {
      label, placement: 'top start', offset: 8, items: items(bot), focus: event.detail === 0 ? 'first' : undefined,
      onAction: key => {
        if (key.startsWith('mode:')) saveApprovalMode(bot.id, key.slice(5));
        else if (key === 'mention' || key === 'plugin') startMention(key === 'plugin');
        else (key === 'folder' ? folderPicker : picker).open();
      },
      onClose: () => { button.setAttribute('aria-expanded', 'false'); if (barMenu === menu) barMenu = null; },
    });
    barMenu = Object.assign(menu, { anchor: button });
  };
  const modeItems = bot => approvalModeItems(bot.approvalMode, store.get().appSettings?.approvalMode);
  $('#chatAttach').addEventListener('click', event => openBarMenu(event, () => [
    ...(hasNative() ? [{ id: 'folder', icon: 'paperclip', label: t('Dateien oder Ordner hinzufügen', 'Add files or folders') }]
      : [{ id: 'files', icon: 'paperclip', label: t('Dateien hinzufügen', 'Add files') }, { id: 'folder', icon: 'folder', label: t('Ordner hinzufügen', 'Add folder') }]),
    { id: 'mention', icon: 'at', label: t('Erwähnen', 'Mention') },
    { id: 'plugin', icon: 'plug', label: 'Plugins' },
  ], t('Hinzufügen', 'Add')));
  $('#chatMode').addEventListener('click', event => openBarMenu(event, modeItems, t('Freigaben', 'Approvals')));
  const dropped = (ok, rejected, event) => handleDrop(event.dataTransfer, [...ok, ...rejected]);
  bindFileDrop($('#chatFeed'), { onDrop: dropped });
  bindFileDrop($('#chatComposer'), { onDrop: dropped });
  ignoreStrayDrops();
  $('#chatPaused').addEventListener('click', event => {
    const button = event.target.closest('[data-resume]'), cur = current();
    if (!button || button.disabled || cur?.type !== 'bot') return;
    button.disabled = true;
    ringWhile(button.querySelector('svg'), act(api(`bots/${cur.chat.id}/pause`, 'POST', { paused: false }, true))).catch(() => { button.disabled = false; });
  });
  $('#chatMic').onclick = () => toggleRecording();
  window.addEventListener('orbit:dictation', () => renderComposer());
  refreshMacDictation();
  mountChatModelPicker();
  $('#chatForm').querySelector('[data-dictation-ok]').onclick = () => toggleRecording();
  $('#chatError').onclick = event => {
    if (event.target.closest('[data-dictation-settings]')) window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'workspace', anchor: 'speech' }, cancelable: true }));
    else if (event.target.closest('[data-dictation-drop]')) { dropUnheard(); $('#chatInput').focus(); }
    else if (event.target.closest('[data-dictation-again]') && unheard && !dictation && !micStarting) {
      dictation = { rec: { state: 'inactive' } }; // the microphone stays blocked meanwhile
      transcribe(unheard.blob, unheard.key);
    }
  };
  $('#chatForm').querySelector('[data-dictation-discard]').onclick = () => { if (dictation?.rec.state === 'recording') { dictation.discard = true; dictation.rec.stop(); } else dictation?.cancel?.(); };
  $('#chatInput').oninput = event => { setDraft(activeKey, event.target.value); resizeInput(); renderComposer(); renderMentions(); };
  $('#chatInput').onkeydown = inputKeydown;
  $('#chatInput').addEventListener('scroll', () => { $('#chatMarked').scrollTop = $('#chatInput').scrollTop; });
  $('#chatInput').onpaste = event => { const files = pastedFiles(event.clipboardData); if (files.length) { event.preventDefault(); addFiles(files); } else pasteLong(event); };
  $('#chatInput').onselect = renderMentions;
  $('#chatInput').onfocus = renderMentions;
  // Back in the box within that time ("+" > Erwähnen), the list just opened stays.
  $('#chatInput').onblur = event => setTimeout(() => { if (document.activeElement !== event.target) hideMentions(); }, 120);
  $('#chatForm').onsubmit = sendCurrent;
  $('#chatFeed').addEventListener('scroll', onScroll, { passive: true });
  $('#chatColumn').addEventListener('scroll', event => { if (event.target.scrollLeft) scrolledSideways.add(event.target); }, { capture: true, passive: true });
  unreadPill = createUnreadPill({ feed: $('#chatFeed'), host: view, composer: $('#chatComposer'), 
    onJump: ({ keyboard }) => { tapped = null; following = activeKey; seen.set(activeKey, true); if (keyboard) $('#chatInput').focus({ preventScroll: true }); },
    onArrive: () => { userScroll(); onScroll(); } });
  // Scroll bar only while you scroll yourself (wheel, trackpad, touch, dragging the bar), not on auto-scroll.
  const feed = $('#chatFeed');
  let barTimer = 0, pressed = false;
  const showBar = () => { feed.classList.add('scrolling'); clearTimeout(barTimer); barTimer = setTimeout(() => { if (!pressed) feed.classList.remove('scrolling'); }, 900); };
  feed.addEventListener('wheel', () => { userScroll(); showBar(); }, { passive: true });
  feed.addEventListener('touchmove', () => { userScroll(); showBar(); }, { passive: true });
  feed.addEventListener('keydown', event => { if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', 'Tab'].includes(event.key) || (event.key === ' ' && !event.target.closest(PRESS_CONTROLS))) userScroll(); });
  // Moving the focus into the feed (Tab to a card's button) scrolls it into view: that is the user's own move, so the
  // feed must not jump back to its end (keyboard users could never reach a card above). It does not load older messages
  // by itself either (onScroll): Tab onto "Load older messages" would swap the history under the focus.
  // A tap moves the focus without scrolling, and a card that redraws itself puts it back: neither is a scroll.
  feed.addEventListener('focusin', () => { if (!refocusing && !pressHeld && !freshTap()) { userScroll(); focusMovedAt = Date.now(); } });
  // Only a press on the feed itself (its bar) scrolls; a press on a card does not.
  feed.addEventListener('pointerdown', event => { if (event.target === feed) { pressed = true; userScroll(); } }, { passive: true });
  window.addEventListener('pointerup', () => { if (pressed) { pressed = false; showBar(); } }, { passive: true });
  feed.addEventListener('scroll', () => { if (pressed) { userScroll(); showBar(); } }, { passive: true });
  bindMarkdown($('#chatFeed')); // copy code / copy path (click, Enter, Space), the only copy handler of the feed
  bindChatSources($('#chatFeed'));
  // A tap on a card redraws it or writes its message: in the card's language, only for that tap. What opens a window of
  // the app itself (settings, sign-in, live screen) calls speak(null) first: that window speaks the app's language.
  $('#chatFeed').addEventListener('click', event => { speak(event.target.closest('[data-lang]')?.dataset.lang); setTimeout(() => speak(null)); }, true);
  $('#chatFeed').addEventListener('click', noteTap, true); // before any handler changes a card …
  $('#chatFeed').addEventListener('click', event => { // the summary toggles after the click: what will be open then
    const details = event.target.closest?.('.chat-details:not([data-bc]) > summary')?.parentElement;
    if (!details) return;
    detailsOpen.set(detailsKey(details), !details.open);
    const id = !details.open && details.closest('.chat-approval:not(.done)')?.dataset.messageId;
    // The card grew: its buttons must not end up behind the message box. After the card has settled.
    if (id) setTimeout(() => {
      tapped = null;
      document.querySelector(`#chatColumn .chat-approval[data-message-id="${CSS.escape(id)}"] .approval-card__footer`)?.scrollIntoView({ block: 'nearest' });
    }, TAP_MS / 2);
  });
  $('#chatFeed').addEventListener('click', feedClick);
  // Block card buttons only write into the message box; nothing posts by itself. The one thing the app does itself is the
  // user's own cart (plain user routes, no money): put a product in, change how many. Resolves to whether it worked.
  const cartAct = async action => {
    const key = action.chat || activeKey, bot = key.startsWith('bot:') ? key.slice(4) : '';
    if (!bot) return false;
    try {
      if (action.type === 'cartQty') await askCart(key, () => api(`bots/${bot}/cart/${action.item}`, 'PATCH', { qty: action.qty }, true));
      else if (action.type === 'cartClear') await askCart(key, () => api(`bots/${bot}/cart`, 'DELETE', undefined, true));
      else if (action.type === 'orderPaid') await api(`orders/${action.order}/confirm-paid`, 'POST', {}, true).catch(error => { if (error.status !== 409) throw error; }); // said already, in another window
      else if (action.type === 'cartAdd') await askCart(key, () => api(`bots/${bot}/cart`, 'POST', { message: action.message, card: action.card, item: action.item, offer: action.offer ?? undefined, variant: action.variant, label: action.label, url: action.url, price: action.price }, true));
      return true;
    } catch (error) {
      // The Orbi may have changed the cart meanwhile: what is really in it is asked for anew.
      await askCart(key, () => api(`bots/${bot}/cart`, 'GET', undefined, true)).catch(() => {});
      if (action.type === 'cartQty' && action.qty === 0 && error.status === 404) return true; // it is out already
      toast(germanError(error), true); return false;
    }
  };
  wireBlocks($('#chatFeed'), id => messageById(id)?.card, cartAct);
  cartPill = createCartPill({ host: $('.chat-composer-inner'), chat: () => activeKey, turned: fitFeed,
    open: pill => openCart({ host: pill.el, chat: activeKey, act: cartAct, back: () => $('#chatInput') }) });
  $('#chatFeed').addEventListener('click', holdTap); // … and after all of them, before the next paint
  for (const name of ['click', 'keydown']) $('#chatFeed').addEventListener(name, chipPreview, true);
  $('#chatFeed').addEventListener('submit', feedSubmit);
  $('#chatFeed').addEventListener('input', feedInput);
  for (const type of ['change', 'input', 'click', 'keydown']) $('#chatFeed').addEventListener(type, feedBatch);
  $('#chatFeed').addEventListener('toggle', feedBatch, true); // toggle does not bubble
  // Safari gives a pressed button no focus and takes it from the message: the bar a tap brought would be gone before the finger lifts.
  $('#chatFeed').addEventListener('mousedown', event => {
    if (event.target.closest('.chat-hover') && matchMedia('(hover: none)').matches) event.preventDefault();
  });
  $('#chatFeed').addEventListener('contextmenu', event => {
    const entry = event.target.closest('[data-message-id]'); if (!entry || event.target.closest('input, textarea')) return;
    event.preventDefault(); openMessageMenu(entry.dataset.messageId, { x: event.clientX, y: event.clientY });
  });
  $('#chatFeed').addEventListener('keydown', event => {
    // Escape folds an open card or address list of a pay card and returns to its row.
    const payGroup = event.key === 'Escape' && event.target.closest?.('.chat-pay-group.open');
    if (payGroup) {
      event.preventDefault();
      const key = payGroup.closest('[data-message-id]').dataset.messageId, kind = payGroup.querySelector('[data-pay-pick]').dataset.payPick;
      payOpen.delete(key); render();
      document.querySelector(`#chatColumn [data-message-id="${key}"] [data-pay-pick="${kind}"]`)?.focus({ preventScroll: true });
      return;
    }
    const cardEntry = event.target.closest?.('[data-question-group]');
    if (cardEntry) {
      const first = messageById(cardEntry.dataset.messageId), context = first && questionContext(cardEntry, first);
      const action = context?.state && keyAction(event, context.questions, { ...context.state, sent: cardEntry.hasAttribute('data-sent') });
      if (action) { event.preventDefault(); applyQuestionAction(cardEntry, first, action); return; }
    }
    const entry = event.target.closest('[data-message-id]');
    if (entry && (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10'))) {
      event.preventDefault(); const rect = event.target.getBoundingClientRect(); openMessageMenu(entry.dataset.messageId, { x: rect.left, y: rect.bottom });
    }
  });
  // New cards and messages (and cards that grow) keep the feed at the bottom while you are there.
  new ResizeObserver(() => {
    const feed = $('#chatFeed');
    layoutChanged();
    if (unreadPill?.gliding) return; // on its way down: it follows the end by itself
    if (holdTap()) return;
    if (activeKey && seen.get(activeKey) === false) { keepReading(feed, $('#chatColumn'), activeKey); showFoot(feed); return; } // reading further up: the spot stays
    const end = feedEnd(feed);
    if (!activeKey || loadingOlder || Math.abs(end - feed.scrollTop) < 2) return;
    feed.scrollTop = end; // pinned at once: a smooth chase lags and jitters while cards grow
  }).observe($('#chatColumn'));
  new ResizeObserver(() => fitFeed()).observe($('#chatComposer'));
  // A lower window (dragged smaller, a phone turned on its side) keeps the end in sight. The browser keeps the top instead.
  let feedHeight = 0;
  new ResizeObserver(() => {
    const feed = $('#chatFeed'), lost = feedHeight - feed.clientHeight;
    feedHeight = feed.clientHeight;
    if (lost <= 0 || !activeKey || loadingOlder || unreadPill?.gliding || seen.get(activeKey) === false || feedEnd(feed) - feed.scrollTop - lost >= NEAR_BOTTOM) return;
    layoutChanged(); feed.scrollTop = feedEnd(feed);
  }).observe($('#chatFeed'), { box: 'border-box' }); // the padding inside changes with the input bar: that is fitFeed's
  // Another width (window, panel, the name of another model) changes how much text fits beside the buttons.
  let widths = '';
  const fit = new ResizeObserver(() => {
    const now = `${$('#chatRow').clientWidth}:${$('#chatModel').offsetWidth}:${$('#chatMic').offsetWidth}`;
    if (now === widths) return;
    widths = now;
    requestAnimationFrame(resizeInput);
  });
  for (const part of ['#chatRow', '#chatModel', '#chatMic']) fit.observe($(part));
  window.addEventListener('resize', closeMessageMenu);
  window.addEventListener('orbit:messages-cleared', event => clearMessages(event.detail?.chatType, event.detail?.chatId, event.detail?.kept));
  window.addEventListener('orbit:card-foot', event => followFoot(event.detail?.el));
  window.addEventListener('orbit:open-message', event => focusMessage(event.detail?.message));
}

/** The feed makes room for a new message gliding, not in a jump (render). The column is only translated, never the scroll:
 *  reading spots, the pinned end and the user's own scrolling stay as they are. */
const GLIDE_MAX = 240; // further than this it is a new screen, not a step: it is just there
/** The scroll that shows the end of the chat. While the column glides it is moved down, and the browser counts that as height:
 *  a way longer than the padding below would then scroll past the end and back. The layout knows no translate. */
function feedEnd(feed) {
  const end = feed.scrollHeight - feed.clientHeight, column = $('#chatColumn');
  if (getComputedStyle(column).translate === 'none') return end;
  return Math.max(0, Math.min(end, column.offsetTop + column.offsetHeight + parseFloat(getComputedStyle(feed).paddingBottom) - feed.clientHeight));
}
let glide = null; // { move } while the column is on its way; `move` is null while it still holds
/** Ends a running glide and says how far the column still had to go, so that a redraw carries on from there.
 *  `redraw`: the bubbles stay marked as carried, or their own way up would be measured into the next step. */
function stopGlide(redraw = false) {
  if (!glide) return 0;
  const column = $('#chatColumn'), left = parseFloat(getComputedStyle(column).translate.split(' ')[1]) || 0;
  glide.move?.cancel(); glide = null;
  column.style.removeProperty('translate');
  if (!redraw) column.classList.remove('is-carried');
  return left;
}
/** `hold`: a new message just came in; drawing it can take a while (a long chat in WebKit), so the column stands where it
 *  was until the next frame, or most of the way would be over before it is seen. */
function startGlide(by, hold = false) {
  const column = $('#chatColumn');
  if (Math.abs(by) < 1 || Math.abs(by) > GLIDE_MAX || reducedMotion()) { column.classList.remove('is-carried'); return; }
  const mine = { move: null };
  glide = mine;
  column.classList.add('is-carried'); // the new bubble rides along: its own way up would add to it
  const go = () => {
    if (glide !== mine) return;
    column.style.removeProperty('translate');
    // WebKit gives an older place for a moment when a way ends, and says "finished" only after it: the chat hopped. So this
    // one does not end where it arrives: it stands there for the second half and is taken away in it.
    const way = ms(220);
    mine.move = column.animate([{ translate: `0 ${by}px`, easing: curve('orbit-ease-out') }, { translate: '0 0', offset: .5 }, { translate: '0 0' }], { duration: 2 * way });
    const end = () => { if (glide === mine) { mine.move.cancel(); glide = null; column.classList.remove('is-carried'); } };
    const look = () => { if (glide !== mine) return; if (mine.move.currentTime >= way) end(); else requestAnimationFrame(look); };
    requestAnimationFrame(look);
    mine.move.finished.then(end, () => {}); // a hidden window draws no frames
  };
  if (!hold) { go(); return; }
  column.style.setProperty('translate', `0 ${by}px`);
  requestAnimationFrame(go);
}

/** The end of the chat stands clear of the input bar and of the cart pill above it. `moves`: the pill just came or went, so the feed glides. */
const PILL_ROOM = 38;
/** The field empties the moment you send, the message comes a little later. Until it is drawn the feed keeps the room it had:
 *  otherwise the chat falls by the lines that left the field, only to rise again for the message. { key, item, height } */
let sentRoom = null;
function makeRoom(feed) {
  if (sentRoom && !(sentRoom.key === activeKey && sentRoom.item.sending && outbox.get(sentRoom.key)?.includes(sentRoom.item))) sentRoom = null;
  const room = `${Math.max($('#chatComposer').offsetHeight, sentRoom?.height || 0) + 24 + (cartPill?.shown ? PILL_ROOM : 0)}px`;
  if (feed.style.paddingBottom !== room) feed.style.paddingBottom = room;
}
function fitFeed(moves = false) {
  const feed = $('#chatFeed'), atBottom = feedEnd(feed) - feed.scrollTop < NEAR_BOTTOM && seen.get(activeKey) !== false, before = feed.scrollTop;
  makeRoom(feed);
  if (!atBottom) return;
  layoutChanged(); feed.scrollTop = feedEnd(feed);
  const by = feed.scrollTop - before;
  if (moves && by && !reducedMotion()) $('#chatColumn').animate({ translate: [`0 ${by}px`, '0 0'] }, { duration: ms(280), easing: curve('orbit-ease-out') });
}

/** "Neue Routine" starts a sentence in the message field: detail { prefix, botId? }. What was typed stays behind it. */
async function composeText(event) {
  const { prefix = '', botId } = event.detail || {};
  window.dispatchEvent(new CustomEvent('orbit:close-settings')); // the text would wait unseen behind them
  const state = store.get();
  if (botId && !(state.currentType === 'bot' && state.current?.id === botId) && !(await selectChat('bot', botId))) return;
  await new Promise(resolve => requestAnimationFrame(resolve));
  const input = $('#chatInput'); if (!input || input.disabled) return;
  if (!input.value.startsWith(prefix.trim())) input.value = prefix + input.value;
  setDraft(activeKey, input.value);
  resizeInput(); renderComposer(); input.focus();
  input.setSelectionRange(input.value.length, input.value.length);
}
/** @Orbi and @Plugin in the input look like the pill in the sent message: a layer with the same font and wrapping paints the text and the tint
 *  (the Orbi's orb over the "@"); the field's own text is transparent, so typing, caret, selection and spacing stay those of the plain field. */
function renderMarked() {
  const input = $('#chatInput'), layer = $('#chatMarked'); if (!input || !layer) return;
  const bots = new Map(store.get().bots.map(bot => [bot.name.toLowerCase(), bot]));
  const names = new Set([...bots.keys(), ...connectedPlugins.list.map(plugin => plugin.name.toLowerCase())]);
  layer.innerHTML = input.value.split(/(^|\s)@([\p{L}\p{N}_-]+)/gu).map((part, index) => {
    // split() with two groups yields: text, before, name, text, before, name, ...
    const kind = index % 3;
    if (kind === 0) return esc(part);
    if (kind === 1) return esc(part);
    const bot = bots.get(part.toLowerCase());
    if (bot) return `<mark data-color="${colorOf(bot)}"><span class="chat-at">@${orbOf(bot, 16)}</span>${esc(part)}</mark>`; // the orb sits over the "@": same width, so nothing in the field moves
    return names.has(part.toLowerCase()) ? `<mark>@${esc(part)}</mark>` : `@${esc(part)}`;
  }).join('') + (input.value.endsWith('\n') ? ' ' : '');
  mountAll(layer);
  layer.scrollTop = input.scrollTop;
}
const ONE_LINE = 38; // midway between one line (28 px) and two (48 px)
/**
 * The field follows its text at once: a height transition would animate a layout property on every keystroke.
 * Text that fits beside the buttons stays there. Once it reaches the model picker the bar grows upwards: the text gets
 * the whole width and the buttons stand under it (`stacked`).
 */
function resizeInput() {
  renderMarked();
  const input = $('#chatInput'), row = $('#chatRow');
  const height = () => { input.style.height = 'auto'; return input.scrollHeight; };
  let text = height();
  if (text <= ONE_LINE && row.classList.contains('stacked')) { row.classList.remove('stacked'); text = height(); }
  if (text > ONE_LINE && !row.classList.contains('stacked')) { row.classList.add('stacked'); text = height(); }
  const next = Math.min(180, text);
  input.style.overflowY = next >= 180 ? 'auto' : 'hidden';
  input.style.height = `${next}px`;
  $('#chatMarked').scrollTop = input.scrollTop; // the layer follows the final height and scroll
}
function setReply(reply) {
  if (reply) replies.set(activeKey, reply); else replies.delete(activeKey);
  syncEdit(activeKey);
  renderComposer(); if (reply) $('#chatInput').focus();
}
function renderReply() {
  const reply = replies.get(activeKey), box = $('#chatReply');
  box.classList.toggle('on', !!reply);
  $('#chatReplyText').innerHTML = reply ? `<b>${esc(reply.name)}</b><span>${esc(reply.text)}</span>` : '';
}
let attachmentGroup = null;
const previews = new Map(); // localId -> object URL of a picked image (revoked once the file leaves every composer)
function renderAttachments() {
  const list = attachments.get(activeKey) || [], box = $('#chatAttachments');
  if (!attachmentGroup) {
    attachmentGroup = createChatAttachmentGroup({ label: t('Anhänge', 'Attachments'), onRemove: file => removeAttachment(file.id) });
    box.replaceChildren(attachmentGroup.el);
    // A picture or video this browser cannot draw (HEIC in Chrome) shows its name and size instead of an empty tile.
    box.addEventListener('error', event => {
      const id = [...previews].find(([, url]) => url === event.target.src?.split('#')[0])?.[0]; // a video's address ends in #t=0.1
      if (!id) return;
      URL.revokeObjectURL(previews.get(id)); previews.delete(id);
      renderAttachments();
    }, true);
  }
  const kept = new Set([...attachments.values()].flat().map(file => file.localId));
  for (const [id, url] of previews) if (!kept.has(id)) { URL.revokeObjectURL(url); previews.delete(id); }
  box.hidden = !list.length;
  attachmentGroup.setItems(list.map(file => ({
    id: file.localId, name: file.name, size: file.size, mimeType: file.mediaType, src: previews.get(file.localId) || '',
    pending: !!file.uploading, error: file.error || '', removable: true, removeAttrs: { 'data-remove-file': file.localId },
    ...(file.mediaType === FOLDER_TYPE ? { meta: folderMeta(file.files, file.size), attrs: { 'data-local-id': file.localId } } : {}),
  })));
}
/** A member working for this group; work in its direct chat or in another group does not show here. */
function worksInGroup(id, groupId) { const bot = botById(id), state = live.get(id) || {}; return !!bot && !bot.paused && !!(state.working ?? bot.working) && (state.working === undefined ? bot.groupId : state.groupId) === groupId; }
/** A member with a queued turn for this group that has not started, for example because it still works in its direct chat. */
const waitsInGroup = (id, group) => !!botById(id) && !!group.waiting?.includes(id) && !worksInGroup(id, group.id);
function working(cur) {
  if (cur?.type === 'group') return !!cur.chat.waiting?.length || cur.chat.members.some(id => worksInGroup(id, cur.chat.id));
  return !!cur && !cur.chat.paused && !!(live.get(cur.chat.id)?.working ?? cur.chat.working); // paused: it is only still ending its last step
}
/** What the main button can stop: running work, or work a pause or a usage limit holds (`waiting`, no live line). */
const stoppable = cur => working(cur) || (cur?.type === 'bot' && !!cur.chat.waiting);
// The server's speech input, or the recognition of this Mac (Settings > Diktieren).
const serverSpeech = () => can('speech') && !!store.get().serverState?.speech;
const speechReady = () => !!dictationSource(serverSpeech());
/** "Alles erlauben" stays visible beside the plus for as long as it holds; the other modes need no sign. A click opens the three modes. */
function renderApprovalMode(cur) {
  const sign = $('#chatMode');
  sign.hidden = cur?.type !== 'bot' || approvalMode(cur.chat.approvalMode).id !== 'all';
  if (sign.hidden) return;
  sign.title = t('Alles erlauben: fragt nur bei Geld und bleibenden Folgen', 'Allow everything: asks only about money and lasting changes');
  sign.setAttribute('aria-label', t(`Freigaben von ${cur.chat.name}: Alles erlauben, fragt nur bei Geld und bleibenden Folgen`, `Approvals of ${cur.chat.name}: Allow everything, asks only about money and lasting changes`));
}
const modeSaves = new Map(); // Orbi id -> { wish, saved, busy }: the mode shown, the one the server has
/** Shows the chosen mode at once and saves it; a failure puts the saved one back and says so. */
async function saveApprovalMode(id, mode) {
  const bot = botById(id);
  if (!bot || approvalMode(bot.approvalMode).id === mode) return;
  const save = modeSaves.get(id) || { saved: approvalMode(bot.approvalMode).id };
  modeSaves.set(id, save);
  save.wish = mode;
  showApprovalMode(id, mode);
  if (save.busy) return; // the running save goes on with the new wish
  save.busy = true;
  try {
    while (save.wish !== save.saved) {
      const wish = save.wish, answer = await api(`bots/${id}`, 'PATCH', { approvalMode: wish }, true);
      save.saved = wish;
      if (botById(id)) putSavedBot({ ...answer, id, approvalMode: save.wish });
    }
    if (activeKey === `bot:${id}`) $('#chatAnnounce').textContent = t(`Freigaben: ${approvalMode(mode).label}`, `Approvals: ${approvalMode(mode).label}`);
  } catch (error) {
    if (botById(id)) showApprovalMode(id, save.saved);
    toast(t(`Freigaben nicht geändert. ${germanError(error)}`, `Approvals not changed. ${germanError(error)}`), true);
  } finally { modeSaves.delete(id); }
}
/** The sign comes and goes beside the plus: the field makes room for it instead of jumping. */
function showApprovalMode(id, mode) {
  const field = $('.chat-input-field'), sign = $('#chatMode'), before = field.getBoundingClientRect().left, hidden = sign.hidden;
  putBot({ id, approvalMode: mode });
  renderComposer(); resizeInput();
  if (hidden === sign.hidden || reducedMotion()) return;
  const options = { duration: ms(220), easing: curve('orbit-ease-out') }, by = before - field.getBoundingClientRect().left;
  if (by) field.animate([{ transform: `translateX(${by}px)` }, { transform: 'none' }], options);
  if (!sign.hidden) sign.animate([{ opacity: 0, transform: 'scale(.9)' }, { opacity: 0, transform: 'scale(.9)', offset: .3 }, { opacity: 1, transform: 'none' }], options); // once the text has left its place
}
/** The round main button: stop while the Orbi works and the field is empty, otherwise the send arrow (dimmed while empty). */
function renderComposer() {
  renderPaused(current());
  const cur = current(), input = $('#chatInput'), list = attachments.get(activeKey) || [], send = $('#chatSend');
  const enabled = !!cur && !emptyGroup(cur);
  renderApprovalMode(cur);
  input.disabled = !enabled; $('#chatAttach').disabled = !enabled; $('#chatMic').disabled = !enabled;
  if (!enabled) {
    input.placeholder = cur ? addMemberText : noChats() ? t('Lege zuerst einen Orbi an.', 'Create an Orbi first.') : loadingChatsText();
    send.disabled = true; $('#chatMic').hidden = true; $('#chatModel').hidden = true;
    renderReply(); renderAttachments(); return;
  }
  const letters = [...cur.chat.name], room = innerWidth <= 480 ? 16 : 28; // one line, also for long names: a text area cuts its placeholder in the middle of a letter
  const short = letters.length > room ? `${letters.slice(0, room - 2).join('').trimEnd()}…` : cur.chat.name;
  input.placeholder = t(`Nachricht an ${short}`, `Message ${short}`);
  const busy = stoppable(cur), uploading = list.some(file => file.uploading), empty = !input.value.trim() && !list.length;
  const speech = speechReady();
  const mode = busy && empty ? 'stop' : 'send';
  const title = mode === 'stop' ? t('Anhalten', 'Stop') : t('Senden', 'Send');
  send.dataset.mode = mode; send.title = title; send.setAttribute('aria-label', title);
  send.disabled = uploading || (mode === 'send' && empty);
  $('#chatMic').hidden = !speech;
  renderModelButton(cur);
  renderReply(); renderAttachments();
}
// ---- Model picker (left of the microphone): the HeroUI Model Selector, every signed-in program, newest models on top, older ones folded.
const modelsAsked = new Set(); // programs whose list was already asked for by the button
/**
 * No "Automatisch" (maintainer, 2026-12-01): without a stored model the newest one of the program runs. The server says which
 * one and with which effort (`engine`, engine.rs) and takes the same for every order; it is saved with the next message.
 */
const settledModel = bot => bot.engine ? { model: bot.engine.model, effort: bot.engine.effort } : null;
/** Saves the shown choice before a message goes out. Quiet: if another window was faster, it saved the same. */
async function settleModel(cur) {
  if (working(cur)) return;
  const bot = storedOwner(cur), patch = settledModel(bot);
  if (!patch) return;
  try {
    if (bot.group) await saveGroup(bot.group, patch);
    else putSavedBot(await api(`bots/${bot.id}`, 'PATCH', { ...patch, version: botById(bot.id)?.version }, true));
  } catch {}
}
function renderModelButton(cur) {
  const model = $('#chatModel');
  if (emptyGroup(cur)) { model.hidden = true; return; }
  model.hidden = false;
  const bot = modelOwner(cur), models = modelCache.get(bot.harness)?.models;
  const label = modelLabel(bot, models) + (bot.effort ? ` · ${EFFORT[bot.effort] || bot.effort}` : '');
  if (!modelCache.has(bot.harness) && !modelsAsked.has(bot.harness)) { // fetch the real names once, then redraw
    modelsAsked.add(bot.harness);
    const redraw = () => { const now = current(); if (now) renderModelButton(now); };
    loadProgramModels(bot.harness, bot, redraw).then(redraw);
  }
  const busy = working(cur);
  model.disabled = busy;
  const chip = bot.model ? `${PROGRAM[bot.harness] || bot.harness} · ${label}` : PROGRAM[bot.harness] || bot.harness;
  model.title = busy ? t('Das Modell lässt sich ändern, wenn der Orbi fertig ist', 'You can change the model when the Orbi is done') : t('Modell wählen', 'Choose a model');
  model.setAttribute('aria-label', t(`Modell wählen. Gerade: ${chip}`, `Choose a model. Current: ${chip}`));
  model.innerHTML = `${modelLogo(bot.harness, 18)}<span>${esc(label)}</span>${arrow}`; // only the model's name; the program is in the label for screen readers
  if (bot.model && bot.effort && models?.length && !effortChanges.has(cur.key)) saveEffort(bot.harness, bot.model, bot.effort);
  modelPicker?.sync();
}
/** A group's model works like an Orbi's: one choice for all its members, apart from their direct chats (ADR 20). */
function modelOwner(cur) {
  const stored = storedOwner(cur);
  const owner = { ...stored, ...settledModel(stored) };
  const change = effortChanges.get(cur.key);
  return change ? { ...owner, effort: change.value } : owner;
}
const storedOwner = cur => cur.type === 'group' ? { ...cur.chat, id: liveMembers(cur.chat)[0], group: cur.chat.id } : cur.chat;
const saveGroup = (id, patch) => api(`groups/${id}`, 'PATCH', patch, true).then(putGroup);
const arrow = svg('chev', 12).replace('<svg ', '<svg class="cm-arrow" ');
let modelPicker = null;
/** The chat bar's model button opens the shared Model Selector (core/model-picker.js); choosing a model or a level saves the Orbi. */
function mountChatModelPicker() {
  const orbi = () => { const cur = current(); return cur && !emptyGroup(cur) && !working(cur) ? modelOwner(cur) : null; };
  modelPicker = mountModelPicker($('#chatModel'), {
    current: orbi,
    onChoose: async (program, id, efforts) => {
      const bot = orbi(); if (!bot) return;
      const patch = { harness: program, model: id, effort: id ? startEffort(program, id, efforts) : null };
      try {
        await flushEffort(activeKey);
        if (bot.group) await saveGroup(bot.group, patch);
        else putSavedBot(await api(`bots/${bot.id}`, 'PATCH', { ...patch, version: botById(bot.id)?.version }));
        toast(`${PROGRAM[program] || program}: ${modelLabel({ model: id }, modelCache.get(program)?.models)}`);
      }
      catch (error) { toast(germanError(error, t('Das Modell konnte nicht geändert werden.', 'The model could not be changed.')), true); }
      renderComposer();
    },
    onEffort: value => {
      const bot = orbi(); if (!bot) return;
      // Dragging passes several levels: save only the one the slider rests on, one request at a time.
      const key = activeKey, change = effortChanges.get(key) || { id: bot.id, group: bot.group };
      change.value = value; effortChanges.set(key, change);
      clearTimeout(change.timer);
      change.timer = setTimeout(() => flushEffort(key).catch(error => toast(germanError(error), true)), 350);
      renderModelButton(current());
    },
  });
}
const effortChanges = new Map();
async function flushEffort(key) {
  const change = effortChanges.get(key); if (!change) return;
  clearTimeout(change.timer);
  if (change.saving) return change.saving;
  change.saving = (async () => {
    let value;
    do {
      value = change.value;
      await writeEffort(change.id, change.group, value);
    } while (value !== change.value);
  })().finally(() => {
    clearTimeout(change.timer); effortChanges.delete(key); renderComposer();
  });
  return change.saving;
}
async function writeEffort(id, group, value) {
  const bot = group ? groupById(group) : botById(id);
  if (!bot || value === (bot.effort || null)) return;
  if (group) return saveGroup(group, { effort: value });
  const patch = version => api(`bots/${id}`, 'PATCH', { effort: value, version }, true);
  try { putSavedBot(await patch(bot.version)); }
  catch (error) {
    // The Orbi changed meanwhile (a run, another window): take its fresh version and save once more.
    if (!['stale_version', 'version_required', 'conflict'].includes(error.code)) throw error;
    const fresh = (await api('bots', 'GET', undefined, true)).find(item => item.id === id);
    if (!fresh || fresh.model !== bot.model || fresh.harness !== bot.harness) throw error;
    putSavedBot(await patch(fresh.version));
  }
}
/** The open Orbi is glad with the one in the sidebar (orbit:orbi-joy, after a run that answered). */
let joyTimer = 0;
window.addEventListener('orbit:orbi-joy', ({ detail }) => {
  const cur = current(), figure = cur?.type === 'bot' && cur.chat.id === detail.botId ? $('#chatAvatarNew .orbi')?._orbi : null;
  if (!figure) return;
  clearTimeout(joyTimer);
  setState(figure, 'done');
  joyTimer = setTimeout(() => { if (figure.el.isConnected) setState(figure, 'normal'); }, 2200); // as DONE_MS in sidebar.js
});
function renderHeader() {
  const cur = current(), pill = $('#pill'), view = $('#chatView');
  pill.hidden = !cur;
  $('#chatMore').hidden = !cur;
  if (!cur) { $('#chatGroupHint').hidden = true; $('#chatName').textContent = 'OrbitBot'; $('#chatAvatarNew').innerHTML = ''; view.removeAttribute('data-color'); view.removeAttribute('data-group'); return; }
  $('#chatName').textContent = cur.chat.name;
  pill.title = `${cur.chat.name} · ${t('Details ein- oder ausblenden', 'Show or hide details')}`;
  pill.setAttribute('aria-expanded', String(!!nav.get().panel));
  $('#chatMore').hidden = false;
  $('#chatGroupHint').hidden = !(cur.type === 'group' && liveMembers(cur.chat).length < 2);
  if (!$('#chatGroupHint').hidden) $('#chatGroupHint span').textContent = emptyGroup(cur) ? addMemberText : t('In dieser Gruppe ist nur noch ein Orbi. Füge einen hinzu oder lösche die Gruppe.', 'Only one Orbi is left in this group. Add another or delete the group.');
  const look = cur.type === 'bot' ? JSON.stringify(lookOf(cur.chat)) : cur.chat.members.map(id => { const bot = botById(id); return bot ? JSON.stringify(lookOf(bot)) : ''; }).join(); // a member that is gone or looks different is drawn anew
  if ($('#chatAvatarNew').dataset.look !== `${cur.key}|${look}`) {
    $('#chatAvatarNew').dataset.look = `${cur.key}|${look}`;
    $('#chatAvatarNew').innerHTML = avatar(cur.chat, cur.type, 28);
    mountAll(pill);
    if (cur.type === 'bot') liven($('#chatAvatarNew .orbi')?._orbi, 'glance', .2); // the Orbi of the chat just opened looks up once
  }
  if (cur.type === 'bot') { view.dataset.color = colorOf(cur.chat); view.removeAttribute('data-group'); }
  else { view.removeAttribute('data-color'); view.dataset.group = ''; }
}

function dayLabel(at) {
  const date = new Date(at), today = new Date(), yesterday = dayBefore(today);
  const day = date.toDateString() === today.toDateString() ? t('Heute', 'Today') : date.toDateString() === yesterday.toDateString() ? t('Gestern', 'Yesterday')
    : date.toLocaleDateString(locale, { day: 'numeric', month: 'long', year: date.getFullYear() !== today.getFullYear() ? 'numeric' : undefined });
  return day;
}
function senderOf(message, type) {
  if (type === 'group') return message.sender ? botById(message.sender) : null;
  return message.fromBot ? botById(message.fromBot) : botById(message.botId);
}
const isUser = (message, type) => type === 'group' ? message.sender == null && !message.routine && message.kind !== 'route' : message.role === 'user';
function nameOf(message, type) { return isUser(message, type) ? t('Du', 'You') : message.routine ? `Routine ${message.routine}` : senderOf(message, type)?.name || 'Orbi'; }
/** A message as one plain line (quotes, the thread line, the screen reader): no Markdown marks, a file link is only its name. */
const plainText = message => plainPreview(serverText(message.text) || serverText(message.card?.question) || approvalLabel(message.card?.label) || (message.card?.kind === 'batch' ? t('Freigaben', 'Approvals') : '') || (message.attachments?.length ? t('Datei', 'File') : ''));

/** THE mention pill (one building block, .chat-brand in chat.css): the Orbi's figure and name on a soft tint of that Orbi's colour. */
const mentionPill = bot => `<span class="chat-brand" data-color="${colorOf(bot)}">${orbOf(bot, 16)}<span>${esc(bot.name)}</span></span>`;
/** Mentions in a message's HTML become the pill (core/mentions.js). */
const mentionHtml = html => pillify(html, { bots: store.get().bots, plugins: connectedPlugins.list, botPill: mentionPill });
function quoteHtml(message, type, saved) {
  if (!message.replyTo) return '';
  const original = messageById(message.replyTo) || quoted.get(`${activeKey}:${message.replyTo}`);
  const sender = original ? nameOf(original, type) : saved?.name || t('Nachricht', 'Message');
  const text = original ? plainText(original) : saved?.text || t('Originalnachricht nicht geladen.', 'Original message not loaded.');
  return `<button type="button" class="chat-quote" data-quote="${esc(message.replyTo)}">${svg('reply', 14)}<span><b>${esc(sender)}</b><span>${esc(text)}</span></span></button>`;
}
/**
 * Files in the chat show what they are (maintainer, 2026-12-01: "überall richtige Vorschauen"): a picture, a video
 * player with its first frame, an audio player, a PDF to open, the first lines of a text file; anything else a file card.
 */
const TEXT_TYPES = /^(text\/(plain|markdown|csv|tab-separated-values|x-diff)|application\/json)$/;
let stopThumbnails;
const snippets = new Map(); // attachment id -> its first lines (loaded once)
/** The pictures and players of the chat by attachment id, and those this browser cannot show (HEIC, AVI, a damaged file):
 *  they are a file card with their name instead. */
const mediaFiles = new Map(), notDrawn = new Set(), asked = new Set();
// A picture smaller than its place is shown in its real size, never blown up. The place (chat.css) is fixed before the load.
document.addEventListener('load', event => {
  const img = event.target;
  if (!img.matches?.('.chat-media[data-preview] > img') || !img.naturalWidth) return;
  img.parentElement.toggleAttribute('data-small', img.clientWidth > img.naturalWidth || img.clientHeight > img.naturalHeight);
}, true); // an image's load does not bubble
const COMMON_PICTURE = /^image\/(png|jpeg|gif|webp|svg\+xml|avif|bmp)$/;
// A picture, video or sound that does not load. When the server has the file, it is the format: after a second try (the connection may
// just have come back) the file card takes its place. A picture only some browsers draw becomes one at once. A gone file or a lost
// connection is said in the place itself.
document.addEventListener('error', async event => {
  const box = event.target.closest?.('.chat-media[data-preview], .chat-player'), id = box?.dataset.preview || box?.dataset.player, known = mediaFiles.get(id);
  if (!box?.isConnected || !known || box.dataset.missing !== undefined) return;
  const toCard = () => {
    const entry = box.closest('.chat-entry');
    notDrawn.add(id); box.outerHTML = attachmentHtml(known.file, known.own);
    if (entry) markBoxes(entry);
  };
  const type = known.file.mediaType, media = event.target;
  if (type.startsWith('image/') && !COMMON_PICTURE.test(type)) return toCard();
  const there = await fetch(`/api/attachments/${encodeURIComponent(id)}`, { headers: { Range: 'bytes=0-0' } }).then(response => { response.body?.cancel(); return response.ok; }, () => false);
  if (!box.isConnected || box.dataset.missing !== undefined) return;
  if (there && asked.has(id)) return toCard();
  if (there) { asked.add(id); media.src = media.getAttribute('src'); return; }
  if (type.startsWith('audio/')) return;
  box.dataset.missing = '';
  box.insertAdjacentHTML('beforeend', `<span class="chat-missing">${svg(box.matches('.video') ? 'fileVideo' : 'image', 20)}${t('Datei nicht geladen', 'File not loaded')}</span>`);
}, true);
// A picture, map or video that did not load (the connection was gone) is asked for again with the next draw of the chat. One
// that failed three times waits longer each time and is then asked for by itself, or every draw would build its card anew for nothing;
// back online, all are asked for at once.
const RETRIES = 3, RETRY_MS = 3000, RETRY_MAX_MS = 600_000;
const failures = new Map(); // address -> { count, until, again } of its failures; again: it was asked for once more since
const retries = new Map(); // the place in the feed -> the failure of its picture
document.addEventListener('error', event => {
  // Another listener may have put a tile in place of the picture already: then what stood around it.
  const place = event.composedPath().find(node => node !== event.target && node.parentElement?.closest('#chatColumn'));
  if (!place) return;
  const address = event.target.currentSrc || event.target.src || '';
  let failure = failures.get(address);
  // The same picture in several cards fails several times at once: that is one failure.
  if (!failure || failure.again) {
    const count = (failure?.count || 0) + 1;
    const wait = count < RETRIES ? 0 : Math.min(RETRY_MAX_MS, RETRY_MS * 2 ** (count - RETRIES));
    failure = { count, until: Date.now() + wait, again: false };
    failures.set(address, failure);
    if (wait) setTimeout(() => { if (place.isConnected) render(); }, wait + 50);
  }
  retries.set(place, failure);
}, true);
for (const type of ['load', 'loadeddata']) document.addEventListener(type, event => { if (failures.size) failures.delete(event.target.currentSrc || event.target.src); }, true);
window.addEventListener('orbit:resync', () => { for (const failure of failures.values()) { failure.count = 0; failure.until = 0; } });
/** Lets the next draw build the rows anew whose pictures may be asked for again. */
function retryPictures() {
  const now = Date.now();
  for (const [place, failure] of retries) {
    if (place.isConnected && now < failure.until) continue;
    retries.delete(place);
    if (place.isConnected) { failure.again = true; redrawRow(place); }
  }
}
function attachmentHtml(file, own) {
  const url = `/api/attachments/${encodeURIComponent(file.id)}`, type = file.mediaType, name = esc(file.name), id = esc(file.id);
  // A folder is one card without a link, a preview or a download (ADR 27).
  if (type === FOLDER_TYPE) return `<div class="chat-card row chat-doc" role="group" aria-label="${name}"><span class="chat-doc-preview"><span class="chat-doc-page">${svg('folder', 20)}</span></span><span class="chat-texts"><b>${name}</b><small>${esc(folderMeta(file.files ?? 0, file.size))}</small></span></div>`;
  // A file that lies only on the Mac (ADR 43) has no bytes here: the plain card, nothing is fetched.
  if (file.onlyOnMac) return `<a class="chat-card row chat-doc" href="#" data-preview="${id}"><span class="chat-doc-preview"><span class="chat-doc-page">${svg('file', 20)}</span></span><span class="chat-texts"><b>${name}</b><small>${esc((file.name.split('.').pop() || '').toUpperCase().slice(0, 5))} · ${fileSizeLabel(file.size)} · ${t('auf deinem Mac', 'on your Mac')}</small></span></a>`;
  // Pictures, videos and audio are just a small picture or player (maintainer, 2026-12-01: "ganz simpler mini player und mini foto").
  const shows = !notDrawn.has(String(file.id));
  if (/^(image|video|audio)\//.test(type)) mediaFiles.set(String(file.id), { file, own });
  if (type.startsWith('image/') && shows) return `<button type="button" class="chat-media" data-preview="${id}" aria-label="${name} · ${t('Vorschau öffnen', 'Open preview')}"><img src="${url}" alt="${name}" loading="lazy"></button>`;
  if (/^(video|audio)\//.test(type) && shows) return playerHtml(id, url, name, type.startsWith('video/'), file);
  // Documents are a card with a small preview: the first lines of a text file, a page for a PDF.
  // Every document opens the preview window; the link (download) is what stays without script.
  // A file of an Orbi can be saved from its card, without the preview (in the Mac app: into Downloads).
  const save = own === true ? '' : `<a class="chat-doc-save" href="${url}" download="${name}" aria-label="${name} · ${t('Auf den Mac laden', 'Download to Mac')}" title="${t('Auf den Mac laden', 'Download to Mac')}">${svg('cloudDownload', 16)}</a>`;
  const card = (preview, kind) => `<span class="chat-doc-line"><a class="chat-card row chat-doc" href="${url}" data-preview="${id}" download="${name}" title="${name}"><span class="chat-doc-preview">${preview}</span><span class="chat-texts"><b>${name}</b><small>${kind} · ${fileSizeLabel(file.size)}</small></span></a>${save}</span>`;
  const ext = (file.name.includes('.') ? file.name.split('.').pop() : '').toLowerCase(), label = ext.toUpperCase().slice(0, 5);
  if (type.startsWith('image/')) return card(`<span class="chat-doc-page">${svg('image', 20)}</span>`, label || t('Bild', 'Picture'));
  if (TEXT_TYPES.test(type)) return card(`<pre data-snippet="${id}">${esc(snippets.get(String(file.id)) ?? '')}</pre>${fileThumbnailHtml(file).replace(/ data-thumbnail="[^"]*"/, '')}`, label || t('Text', 'Text'));
  return card(fileThumbnailHtml(file), type === 'application/pdf' ? 'PDF' : label || t('Datei', 'File'));
}
/** The pair page (pair.js) shows the files an asked Orbi showed (`handoff.files`) with the chat's own cards: the markup, then the wiring
 *  (players, the first lines of text files, thumbnails; returns the thumbnails' stop), and the preview window that leafs through `files`. */
export const fileCardHtml = file => attachmentHtml(file);
export function wireFileCards(root, files) {
  loadSnippets(root); wirePlayers(root);
  return root.querySelector('.fp-thumb') ? observeFileThumbnails(root, files, { native: hasNative() ? { invoke: nativeInvoke } : null }) : null;
}
export function previewFiles(files, id) {
  const preview = () => {
    const list = (files || []).filter(file => file.mediaType !== FOLDER_TYPE && !file.onlyOnMac); // a folder has no preview (ADR 27)
    const index = list.findIndex(file => String(file.id) === String(id));
    if (index >= 0) openFilePreview({ files: list, index, native: hasNative() ? { invoke: nativeInvoke, toast } : null });
  };
  if (!openOnMac((files || []).find(file => String(file.id) === String(id)), { ...macFileActions(), preview })) preview();
}
/** m:ss for the player's time. */
const clock = seconds => (Number.isFinite(seconds) ? `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}` : '0:00');
/**
 * A small player in the style of the UI kit the app follows (HeroUI): a round play button on the video, a slim bar with
 * play/pause, progress, time and full screen. Audio is just the bar. Wired once in wirePlayers; kept across re-renders.
 */
function playerHtml(id, url, name, video, file) {
  const play = size => `${svg('play', size)}`;
  const media = video ? `<video src="${url}#t=0.1" playsinline preload="metadata" aria-label="${name}"></video><button type="button" class="cp-big" data-cp="toggle" aria-label="${t('Abspielen', 'Play')}">${play(18)}</button><span class="cp-dur" aria-hidden="true"></span>` : `<audio src="${url}" preload="metadata" aria-label="${name}"></audio><div class="cp-head"><span class="chat-doc-preview">${fileThumbnailHtml(file)}</span><span class="chat-texts"><b>${name}</b><small>${esc((extensionOf(file.name) || 'audio').toUpperCase().slice(0, 5))} · ${fileSizeLabel(file.size)}</small></span></div>`;
  return `<div class="chat-player ${video ? 'video' : 'audio'}" data-player="${id}" title="${name}">${media}<div class="cp-bar"><button type="button" class="cp-btn" data-cp="toggle" aria-label="${t('Abspielen', 'Play')}">${play(14)}</button><div class="cp-track" data-cp="seek" role="slider" tabindex="0" aria-label="${t('Position', 'Position')}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><i></i></div><span class="cp-time">0:00</span><button type="button" class="cp-btn" data-preview="${id}" aria-label="${t('Vorschau öffnen', 'Open preview')}" title="${t('Vorschau öffnen', 'Open preview')}">${svg('external', 14)}</button>${video ? `<button type="button" class="cp-btn" data-cp="full" aria-label="${t('Vollbild', 'Full screen')}">${svg('maximize', 14)}</button>` : ''}</div></div>`;
}
function wirePlayers(root) {
  root.querySelectorAll('.chat-player').forEach(box => {
    if (box.dataset.wired) return;
    box.dataset.wired = '1';
    const media = box.querySelector('video, audio'), track = box.querySelector('.cp-track'), fill = track.querySelector('i'), time = box.querySelector('.cp-time');
    const sync = () => {
      const share = media.duration ? media.currentTime / media.duration : 0;
      fill.style.width = `${share * 100}%`;
      track.setAttribute('aria-valuenow', String(Math.round(share * 100)));
      time.textContent = clock(media.currentTime || (media.paused ? Math.ceil(media.duration) : 0)); // the length rounds up, like other players
      box.classList.toggle('playing', !media.paused);
      const length = box.querySelector('.cp-dur'); // on the still picture of a video: how long it runs
      if (length) length.textContent = media.paused && media.duration ? clock(Math.ceil(media.duration)) : '';
      box.querySelectorAll('[data-cp="toggle"]').forEach(button => {
        button.innerHTML = svg(media.paused ? 'play' : 'pause', button.classList.contains('cp-big') ? 18 : 14);
        button.setAttribute('aria-label', media.paused ? t('Abspielen', 'Play') : t('Pause', 'Pause'));
      });
    };
    for (const name of ['loadedmetadata', 'timeupdate', 'play', 'pause', 'ended']) media.addEventListener(name, sync);
    box.addEventListener('click', event => {
      const action = event.target.closest('[data-cp]')?.dataset.cp || (event.target === media ? 'toggle' : '');
      if (!action) return;
      event.stopPropagation();
      if (action === 'toggle') { if (media.paused) media.play().catch(() => {}); else media.pause(); }
      else if (action === 'seek' && media.duration) { const box2 = track.getBoundingClientRect(); media.currentTime = Math.min(1, Math.max(0, (event.clientX - box2.left) / box2.width)) * media.duration; }
      else if (action === 'full') (media.requestFullscreen || media.webkitEnterFullscreen)?.call(media);
    });
    track.addEventListener('keydown', event => {
      if (!media.duration || !['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
      event.preventDefault();
      media.currentTime = Math.min(media.duration, Math.max(0, media.currentTime + (event.key === 'ArrowRight' ? 5 : -5)));
    });
    sync();
  });
}
/** The first lines of text files in the chat, loaded once (only the first 4 KB are asked for). */
function loadSnippets(root) {
  root.querySelectorAll('[data-snippet]').forEach(figure => {
    const id = figure.dataset.snippet;
    if (snippets.has(id)) return;
    snippets.set(id, '');
    fetch(`/api/attachments/${encodeURIComponent(id)}`, { headers: { Range: 'bytes=0-4095' } })
      .then(response => response.ok ? response.arrayBuffer() : Promise.reject())
      .then(buffer => {
        const lines = decodeText(buffer).split('\n');
        snippets.set(id, lines.slice(0, 6).join('\n'));
      })
      .catch(() => forgetLater(snippets, id))
      .finally(() => document.querySelectorAll(`pre[data-snippet="${CSS.escape(id)}"]`).forEach(pre => { pre.textContent = snippets.get(id) || ''; }));
  });
}
function reactionsHtml(message) {
  if (!message.reactions?.length) return '';
  return `<div class="chat-reactions">${message.reactions.map(reaction => emojiReactionButtonHtml({ emoji: reaction.emoji, count: reaction.count, selected: !!reaction.me, size: 'sm', label: reactionLabel(reaction.emoji, reaction.count, !!reaction.me), attrs: { 'data-reaction': reaction.emoji } })).join('')}</div>`;
}
/**
 * The hover bar beside a message (three quiet icons right of the Orbi's bubble, left of the user's): a quick
 * reaction, reply, and "more" for the message menu. It shows while the pointer is over the message or a keyboard focus
 * is in it; on touch the long press opens the menu as before. Last child of the entry, so the focus spots of the
 * entry's other controls keep their numbers; its own buttons keep theirs by kind (data-hover, see entrySpot), since the
 * reactions before it come and go.
 */
function hoverBarHtml() {
  const button = (kind, icon, de, en, popup) => `<button type="button" class="button button--ghost button--icon-only button--sm" data-hover="${kind}"${popup ? ' aria-haspopup="dialog" aria-expanded="false"' : ''} aria-label="${t(de, en)}" title="${t(de, en)}">${svg(icon, 16)}</button>`;
  return `<div class="chat-hover" role="group" aria-label="${t('Nachrichtenaktionen', 'Message actions')}">${button('react', 'smile', 'Reagieren', 'React', true)}${button('reply', 'reply', 'Antworten', 'Reply')}${button('more', 'ellipsis', 'Mehr', 'More', true)}</div>`;
}
/** A small status card: an icon, a title and at most one fact. The chat shows bubbles and cards only (maintainer, 2026-12-18). */
function systemHtml(icon, text, strong, id = '', wrap = false) {
  return `<div class="chat-system${wrap ? ' wrap' : ''}" ${id ? `data-message-id="${esc(id)}"` : ''} role="note"><span><i>${svg(icon, 12)}</i><em>${esc(text)}${strong ? ` · <b>${esc(strong)}</b>` : ''}</em></span></div>`;
}
/** Approval cards: icon and a plain title per reason ("Romy will …"). */
const APPROVAL = {
  loeschen: ['trash', t('will etwas endgültig löschen', 'wants to delete something permanently')],
  nachricht: ['send', t('will in deinem Namen senden', 'wants to send in your name')],
  kalender: ['calendar', t('will deinen Kalender lesen', 'wants to read your calendar')],
  privat: ['shield', t('will private Daten lesen', 'wants to read private data')],
  geld: ['store', t('will Geld ausgeben', 'wants to spend money')],
  veroeffentlichen: ['globe', t('will etwas veröffentlichen', 'wants to publish something')],
  geheimnis: ['key', t('will Zugangsdaten nutzen', 'wants to use login details')],
  system: ['shield', t('will Sicherheits- oder Systemeinstellungen ändern', 'wants to change security or system settings')],
  dauerhaft: ['settings', t('will etwas dauerhaft ändern', 'wants to change something permanently')],
};
/** The kind of step as the server checked it, first line of an approval's "Details". */
const APPROVAL_KIND = {
  loeschen: () => t('Endgültig löschen', 'Delete for good'), nachricht: () => t('In deinem Namen senden', 'Send in your name'),
  kalender: () => t('Kalender lesen', 'Read calendar'), geld: () => t('Geld ausgeben', 'Spend money'),
  privat: () => t('Private Daten lesen', 'Read private data'),
  veroeffentlichen: () => t('Veröffentlichen', 'Publish'), geheimnis: () => t('Zugangsdaten nutzen', 'Use login details'),
  system: () => t('Systemeinstellung ändern', 'Change system settings'), dauerhaft: () => t('Dauerhaft ändern', 'Change for good'),
};
/** The names of a card's target lines (`card.target`, approval_cards.rs `card_target`). */
const TARGET_LABEL = {
  owner: () => t('Konto', 'Account'), repo: () => t('Repository', 'Repository'), file: () => t('Datei', 'File'), folder: () => t('Ordner', 'Folder'),
  title: () => t('Titel', 'Title'), name: () => t('Name', 'Name'), to: () => t('An', 'To'), url: () => t('Adresse', 'Address'),
  branch: () => t('Zweig', 'Branch'), table: () => t('Tabelle', 'Table'), channel: () => t('Kanal', 'Channel'), number: () => t('Nummer', 'Number'), id: () => 'ID',
  amount: () => t('Betrag', 'Amount'), purpose: () => t('Zweck', 'Purpose'),
  role: () => t('Rolle', 'Role'), type: () => t('Art', 'Type'), visibility: () => t('Sichtbarkeit', 'Visibility'), private: () => t('Privat', 'Private'),
};
/** A card that replaces something (`card.overwrite`): its own title instead of "delete for good". */
const OVERWRITE = ['pen', t('will etwas überschreiben', 'wants to overwrite something')];
/** Up to this length the action line is shown whole; longer, it is cut to two lines and the whole text is under Details. */
const LONG_APPROVAL = 240;
function tile(icon, extra = '') { return `<span class="chat-tile ${extra}">${svg(icon, 16)}</span>`; }
/** The program a sign-in error of the server is about (errors.rs `Kind::Auth`, older rows auth.rs `login_hint`), else ''. */
const loginNeeded = message => {
  if (message.card?.fix === 'login' && HARNESS_LABELS[message.card.harness]) return message.card.harness; // the run that failed says it itself
  const text = message.text || '', name = /^(.+?) ist nicht mehr angemeldet\./.exec(text)?.[1], named = Object.keys(HARNESS_LABELS).find(id => HARNESS_LABELS[id] === name);
  if (named) return named;
  // The plain line names no program: it is the one of this chat. The card's `fix` tells it in every language, the words only in rows without a card.
  const harness = message.card?.fix === 'login' || /^Ich bin gerade abgemeldet\./.test(text) ? modelOwner(current())?.harness : '';
  return HARNESS_LABELS[harness] ? harness : '';
};
/** An error card that only says "sign in" for a known program keeps the older sign-in card (it opens the login dialog right here). */
const signInCard = message => message.card?.kind === 'error' && message.card.fix === 'login' && message.error && !!loginNeeded(message);
const hasOwnCard = message => !!message.card && !signInCard(message);
/** A card for something that went wrong: what it is, the program's own words folded away, the buttons. */
function noticeHtml(id, title, actions = '', raw = '') {
  return `<div class="chat-card hint" data-message-id="${esc(id)}">${tile('alert', 'danger')}${texts(title)}${actions ? `<div class="chat-actions">${actions}</div>` : ''}${raw ? `<details class="chat-details"><summary>${t('Details', 'Details')}${svg('chevd', 14)}</summary><div class="chat-code-row">${esc(raw)}</div></details>` : ''}</div>`;
}
/** The fixed notices the server posts for a group member (group.rs), old and new wordings, as the title of a small card. */
const GROUP_NOTICES = (() => {
  const failed = name => t(`${name} kann gerade nicht antworten`, `${name} can't answer right now`), limit = () => t('Nutzungslimit erreicht', 'Usage limit reached'), cut = name => t(`${name} wurde durch einen Neustart unterbrochen`, `${name} was interrupted by a restart`);
  return new Map([
    ['Ich kann gerade nicht antworten. Den Grund findest du in meinem Einzelchat.', failed], ["I can't answer right now. The reason is in my direct chat.", failed],
    ['Das Nutzungslimit ist erreicht.', limit], ['The usage limit has been reached.', limit], ['Mein Nutzungslimit ist erreicht.', limit], ['My usage limit has been reached.', limit],
    ['OrbitBot ist kurz neu gestartet und hat mich hier unterbrochen.', cut], ['OrbitBot restarted for a moment and interrupted me here.', cut],
  ]);
})();
function texts(title, sub) { return `<span class="chat-texts"><b>${title}</b>${sub ? `<small>${sub}</small>` : ''}</span>`; }

function pluginOf(slug) {
  const key = String(slug || '').toLowerCase();
  if (!pluginInfo.has(key)) {
    pluginInfo.set(key, { slug: key, name: PLUGIN_NAMES[key.replace(/[_-]+/g, '')] || humanKey(key) });
    api(`plugins/${encodeURIComponent(key)}`, 'GET', undefined, true).then(entry => {
      pluginInfo.set(key, { slug: key, name: entry.name || pluginInfo.get(key).name, logoUrl: entry.logoUrl });
      scheduleRender();
    }).catch(() => {});
  }
  return pluginInfo.get(key);
}
function logoHtml(plugin) {
  const image = brandLogo(plugin.slug || plugin.name, 24) || (plugin.logoUrl && /^https:\/\//i.test(plugin.logoUrl) ? `<img src="${esc(plugin.logoUrl)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : esc(plugin.name.slice(0, 1).toUpperCase()));
  return `<span class="chat-logo" aria-hidden="true">${image}</span>`;
}

/** The pay card (ADR 31): submitting it is the one approval of this order and amount. Card values go only to `orders/{id}/pay`. */
function payCardHtml(message, card, id) {
  const open = card.status === 'pending';
  const icon = name => `<span class="chat-pay-pick-icon">${svg(name, 16)}</span>`;
  const shipTo = card.address ? `<div class="chat-pay-pick still">${icon('mappin')}<span class="chat-pay-pick-text"><span>${t('Lieferung an', 'Deliver to')} ${esc(card.address)}</span></span></div>` : '';
  // Once it is decided the card says what, how much and how it went; the rest is gone (a new address is the news itself).
  const facts = !open ? (card.status === 'readdress' ? shipTo : '') : [
    card.gift?.recipient ? `<p>${t('Geschenk für', 'Gift for')} ${esc(card.gift.recipient)}${card.gift.message ? `: „${esc(card.gift.message)}“` : ''}</p>` : '',
    card.deliverBy ? `<p>${t(`Muss bis ${esc(card.deliverBy)} da sein`, `Must arrive by ${esc(card.deliverBy)}`)}</p>` : '',
    card.newShop ? `<p>${t(`Neuer Shop: Du hast noch nie bei ${esc(card.domain)} bestellt`, `New shop: you never ordered at ${esc(card.domain)}`)}</p>` : '',
  ].join('');
  // The pay card's shop is where the server itself fills the checkout once the user pays: asking that site for its
  // favicon tells it nothing new, so its logo may be fetched (other cards only show a kept one, see brand-logos.js).
  const found = brandOf({ name: card.shop, domain: card.domain, kinds: SHOP_KINDS });
  const shopBrand = found?.site ? { ...found, cached: false } : found;
  const shopTile = shopBrand ? brandLogoHtml(shopBrand, { cls: 'chat-tile chat-pay-logo', letter: String(card.shop || '').slice(0, 1) }) : tile('cart', 'fg-geld');
  const header = `<div class="approval-card__header">${shopTile}<div><div class="approval-card__title" id="pc${id}">${t(`Bezahlen bei ${esc(card.shop)}`, `Pay at ${esc(card.shop)}`)}${card.shop === card.domain ? '' : ` <small class="chat-pay-domain">${esc(card.domain)}</small>`}</div><p class="chat-pay-items">${esc(card.items)}</p></div>${open ? '' : `<b class="chat-pay-sum">${esc(card.total)}</b>`}</div>`;
  if (!open) {
    if (paysSelf() && PAY_OPENED.includes(card.status)) return paySelfHtml(message, card, id, header, '', '');
    const word = (PAY_STATES[card.status] || (() => esc(card.status)))();
    const ok = card.status === 'paid', busy = card.status === 'paying';
    return `<div class="approval-card chat-pay done" role="group" aria-labelledby="pc${id}" data-message-id="${id}" data-status="${esc(card.status)}">${header}${facts ? `<div class="approval-card__content">${facts}</div>` : ''}<div class="approval-card__footer"><span class="chat-result${ok ? '' : ' off'}"${busy ? ' data-busy' : ''}>${ok ? svg('check', 16) : busy ? loadingRing(14) : ''}${word}${card.last4 ? ` · •••• ${esc(card.last4)}` : ''}</span></div></div>`;
  }
  if (paysSelf()) return paySelfHtml(message, card, id, header, facts, shipTo);
  const cards = payCards(card);
  const prefill = takeCarry(message, cards);
  const saved = payPicked(message);
  const field = (name, label, type, auto, extra = '') => `<input class="chat-field" data-pay="${name}" data-keep="pay:${id}:${name}" type="${type}" autocomplete="${auto}" placeholder="${esc(label)}" aria-label="${esc(label)}"${prefill[name] ? ` value="${esc(prefill[name])}"` : extra}>`;
  const holder = card.address ? esc(card.address.split(',')[0]) : '';
  const chev = `<span class="chat-pay-chev">${svg('chevd', 14)}</span>`;
  const addresses = card.addresses || [];
  // Card and address: one row; pressed, the row becomes the list itself (the picked entry on top
  // keeps the chevron), so nothing shows twice. Pressing the picked entry again folds it.
  const openList = payOpen.get(String(message.id)), newAddress = payNewAddress.has(String(message.id));
  const row = (attrs, art, title, end) => `<button type="button" class="chat-pay-pick" ${attrs}>${art}<span class="chat-pay-pick-text"><span>${esc(title)}</span></span>${end}</button>`;
  const pickRow = (kind, label, entries) => {
    const picked = entries.find(e => e.selected) || entries[0];
    if (openList !== kind) return `<div class="chat-pay-group">${row(`data-pay-pick="${kind}" aria-expanded="false" aria-label="${label}: ${esc(picked.title)}"`, picked.art, picked.title, chev)}</div>`;
    const list = [picked, ...entries.filter(e => e !== picked)].map(e => e === picked
      ? row(`data-pay-pick="${kind}" aria-expanded="true" aria-label="${label}: ${esc(e.title)}"`, e.art, e.title, chev)
      : row(`role="option" aria-selected="false" data-pay-option="${kind}" data-value="${esc(e.value)}"`, e.art, e.title, '')).join('');
    return `<div class="chat-pay-group open" role="group" aria-label="${label}">${list}</div>`;
  };
  const addressRow = addresses.length ? pickRow('address', t('Lieferadresse', 'Delivery address'), [
    ...addresses.map(a => ({ value: a.entryId, selected: !newAddress && a.entryId === card.addressEntry, art: icon('mappin'), title: a.text || a.label })),
    { value: 'new', selected: newAddress, art: icon('plus'), title: t('Neue Adresse', 'New address') },
  ]) : shipTo;
  const cardRow = cards.length ? pickRow('card', t('Karte', 'Card'), [
    ...cards.map(c => ({ value: c.entryId, selected: saved?.entryId === c.entryId, art: cardMark(c.brand) || icon('card'), title: cardText(c) })),
    { value: 'new', selected: !saved, art: icon('plus'), title: t('Neue Karte', 'New card') },
  ]) : '';
  const keep = !payNoSave.has(String(message.id));
  // Typed fields sit in one box, a light line between them (number / expiry | CVC / name / keep).
  const newFields = `<div class="chat-pay-form inset"><span class="chat-pay-number">${cards.length ? '' : icon('card')}${field('number', t('Kartennummer', 'Card number'), 'text', 'cc-number', ' inputmode="numeric" maxlength="23" spellcheck="false"')}<span class="chat-pay-scheme" data-pay-scheme aria-live="polite"></span></span><div class="chat-pay-pair">${field('expiry', t('MM/JJ', 'MM/YY'), 'text', 'cc-exp', ' inputmode="numeric" maxlength="5"')}${field('cvc', t('Prüfnummer', 'CVC'), 'password', 'off', ' inputmode="numeric" maxlength="4" spellcheck="false"')}</div>${field('holder', t('Name auf der Karte', 'Name on the card'), 'text', 'cc-name', holder ? ` value="${holder}"` : '')}<div class="chat-pay-keep"><span id="pk${id}">${t('Karte samt Prüfnummer merken', 'Remember the card and its code')}</span><button type="button" class="toggle" role="switch" aria-checked="${keep}" aria-labelledby="pk${id}" data-pay-save></button></div></div>`;
  // A saved card with its security code needs nothing typed; without one the code is asked once and kept.
  const codeField = saved && !saved.hasCvc ? `<div class="chat-pay-form inset">${field('cvc', t('Prüfnummer', 'Security code'), 'password', 'off', ' inputmode="numeric" maxlength="4" spellcheck="false"')}<small class="chat-pay-note">${t('Wird verschlüsselt mit der Karte gespeichert.', 'Saved encrypted with the card.')}</small></div>` : '';
  // A new address is typed right here; this order then closes and the Orbi checks out again with it.
  const name = card.address ? esc(card.address.split(',')[0]) : '';
  const addressFields = `<div class="chat-pay-form inset">${field('name', t('Vor- und Nachname', 'Full name'), 'text', 'name', name ? ` value="${name}"` : '')}${field('street', t('Straße und Hausnummer', 'Street and number'), 'text', 'street-address')}<div class="chat-pay-pair">${field('zip', t('PLZ', 'Zip'), 'text', 'postal-code', ' inputmode="numeric" maxlength="10"')}${field('city', t('Ort', 'City'), 'text', 'address-level2')}</div><div class="chat-pay-keep"><span id="pa${id}">${t('Auch für spätere Käufe nehmen', 'Use for later purchases too')}</span><button type="button" class="toggle" role="switch" aria-checked="${payDefaultAddress.has(String(message.id))}" aria-labelledby="pa${id}" data-pay-default></button></div></div>`;
  // One quiet block: where it goes, how it is paid, what it costs.
  // A new address is typed right under its row, inside the box. The card stays choosable: it goes on to the pay card
  // the Orbi sends for the new address (payCarry).
  const below = saved ? codeField : newFields;
  const sheet = `<div class="chat-pay-sheet">${addressRow}${newAddress ? addressFields : ''}${cardRow}${below}<div class="chat-pay-total"><span>${t('Gesamt', 'Total')}</span><b>${esc(card.total)}</b></div></div>`;
  const error = payErrors.get(String(message.id));
  const submit = newAddress ? t('Adresse übernehmen', 'Use this address') : t(`${esc(card.total)} bezahlen`, `Pay ${esc(card.total)}`);
  return `<form class="approval-card chat-pay" role="group" aria-labelledby="pc${id}" data-message-id="${id}" data-status="pending" novalidate>${header}<div class="approval-card__content">${facts}${sheet}${error ? `<p class="error" role="alert">${esc(error)}</p>` : ''}</div><div class="approval-card__footer"><div class="approval-card__actions"><button class="btn${waits(message.id, 'cancel').cls}" type="button" data-pay-cancel${waits(message.id, 'cancel').attrs}>${t('Abbrechen', 'Cancel')}</button><button class="btn primary${waits(message.id, 'pay').cls}" type="submit" data-pay-submit${waits(message.id, 'pay').attrs}>${submit}</button></div></div></form>`;
}
/** The states in which the user is paying in their own browser. */
const PAY_OPENED = ['paying', 'screen'];
/** Where the user pays: the checkout or cart the server knows, else the shop. '' is never a link. */
const payLink = card => [card.url, card.domain && `https://${card.domain}`].map(safeUrl).find(url => url !== '#') || '';
/** The pay card where the user pays in their own browser (`can.pay` is "self"): shop, sum and the way there, never a card
 *  field. "Erledigt" and "Gerade nicht" are the buttons of the "Du bist dran" card the server sends after the click. */
function paySelfHtml(message, card, id, header, facts, shipTo) {
  const opened = card.status !== 'pending', link = payLink(card), error = payErrors.get(String(message.id));
  const go = label => (link ? `<a class="btn${opened ? '' : ' primary'}" href="${link}" target="_blank" rel="noopener noreferrer" data-pay-self>${label}</a>` : '');
  const note = `<p>${t('Der Warenkorb deines Orbis kommt nicht mit. Leg die Sachen im Shop selbst hinein.', 'Your Orbi’s cart does not come along. Add the items in the shop yourself.')}</p>`;
  const sheet = opened ? '' : `<div class="chat-pay-sheet">${shipTo}<div class="chat-pay-total"><span>${t('Gesamt', 'Total')}</span><b>${esc(card.total)}</b></div></div>`;
  const actions = opened ? go(t('Erneut öffnen', 'Open again'))
    : `<button class="btn${waits(message.id, 'cancel').cls}" type="button" data-pay-cancel${waits(message.id, 'cancel').attrs}>${t('Gerade nicht', 'Not now')}</button>${go(t('Im Browser bezahlen', 'Pay in your browser'))}`;
  return `<div class="approval-card chat-pay self" role="group" aria-labelledby="pc${id}" data-message-id="${id}" data-status="${esc(card.status)}">${header}<div class="approval-card__content">${facts}${note}${sheet}${error ? `<p class="error" role="alert">${esc(error)}</p>` : ''}</div><div class="approval-card__footer"><div class="approval-card__actions">${actions}</div></div></div>`;
}
/** The shop opened in the browser: the server ends the wait for the approval and asks "Erledigt" or "Gerade nicht". */
const paySelfSent = new Set();
async function paySelf(message) {
  const card = message.card, key = String(message.id);
  if (card.status !== 'pending' || paySelfSent.has(key)) return; // "Erneut öffnen" is only the link
  paySelfSent.add(key);
  payErrors.delete(key);
  try { await api(`orders/${encodeURIComponent(card.orderId)}/pay`, 'POST', { totalCents: card.totalCents, self: true }, true); }
  catch (error) { payErrors.set(key, germanError(error, t('Das hat nicht geklappt. Versuch es noch einmal.', 'That did not work. Try again.'))); render(); }
  finally { paySelfSent.delete(key); }
}
/** The card scheme's logo (Visa, Mastercard …) as a small tile that names the scheme, or ''. */
// The card scheme's real mark without a tile: Mastercard as its two circles, the others as their
// Simple Icons path in the brand colour (white in dark mode where the colour is too dark, chat.css).
function cardMark(key) {
  const m = key && MARKS[key]?.kind === 'pay' ? MARKS[key] : null;
  if (!m) return '';
  const art = key === 'mastercard'
    ? '<svg viewBox="0 0 38 24" aria-hidden="true" focusable="false"><circle cx="13" cy="12" r="10" fill="#EB001B"/><circle cx="25" cy="12" r="10" fill="#F79E1B"/><path fill="#FF5F00" d="M19 4a10 10 0 0 1 0 16a10 10 0 0 1 0-16z"/></svg>'
    : `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="${m.d}"/></svg>`;
  return `<i class="chat-pay-card" data-scheme="${esc(key)}" role="img" aria-label="${esc(m.name)}">${art}</i>`;
}
/** A saved card in words: "Visa •••• 4242" for a card the pay card saved, else its own name and the last four digits. */
const cardText = c => (/^Karte •••• \d{4}$/.test(c.label || '') ? `${MARKS[c.brand]?.name || t('Karte', 'Card')} •••• ${c.last4}` : `${c.label} · •••• ${c.last4}`);
/** Every saved card of a pay card, the default first (older cards carry only `savedCard`). */
const payCards = card => card.savedCards || (card.savedCard ? [card.savedCard] : []);
/** The saved card picked in this pay card, or null for a new card. */
function payPicked(message) {
  const cards = payCards(message.card), choice = payChoice.get(String(message.id));
  if (choice === 'new') return null;
  return cards.find(c => c.entryId === choice) || cards[0] || null;
}
/** The card choice and typed card fields carried over from the pay card the user gave a new address in (payCarry):
 *  applied once, to the next open pay card of the same chat. */
function takeCarry(message, cards) {
  const key = String(message.id);
  if (!payCarry || Date.now() - payCarry.at > 30 * 60000) { payCarry = null; return {}; }
  if (payCarry.chat !== activeKey || Number(message.id) <= Number(payCarry.after) || payChoice.has(key)) return {};
  const carry = payCarry;
  payCarry = null;
  const still = carry.choice !== 'new' && cards.some(c => c.entryId === carry.choice);
  payChoice.set(key, still ? carry.choice : 'new');
  if (carry.noSave) payNoSave.add(key);
  return still ? {} : carry.values;
}
/** The lists of a pay card open and fold: what stands below glides, the choices fade in. */
const watchPay = key => watchRows(() => document.querySelector(`#chatColumn [data-message-id="${CSS.escape(key)}"]`), '.chat-pay-group, .chat-pay-pick[data-pay-option], .chat-pay-form, .chat-pay-total, .approval-card__footer',
  el => `${el.classList[0]}:${el.dataset.value ?? el.querySelector('[data-pay-pick]')?.dataset.payPick ?? ''}`, { height: true });
/** After a choice the list folds and its rows are gone: the focus goes to a named place. By its number (placeFocus) it would land on
 *  "Abbrechen", and the next Enter would cancel the order. */
const focusPay = (key, target) => document.querySelector(`#chatColumn [data-message-id="${CSS.escape(key)}"] ${target}`)?.focus({ preventScroll: true });
/** A row of a pay card's card or address list was picked. */
async function choosePay(button, message) {
  const key = String(message.id), card = message.card, value = button.dataset.value;
  payOpen.delete(key);
  if (button.dataset.payOption === 'card') {
    const code = button.closest('form')?.querySelector('[data-pay="cvc"]');
    if (code) code.value = '';
    payChoice.set(key, value); payErrors.delete(key); const play = watchPay(key); render(); play();
    focusPay(key, value === 'new' ? '[data-pay="number"]' : '[data-pay-pick="card"]'); return;
  }
  payErrors.delete(key);
  if (value === 'new') { payNewAddress.add(key); render(); document.querySelector(`#chatColumn [data-message-id="${key}"] [data-pay="street"]`)?.focus(); return; }
  payNewAddress.delete(key);
  if (value === card.addressEntry) { render(); focusPay(key, '[data-pay-pick="address"]'); return; }
  const picked = card.addresses?.find(a => a.entryId === value);
  await changeAddress(message, { addressEntry: value }, picked?.text || card.address);
}
/** Sends another address of a pay card (a saved one or a typed one): this order closes, the Orbi checks out again. */
async function changeAddress(message, body, text) {
  const key = String(message.id), card = message.card;
  if (payAddressBusy.has(key) || busyCards.has(message.id)) return;
  payAddressBusy.add(key);
  const entry = document.querySelector(`#chatColumn [data-message-id="${CSS.escape(key)}"]`);
  if (entry) payWaits(entry, message, 'pay');
  try {
    await api(`orders/${encodeURIComponent(card.orderId)}/address`, 'POST', body, true);
    // Shown at once; the server's own update of the card says the same.
    payNewAddress.delete(key); busyCards.delete(message.id);
    message.card = { ...card, status: 'readdress', address: text };
    render();
  } catch (error) {
    busyCards.delete(message.id);
    const held = body.addressEntry && document.activeElement?.closest(`[data-message-id="${CSS.escape(key)}"]`);
    payErrors.set(key, germanError(error, t('Die Adresse ließ sich nicht ändern.', 'The address could not be changed.'))); render();
    if (held) focusPay(key, '[data-pay-pick="address"]');
  }
  finally { payAddressBusy.delete(key); busyCards.delete(message.id); }
}
/** Shows the scheme of the typed number from its first digits; only the scheme name, never the digits. */
function updatePayScheme(input) {
  const slot = input.closest('.chat-pay-number')?.querySelector('[data-pay-scheme]');
  if (!slot) return;
  const key = cardBrand(input.value);
  if (slot.dataset.scheme !== (key || '')) { slot.dataset.scheme = key || ''; slot.innerHTML = cardMark(key); }
}
/** Formats the card number in groups of four and the expiry as MM/JJ while typing; the caret stays behind the same digit. */
function formatPayInput(input, deleting) {
  const digits = input.value.replace(/\D/g, '');
  let next, padded = 0;
  if (input.dataset.pay === 'number') next = digits.slice(0, 19).replace(/(\d{4})(?=\d)/g, '$1 ');
  else {
    let d = digits.slice(0, 4);
    if (d.length === 1 && d > '1') { d = `0${d}`; padded = 1; } // "4" can only be April
    next = d.length > 2 || (d.length === 2 && !deleting) ? `${d.slice(0, 2)}/${d.slice(2)}` : d;
  }
  if (next === input.value) return;
  // The 0 put before a month counts as typed, or the caret would land between 0 and 4 ("04/" → "02/48" instead of "04/28").
  const before = input.value.slice(0, input.selectionStart ?? input.value.length).replace(/\D/g, '').length + padded;
  input.value = next;
  let caret = 0;
  for (let seen = 0; caret < next.length && seen < before; caret++) if (/\d/.test(next[caret])) seen++;
  if (!deleting && /[ /]/.test(next[caret] || '')) caret++;
  try { input.setSelectionRange(caret, caret); } catch {}
}
const luhn = digits => digits.length >= 12 && digits.length <= 19 && [...digits].reverse().reduce((sum, ch, i) => { let d = Number(ch); if (i % 2) { d *= 2; if (d > 9) d -= 9; } return sum + d; }, 0) % 10 === 0;
/** The pressed button of a pay card turns until the server has answered; the other one is off meanwhile. */
function payWaits(card, message, what) {
  busyCards.set(message.id, what);
  card.querySelectorAll('[data-pay-submit], [data-pay-cancel]').forEach(button => { button.disabled = true; });
  setBusy(card.querySelector(what === 'cancel' ? '[data-pay-cancel]' : '[data-pay-submit]'));
  redrawRow(card);
}
async function submitPay(form, message) {
  const card = message.card, key = String(message.id), value = name => form.querySelector(`[data-pay="${name}"]`)?.value?.trim() || '';
  if (payNewAddress.has(key)) {
    const address = { name: value('name'), street: value('street'), zip: value('zip'), city: value('city') };
    if (Object.values(address).some(v => !v)) { payErrors.set(key, t('Name, Straße, PLZ und Ort fehlen noch.', 'Name, street, zip and city are still missing.')); render(); return; }
    const picked = payPicked(message);
    const carry = { at: Date.now(), chat: activeKey, after: message.id, choice: picked ? picked.entryId : 'new', noSave: payNoSave.has(key), values: { number: value('number'), expiry: value('expiry'), holder: value('holder') } };
    await changeAddress(message, payDefaultAddress.has(key) ? { address, makeDefault: true } : { address }, `${address.name}, ${address.street}, ${address.zip} ${address.city}`);
    if (message.card.status === 'readdress') payCarry = carry;
    form.querySelectorAll('[data-pay]').forEach(input => { input.value = ''; });
    return;
  }
  const saved = payPicked(message);
  const body = { totalCents: card.totalCents, card: { cvc: value('cvc') } };
  let problem = '';
  if (saved) body.savedCard = saved.entryId;
  else {
    const number = value('number').replace(/\D/g, '');
    Object.assign(body.card, { number, expiry: value('expiry'), holder: value('holder') });
    body.save = !payNoSave.has(key);
    if (!body.card.holder) problem = t('Der Name auf der Karte fehlt.', 'The name on the card is missing.');
    if (!/^(0[1-9]|1[0-2])\/\d{2}$/.test(body.card.expiry)) problem = t('Schreib das Ablaufdatum als MM/JJ.', 'Write the expiry date as MM/YY.');
    if (!luhn(number)) problem = t('Die Kartennummer stimmt nicht. Prüf die Ziffern.', 'The card number is not right. Check the digits.');
  }
  const stored = saved?.hasCvc && !body.card.cvc;
  if (!stored && !/^\d{3,4}$/.test(body.card.cvc)) problem = problem || t('Die Prüfnummer hat 3 oder 4 Ziffern.', 'The security code has 3 or 4 digits.');
  if (problem) { payErrors.set(key, problem); render(); return; }
  payErrors.delete(key);
  if (busyCards.has(message.id)) return; // one payment per click, also after a redraw
  payWaits(form, message, 'pay');
  try {
    await api(`orders/${encodeURIComponent(card.orderId)}/pay`, 'POST', body, true);
    form.querySelectorAll('[data-pay]').forEach(input => { input.value = ''; });
    payNoSave.delete(key);
  } catch (error) {
    payErrors.set(key, germanError(error, t('Bezahlen hat nicht geklappt. Versuch es noch einmal.', 'Paying did not work. Try again.')));
    busyCards.delete(message.id); render();
  } finally { busyCards.delete(message.id); } // paid: the button turns on until the server's new state of the card is here
}

/** The words of a "Du bist dran" option in the UI language: the server stores German ("Erledigt"), the button and the user's bubble show the same text. */
const handoffOption = label => ({ 'Erledigt': t('Erledigt', 'Done'), 'Gerade nicht': t('Gerade nicht', 'Not now') })[label] || String(label || '');
function cardHtml(message, chat) {
  const card = message.card, id = esc(message.id), name = esc(chat.name);
  if (card.kind === 'batch') return batchCardHtml(card, batchStateOf(card.approvalId), { name: chat.name, id: `bc${message.id}`, attrs: ` data-message-id="${id}"` });
  if (card.kind === 'connect') {
    const plugin = pluginOf(card.plugin), title = esc(plugin.name);
    if (card.status === 'connected') return `<div class="chat-card status" data-message-id="${id}">${logoHtml(plugin)}${texts(t(`${title} verbunden`, `${title} connected`))}<span class="chat-result">${svg('check', 16)}</span></div>`;
    if (closedCards.has(cardKey(message))) return `<div class="chat-card status" data-message-id="${id}">${logoHtml(plugin)}${texts(title)}<span class="chat-result off">${t('Übersprungen', 'Skipped')}</span></div>`;
    const opened = !card.manual && connectOpened.has(cardKey(message)) && card.status === 'pending';
    return `<div class="chat-card hint narrow" data-message-id="${id}">${logoHtml(plugin)}${texts(t(`${title} verbinden`, `Connect ${title}`), card.manual ? t('Leg ein Service-Konto an und füg den Schlüssel unten ein.', 'Create a service account and paste its key below.') : '')}<div class="chat-actions"><button type="button" class="btn quiet" data-connect="later">${t('Gerade nicht', 'Not now')}</button>${card.status === 'failed' && !card.manual ? `<button type="button" class="btn${waits(message.id, 'renew').cls}" data-connect="renew"${waits(message.id, 'renew').attrs}>${t('Neuen Link holen', 'Get a new link')}</button>` : `<a class="btn" href="${safeUrl(card.url)}" target="_blank" rel="noopener noreferrer" data-connect="open">${card.manual ? t('Anleitung öffnen', 'Open guide') : opened ? t('Erneut öffnen', 'Open again') : t('Verbinden', 'Connect')}</a>`}</div>${card.status === 'failed' ? `<p class="error">${t('Anmeldung ist nicht gestartet. Versuch es noch einmal.', 'Sign-in did not start. Try again.')}</p>` : ''}</div>`;
  }
  if (card.kind === 'secureForm') {
    // A compact row: icon tile, title, the site it is for, one button. "Öffnen" opens the form in a small dialog (openSecure).
    const meta = secureMeta(card), site = card.status === 'pending' ? siteHost(card) : '';
    const end = card.status === 'pending'
      ? `<button class="btn" type="button" data-secure-open>${t('Öffnen', 'Open')}</button>`
      : `<span class="chat-result">${svg('check', 16)}${t('Gespeichert', 'Saved')}</span>`;
    return `<div class="chat-card row chat-secure" data-message-id="${id}" data-secure-status="${card.status === 'pending' ? 'pending' : 'done'}">${tile(meta.icon)}${texts(esc(meta.title), esc(site || ''))}${end}</div>`;
  }
  if (card.kind === 'payCard') return payCardHtml(message, card, id);
  if (card.kind === 'draft') {
    const open = card.status === 'draft' || card.status === 'error', mail = isMail(card), reply = !!card.inReplyTo;
    const channel = mail ? t('E-Mail', 'Email') : card.channel ? esc(pluginOf(card.channel).name) : t('Nachricht', 'Message');
    // The card reads like a letter: logo and subject on top, then one sheet with the addresses, the text and the files.
    const logo = brandLogo(card.channel, 24) ? logoHtml({ slug: card.channel, name: card.channel }) : tile(mail ? 'mail' : 'message');
    const row = (label, key, value, placeholder) => `<div><span>${label}</span><input class="chat-field" data-df="${key}" data-keep="draft:${id}:${key}" value="${esc(value)}" placeholder="${placeholder}" aria-label="${label}" autocomplete="off" spellcheck="false"></div>`;
    const shown = (label, value) => value ? `<div><span>${label}</span><b>${esc(value)}</b></div>` : '';
    // An answer to a mail: recipient, subject and thread are the server's, so only the text can change.
    const from = shown(t('Von', 'From'), card.sender?.name); // the mailbox it goes out from, set by the server for every mail, also one through a plugin
    const rows = from + (open && !reply
      ? `${row(t('An', 'To'), 'recipients', card.recipients.join(', '), mail ? 'name@example.com' : '')}${ccShownOf(message) ? row('Cc', 'cc', (card.cc || []).join(', '), 'name@example.com') : ''}${bccShownOf(message) ? row('Bcc', 'bcc', (card.bcc || []).join(', '), 'name@example.com') : ''}`
      : `${shown(t('An', 'To'), card.recipients.join(', '))}${shown('Cc', (card.cc || []).join(', '))}${shown('Bcc', (card.bcc || []).join(', '))}`);
    // Everything else the plugin gets with it (more addresses, a thread), never hidden.
    const extra = reply ? '' : (card.extraArguments || []).map(item => shown(esc(item.name), item.value)).join('');
    const body = open
      ? `<textarea class="chat-field chat-mailtext" data-df="body" data-keep="draft:${id}:body" rows="3" aria-label="${t('Nachricht', 'Message')}">${esc(card.body)}</textarea>`
      : `<div class="chat-text-field">${markdown(card.body)}</div>`;
    // The files that go out with it, as the same chips the composer shows; an open card can drop them or add more.
    const files = card.attachments?.length ? chatAttachmentGroupHtml(card.attachments.map(file => ({
      name: file.name, size: file.size, mimeType: file.mediaType,
      // What goes out can be looked at before "Senden".
      ...(open ? { removable: true, nameAttrs: { 'data-preview': file.id, 'aria-label': t(`${file.name} ansehen`, `View ${file.name}`) }, removeLabel: t('Anhang entfernen', 'Remove attachment'), removeAttrs: { 'data-draft-file-remove': file.id } } : { href: `/api/attachments/${encodeURIComponent(file.id)}`, download: true }),
    })), { label: t('Anhänge', 'Attachments') }) : '';
    // An answer to a mail a routine got: the line it answers (the server wrote it, ADR 29 D6).
    // A stranger may set where answers go: another address than the sender's is said in words.
    const elsewhere = reply && card.inReplyTo.from && card.recipients[0] && card.recipients[0].toLowerCase() !== card.inReplyTo.from.toLowerCase();
    const answers = (elsewhere ? `<p class="chat-reply-quote">${esc(t(`Die Antwort geht an ${card.recipients[0]}, nicht an ${card.inReplyTo.from}. So wünscht es der Absender.`, `The answer goes to ${card.recipients[0]}, not to ${card.inReplyTo.from}. The sender asks for that.`))}</p>` : '') + (card.inReplyTo?.quote ? `<p class="chat-reply-quote">${t('Antwort auf', 'Answers')} ${esc(card.inReplyTo.from || '')}: ${esc(card.inReplyTo.quote)}</p>` : '');
    const letter = `<div class="chat-letter">${rows || extra ? `<div class="chat-fields">${rows}${extra}</div>` : ''}${body}${files}</div>`;
    // Only a mail has a subject; a message is headed by its app.
    const subject = open && !reply && (mail || card.subject)
      ? `<input class="chat-field chat-subject" data-df="subject" data-keep="draft:${id}:subject" value="${esc(card.subject || '')}" placeholder="${t('Betreff', 'Subject')}" aria-label="${t('Betreff', 'Subject')}" autocomplete="off">`
      : card.subject ? `<b class="chat-subject">${esc(card.subject)}</b>` : '';
    const header = end => `<div class="chat-card-header">${logo}<div class="chat-letter-head">${subject}<span class="chat-channel${subject ? '' : ' alone'}">${channel}</span></div>${end}</div>`;
    if (!open) {
      // Decided: one line that says what went where; the letter itself is one tap away.
      const word = { sent: t('Gesendet', 'Sent'), discarded: card.errorCode === 'send_unclear' ? t('Verworfen, unklar, ob gesendet', 'Discarded, unclear whether sent') : t('Verworfen', 'Discarded'), sending: t('Wird gesendet …', 'Sending …') }[card.status] || esc(card.status), sent = card.status === 'sent';
      const busy = card.status === 'sending';
      return `<div class="chat-card draft done" data-message-id="${id}">${header(`<span class="chat-result ${sent ? '' : 'off'}"${busy ? ' data-busy' : ''}>${sent ? svg('check', 16) : busy ? loadingRing(14) : ''}${word}</span>`)}<details class="chat-details"${busy ? ' open' : ''}><summary>${esc(card.recipients.join(', ')) || t('Nachricht', 'Message')}${svg('chevd', 14)}</summary>${letter}</details></div>`;
    }
    // A quiet "Verwerfen" and one "Senden" pill; its arrow opens the rest (attach a file, add Cc or Bcc).
    const busy = busyCards.has(message.id) ? ' disabled' : '', send = waits(message.id, 'send'), drop = waits(message.id, 'discard');
    const actions = `<div class="chat-actions"><button class="btn quiet${drop.cls}" type="button" data-draft="discard"${drop.attrs}>${t('Verwerfen', 'Discard')}</button><span class="chat-send-split" role="group" aria-label="${t('Senden', 'Send')}"><button class="btn${send.cls}" type="button" data-draft="send"${send.attrs}>${t('Senden', 'Send')}</button><button class="btn" type="button" data-draft-menu aria-haspopup="menu" aria-expanded="false" aria-label="${t('Weitere Optionen', 'More options')}"${draftUploads.has(message.id) ? ' aria-busy="true"' : ''}${busy}>${draftUploads.has(message.id) ? loadingRing(14) : svg('chevd', 14)}</button></span></div>`;
    return `<div class="chat-card draft" data-message-id="${id}">${header('')}${answers}${letter}${card.error ? `<p class="error">${esc(germanError({ code: card.errorCode, message: card.error }, t('Senden hat nicht geklappt. Versuch es noch einmal.', 'Sending did not work. Try again.')))}</p>` : ''}${actions}</div>`;
  }
  if (card.kind === 'approval') {
    const open = card.status === 'pending';
    if (!open) deciding.delete(card.approvalId);
    const chosen = deciding.get(card.approvalId);
    const answer = (value, classes, words, extra = '') => `<button class="${classes}" type="button" data-approval="${value}"${extra}${chosen ? ` disabled${chosen === value ? ' data-chosen' : ''}` : ''}>${words}</button>`;
    // A replaced file or skill stays a `loeschen` card (no "Immer erlauben"), but says what happens.
    const [icon, title] = card.overwrite ? OVERWRITE : APPROVAL[card.reason] || ['shield', t(`will etwas tun, das deine Freigabe braucht (${esc(card.label || card.reason)})`, `wants to do something that needs your approval (${esc(card.label || card.reason)})`)];
    // What exactly happens: the Orbi's own summary, else the checked action ("Löscht endgültig: rm …").
    // A deletion says why first, in the Orbi's plain words; below it the files the server found in the command.
    // The title is the server's sentence about the action (0.5.15), never the Orbi's words or a command;
    // old cards have none and keep the earlier title.
    const sentence = card.sentence ? t(card.sentence.de, card.sentence.en) : '';
    const why = card.why ? readable(card.why) : sentence && message.text ? readable(message.text) : '';
    const named = sentence || message.text ? '' : deletionTitle(card.text, card.detail), what = sentence || named || readable(message.text || serverText(card.text) || '');
    // The title says in plain words what happens (the Orbi's summary, else the checked action), cut to two
    // lines. Everything else (the kind of step, why, the whole text, the files or command the server found) is
    // folded into "Details".
    const checked = sentence && card.command ? card.command : card.text && card.text !== message.text && !named ? readable(serverText(card.text)) : '';
    const details = [checked, card.detail ? readable(readableDetail(card.detail)) : ''].filter(Boolean).join('\n');
    const extra = !!details && details !== what, long = what.length > LONG_APPROVAL;
    const shown = [long && !(extra && details.includes(what)) ? what : '', extra ? details : ''].filter(Boolean).join('\n\n');
    const rule = approvalLabel(card.label) || card.reason;
    const kind = card.overwrite ? t('Überschreiben', 'Overwrite') : APPROVAL_KIND[card.reason]?.() || esc(rule);
    // An address alone does not say what goes there: then the Orbi's reason is in sight as well.
    // A deletion at an address is titled by the end of it ("nachrichten/100"), so its address is looked for too.
    const reasoned = why && ['nachricht', 'veroeffentlichen', 'loeschen'].includes(card.reason) && /https?:\/\//.test(card.reason === 'loeschen' ? `${what}\n${card.detail || ''}` : what), whyLine = why ? `<p class="fg-why"><b>${t('Warum', 'Why')}:</b> ${esc(why)}</p>` : '';
    // What the card does not show of a command or of a file that goes out.
    const notes = [cutNote(card.detail), ...fileNotes(card.detail)].filter(Boolean), missing = notes.length > 4 ? [...notes.slice(0, 3), t(`+${notes.length - 3} weitere`, `+${notes.length - 3} more`)] : notes;
    const cut = missing.map(note => `<p class="fg-target">${esc(note)}</p>`).join('');
    const more = (why && !reasoned) || shown ? `<details class="chat-details"><summary>${t('Details', 'Details')}${svg('chevd', 14)}</summary><p class="fg-kind">${kind}</p>${reasoned ? '' : whyLine}${shown ? `<div class="chat-code-row">${esc(shown)}</div>` : ''}</details>` : '';
    // What it hits (repository, file, folder …): in sight without a click, so two cards that read
    // the same are told apart.
    const hits = (card.target || []).map(([label, value]) => label === 'more' ? t(`+${value} weitere`, `+${value} more`) : `${TARGET_LABEL[label]?.() || label}: ${value}`).join(' · ');
    // Which files go: the sentence only says that something is deleted, two cards must still differ.
    const files = sentence && card.reason === 'loeschen' && !card.overwrite ? deletionTitle(card.text, card.detail) : '';
    const target = [files, hits].filter(Boolean).map(line => `<p class="fg-target">${esc(line)}</p>`).join('');
    const state = { allowed: t('Erlaubt', 'Allowed'), denied: t('Abgelehnt', 'Denied'), expired: t('Abgelaufen', 'Expired'), closed: t('Geschlossen', 'Closed') }[card.status] || esc(card.status);
    const heading = what
      ? `<span class="fg-what${long ? '' : ' full'}">${named ? esc(what).replace(/„[^“]*“|“[^”]*”/g, '<span class="fg-name">$&</span>') : esc(what).replace(/(\d) (?=€)/g, '$1\u00a0')}</span>`
      : `${esc(name)} ${title}`;
    // No keys here: an approval is only ever decided by a click (a stray Enter must not allow a deletion).
    // No clock either: a card stays open until it is decided (only money cards run out, on the server).
    const actions = open
      ? `<div class="approval-card__actions">${(typeof card.alwaysAllow === 'boolean' ? card.alwaysAllow : canAlwaysAllow(card.reason)) ? answer('always', 'btn quiet fg-always', t('Immer erlauben', 'Always allow'), ` title="${t(`${esc(name)} fragt bei „${esc(rule)}“ nicht mehr`, `${esc(name)} will stop asking for “${esc(rule)}”`)}"`) : ''}${answer('deny', 'btn', t('Ablehnen', 'Deny'))}${answer('allow', `btn ${card.reason === 'loeschen' ? 'danger' : 'primary'}`, t('Erlauben', 'Allow'))}</div>`
      : `<span class="chat-result ${card.status === 'allowed' ? '' : 'off'}">${card.status === 'allowed' ? svg('check', 14) : ''}${state}</span>`;
    return `<div class="approval-card chat-approval${open ? '' : ' done'}" role="group" aria-labelledby="ap${id}" data-variant="default" data-message-id="${id}"${chosen ? ' data-deciding' : ''}><div class="approval-card__header">${tile(icon, `fg-${esc(card.reason)}`)}<div class="approval-card__title" id="ap${id}">${heading}</div></div>${target || reasoned || more || open ? `<div class="approval-card__content">${reasoned ? whyLine : ''}${target}${cut}${more}${open ? `<p class="fg-kind fg-tap">${t('Nur ein Tipp auf den Knopf zählt, keine Antwort im Chat.', 'Only a tap on a button counts, not a reply in the chat.')}</p>` : ''}</div>` : ''}<div class="approval-card__footer">${actions}</div></div>`;
  }
  if (card.kind === 'handoff') {
    // "Du bist dran": plain and friendly. The buttons carry the words of the card's options, so the user bubble after the click says exactly what was pressed.
    const screen = !!card.screen && can('liveScreen'), done = handoffOption(card.options?.[0] || 'Erledigt'), later = handoffOption(card.options?.[1] || 'Gerade nicht');
    const heading = esc(serverText(card.question)) || t(`${name} braucht dich kurz`, `${name} needs you for a moment`);
    return `<div class="approval-card chat-handoff" role="group" aria-labelledby="ho${id}" data-variant="default" data-message-id="${id}"><div class="approval-card__header">${tile(screen ? 'desktop' : 'user')}<div class="approval-card__title" id="ho${id}">${heading}</div></div><div class="approval-card__footer"><div class="approval-card__actions">${!screen || card.orderId || card.cancel ? `<button class="btn quiet" type="button" data-option="1">${esc(later)}</button>` : ''}<button class="btn${screen ? '' : ' primary'}" type="button" data-option="0">${esc(done)}</button>${screen ? `<button class="btn primary" type="button" data-screen>${t('Bildschirm öffnen', 'Open screen')}</button>` : ''}</div></div></div>`;
  }
  if (card.kind === 'block' || card.kind === 'stack') return blockHtml(message); // step 7 cards (ADR 29): products, flights, weather … drawn by core/blocks.js; a stack is several in one message
  return card.kind === 'question' ? questionGroupHtml([message], 0) : '';
}

/** Every question card is THE approval card (core/approval-card.js): one card, or several cards in a row
 *  as one card to click through; all answers go out together at the end. After sending, the card stays
 *  (slightly dimmed) and shows every question with its answer, a skipped one as skipped. */
const questionDone = card => card.picked != null || card.answer != null || card.skipped === true || card.confirmed === true;
/** A question card message → an approval-card question (old cards: typed answer allowed when there are options).
 *  The card shows the options' names only, no description lines (maintainer, 2026-12-18). */
const questionOf = message => {
  const card = message.card, options = card.options || [];
  return { id: String(message.id), title: card.question, options: options.map((label, index) => ({ ...optionOf(label, index, card.recommended), description: '' })), selectionMode: card.multi ? 'multiple' : 'single', allowCustom: card.allowCustom ?? options.length > 0, allowSkip: card.allowSkip !== false };
};
/** What the server stored on an answered card, as an approval-card answer. */
const storedAnswer = card => {
  if (card.skipped || !questionDone(card)) return null;
  const custom = card.answer != null ? { custom: card.answer } : {};
  return { selected: card.picked == null ? [] : [].concat(card.picked).map(String), ...custom };
};
// A status question ("Stand?") is answered by the server and never counts as the user writing: it closes no card and answers no run.
// A card answer (a tap on another card) does not close a question card either.
const isStatusAsk = message => !!message.statusAsk || message.kind === 'status_ask';
/** In a group the server closes the card (`closedBy`), and one of an Orbi that left waits for nobody. */
const questionOpen = (message, closedBefore) => !questionDone(message.card) && message.id > closedBefore && message.card.closedBy == null
  && (message.groupId == null || !!groupById(message.groupId)?.members.includes(message.sender));
function questionGroupHtml(group, closedBefore) {
  const first = group[0], open = group.filter(message => questionOpen(message, closedBefore));
  const sent = !open.length, items = sent ? group : open;
  // Questions the person never answered (a message in the chat closed them, nothing picked or skipped) leave no card behind:
  // a new Orbi's onboarding questions would otherwise stay as a grey "Deine Antworten - Im Chat beantwortet" card.
  if (sent && items.every(item => !questionDone(item.card) && item.card.skipped !== true)) return '';
  // Nor does a dismissed "how do we go on" card (`--next` on a result).
  if (sent && items.every(item => item.card.next && item.card.picked == null && item.card.answer == null)) return '';
  const key = `${activeKey}:${first.id}`, state = groupSteps.get(key) || createState(); groupSteps.set(key, state);
  state.step = Math.min(state.step, items.length - 1);
  const questions = normalizeQuestions(items.map(questionOf));
  const view = sent ? { ...state, sent: true, value: Object.fromEntries(items.map(item => [String(item.id), storedAnswer(item.card)]).filter(([, answer]) => answer)) } : state;
  // "Nein" on a yes/no card is sent as a skip: it is an answer, not a skipped question.
  const declined = item => item.card.skipped === true && isConfirmation(questionOf(item));
  const inChat = sent && items.some(item => !questionDone(item.card)), allSkipped = sent && items.every(item => item.card.skipped === true && !declined(item));
  const done = allSkipped ? `<span class="chat-result off">${t('Übersprungen', 'Skipped')}</span>`
    : `<span class="chat-result">${inChat ? '' : svg('check', 14)}${inChat ? t('Im Chat beantwortet', 'Answered in the chat') : t('Beantwortet', 'Answered')}</span>`;
  const byId = new Map(items.map(item => [String(item.id), item.card]));
  // A sent question without an answer: "Nein" on a yes/no card, skipped on the card, or closed by a message in the chat.
  const noAnswer = question => byId.get(question.id)?.skipped !== true ? t('Im Chat beantwortet', 'Answered in the chat')
    : isConfirmation(question) ? t('Nein', 'No') : t('Übersprungen', 'Skipped');
  return approvalCardHtml(questions, view, {
    id: `q${first.id}`, className: `chat-question${sent ? ' answered' : ''}`, variant: first.card.next ? 'tertiary' : 'default', dismissable: questions.every(question => question.allowSkip), done, noAnswer,
    title: question => inlineMarkdown(question.title), customAttrs: question => ` data-keep="answer:${esc(question.id)}"`,
    attrs: ` data-message-id="${esc(first.id)}" data-question-group="${items.map(item => esc(item.id)).join(',')}"`,
  });
}

/** The visible blocks of the feed for drawRows: a run of bubbles, a card, a system row, a time mark … */
function blocksFor(list, cur) {
  const blocks = [], type = cur.type, chat = cur.chat;
  let shownDay = '', day = null, run = null;
  let answer = null, above = null; // whose answer this message is part of, and the block above it (core/feed-rows.js answerOf)
  let named = null; // in a group: the answer the last Orbi name stands for; anyone else writing clears it
  // One small chip per day, right before the first thing drawn that day: a quiet system line too, so it never stands under
  // the line of its own day. A message that draws nothing brings no chip.
  const dayMark = () => { if (!day) return; blocks.push(`<div class="chat-time">${day.label}</div>`); shownDay = day.key; day = null; run = null; above = null; named = null; };
  const push = html => {
    if (html) dayMark();
    blocks.push(sameRequest(html, answer !== null && answer === above)); run = null;
    if (html && answer !== named) named = null;
    if (html) above = html.startsWith('<div class="chat-run from-bot') ? answer : null;
  };
  // A picked option shows inside its answered card, not again as a chat message.
  const picks = new Map();
  for (const message of list) {
    const card = message.card;
    if (card?.kind === 'question' && card.picked != null) picks.set(String(message.id), [].concat(card.picked).map(i => card.options[i]).join(', '));
    if (card?.answeredBy != null) answerMessages.add(String(card.answeredBy));
  }
  // The same sign-in error twice (e.g. at the Orbi's first start and again after the next message) shows once: the newest card, which has "Jetzt anmelden".
  const lastSignIn = new Map();
  for (const message of list) if (message.role === 'bot' && message.error && !hasOwnCard(message) && loginNeeded(message)) lastSignIn.set(loginNeeded(message), message.id);
  const supersededSignIn = message => message.role === 'bot' && message.error && !hasOwnCard(message) && lastSignIn.get(loginNeeded(message)) !== undefined && lastSignIn.get(loginNeeded(message)) !== message.id;
  // Question cards right after each other become one card to click through (one alone too), in a group those of one Orbi.
  const groups = new Map(), grouped = new Set();
  {
    let streak = [];
    const flush = () => { if (streak.length) { groups.set(String(streak[0].id), streak); streak.forEach(item => grouped.add(String(item.id))); } streak = []; };
    for (const message of list) {
      if (isHidden(message)) continue;
      if (type === 'group' && streak.length && streak[0].sender !== message.sender) flush();
      // A group's card carries its question as text, too (group_question.rs).
      if (message.card?.kind === 'question' && !message.card.next && (type === 'group' || !message.text)) streak.push(message); else flush();
    }
    flush();
  }
  // Orbi-to-Orbi traffic: one quiet, openable line per handoff (handoff-line.js); a fan-out is one line, an answer folds into its line.
  const lines = new Map(), announced = new Set(), told = toldStops(list);
  if (type === 'bot') {
    const visible = list.filter(message => !isHidden(message));
    let before = null;
    for (const item of groupHandoffs(visible)) {
      if (item.kind === 'line') {
        lines.set(String(item.messages[0].id), item);
        // One short announcement per handoff. When the Orbi already wrote an interim bubble right before ("Ich hol dir von beiden
        // einen Tipp."), that is the announcement and the `--say` sentence is not shown as a second bubble. A final that took that interim's
        // place (same row, kind 'final') is still that bubble; one of another request is not.
        if (item.role === 'sent' && saidBefore(before, item.messages[0])) announced.add(String(item.messages[0].id));
      }
      before = item.kind === 'message' ? item.message : null;
    }
  }
  // A group request has one voice (D15): the handoff rows are lines, the routing line opens to the other members' texts.
  const groupItems = new Map(), hiddenMembers = new Set();
  if (type === 'group') {
    for (const item of groupChatItems(list)) if (item.kind !== 'message') groupItems.set(String(item.kind === 'line' ? item.messages[0].id : item.message.id), item);
    for (const message of list) if (message.msgKind === 'member') hiddenMembers.add(String(message.id));
  }
  const closedBefore = Math.max(0, ...list.filter(message => message.role === 'user' && !message.cardAnswer && !isStatusAsk(message)).map(message => Number(message.id) || 0));
  // The server runs again only the newest failed work, and only while the Orbi has nothing to do (runner.rs retry_failed).
  const lastError = Math.max(0, ...list.filter(message => message.error).map(message => Number(message.id) || 0));
  const retryRefused = message => Number(message.id) < lastError || working(cur) || !!chat.waiting;
  // The fixed words on a card follow the language the user wrote in before it (core/i18n.js speak).
  const voice = chatVoice();
  let asked = false;
  for (const message of list) {
    const said = voice(message); // an answer that comes late speaks the language of its own request
    if (message.role === 'user') asked ||= !message.cardAnswer;
    speak(null); // only the cards themselves speak the user's language
    const spoken = said ? ` data-lang="${said}"` : '';
    if (type === 'bot' && isHidden(message)) continue;
    answer = type === 'bot' ? (message.role === 'bot' ? answerOf(message, 'bot') : null) : fromOrbi(message) ? answerOf(message, message.sender) : null;
    if (type === 'bot' && supersededSignIn(message)) continue;
    if (type === 'bot' && message.role === 'user' && message.replyTo != null && picks.get(String(message.replyTo)) === message.text) continue;
    if (type === 'bot' && message.role === 'user' && answerMessages.has(String(message.id))) continue;
    if (grouped.has(String(message.id)) && !groups.has(String(message.id))) continue;
    // The exact time of a message is in its menu (Info).
    const dayKey = new Date(message.at).toDateString();
    day = dayKey === shownDay ? null : { key: dayKey, label: dayLabel(message.at) };
    const started = animated.get(`${activeKey}:${message.id}`), age = Date.now() - started;
    // `is-new`: what moves inside a card that just came in (events, bars, a parcel on its way) plays once and goes on over a re-render too.
    const entering = age < ms(ENTRY_MS), animate = age < ms(NEW_MS) ? `${entering ? ' chat-entry-in' : ''} is-new` : '', delay = animate ? `${entering ? ` data-entry-age="${age}"` : ''} data-new-age="${age}"` : ''; // a re-render mid-animation continues it (applied via CSSOM: the CSP blocks style="")
    if (type === 'group' && hiddenMembers.has(String(message.id))) continue;
    if (type === 'group' && groupItems.has(String(message.id))) {
      const item = groupItems.get(String(message.id)), ctx = { nameOf: id => botById(id)?.name || '', botOf: botById, orb: orbOf, age, fileHtml: attachmentHtml, group: true, sayBubble: (text, id, toIds, key) => {
        // The asker's sentence is part of its answer: its name stands there once.
        answer = answerOf(message, id); const again = answer === named; named = answer;
        return sayBubbleHtml(text, id, !again, toIds, key);
      } };
      push(item.kind === 'route' ? routeLineHtml(item, ctx) : handoffLineHtml(item, ctx));
      continue;
    }
    if (message.msgKind === 'stopped') { if (!told.has(String(message.id))) push(stopLineHtml(message)); continue; }
    if (type === 'bot' ? message.role === 'status' : message.kind === 'status_answer') { // the server's answer to "Stand?": a plain Orbi bubble, no label
      const text = String(message.text || '').trim();
      if (text) push(`<div class="chat-run from-bot${animate}"${delay}><article class="chat-entry" data-message-id="${esc(message.id)}"><div class="chat-bubble bot chat-status-answer">${esc(text)}</div></article></div>`);
      continue;
    }
    if (type === 'bot' && SYSTEM_ROLES.has(message.role) && (!message.card || onlyQuiet(message.card))) {
      const text = String(message.text || '').replace(/\s*<untrusted_data_[\s\S]*$/, '').replace(/\s+/g, ' ').trim();
      const webhook = /<untrusted_data_webhook>/.test(message.text || '');
      if (message.role === 'routine') { const [routine, ...rest] = text.split(': '); /* "name: order" (cron.rs); a name with a time such as 7:45 stays whole */ push(systemHtml('clock', message.card?.quiet ? t('Nichts Neues', 'Nothing new') : webhook ? t('Von außen gestartet: Routine', 'Started from outside: routine') : t('Routine gestartet', 'Routine started'), rest.length ? routine : text, message.id)); }
      else if (lines.has(String(message.id))) push(handoffLineHtml(lines.get(String(message.id)), { nameOf: id => botById(id)?.name || '', botOf: botById, orb: orbOf, age, fileHtml: attachmentHtml, sayBubble: announced.has(String(message.id)) ? null : (text, id, toIds, key) => sayBubbleHtml(text, id, false, toIds, key) })); // Orbi-to-Orbi: sent, asked or answered
      continue;
    }
    if (groups.has(String(message.id))) { speak(said); const who = type === 'group' && senderOf(message, type), asker = who ? senderHtml(who) : ''; const group = groups.get(String(message.id)), html = questionGroupHtml(group, closedBefore);
      if (type === 'group') answer = null; // a card of its own under the name of its Orbi, never part of the bubbles around it
      if (html) push(`<div class="chat-run from-bot${animate}"${delay} data-card-run${spoken}>${asker}${html}</div>`);
      // Answered with a message of one's own, a question reads as the chat it was, like a decided "Du bist dran": without it the
      // order above it would stand there without an answer. Only the questions before the user's first words go (onboarding).
      else if (asked || type === 'group') push(`<div class="chat-run from-bot${animate}"${delay}>${asker}<article class="chat-entry" data-message-id="${message.id}"><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(group.map(item => serverText(item.card.question)).filter(Boolean).join('\n\n')))}</div>${reactionsHtml(message)}${hoverBarHtml()}</article></div>`);
      continue;
    }
    // A group bubble with result cards stays a bubble under its Orbi's name; the cards follow it.
    const groupCards = type === 'group' && (message.card?.kind === 'block' || message.card?.kind === 'stack');
    if (message.card && !signInCard(message) && !groupCards) {
      const card = message.card;
      // A full usage limit with a program that has room: its offer and one button (ADR 40's line stays without it).
      if (card.kind === 'line' && card.next) { push(`<div class="chat-run from-bot${animate}"${delay} data-card-run>${noticeHtml(message.id, `${esc(serverText(card.title))} · ${esc(serverText(card.text))}<br>${t('Weiter mit', 'Continue with')} ${esc(card.next.label)}?`, `<button class="btn${waits(message.id, 'next').cls}" type="button" data-limit-next${waits(message.id, 'next').attrs}>${t('Weiter', 'Continue')}</button>`)}</div>`); continue; }
      if (card.kind === 'line') { push(systemHtml(card.icon, serverText(card.title), serverText(card.text), message.id, true)); continue; } // a short status line (ADR 29), like the other system lines: in the app's language
      speak(said);
      // A decided "Du bist dran" reads as the chat it was (maintainer, 2026-12-11): the Orbi's request as its
      // bubble, the user's answer as theirs. Closed by the server: the request alone.
      if (card.kind === 'handoff' && card.picked != null) {
        push(`<div class="chat-run from-bot${animate}"${delay}><article class="chat-entry" data-message-id="${message.id}"><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(serverText(card.question || message.text || '')))}</div>${reactionsHtml(message)}${hoverBarHtml()}</article></div>`);
        const answer = card.picked < 0 ? '' : handoffOption(card.options?.[card.picked] || '');
        if (answer) push(`<div class="chat-run from-user"><article class="chat-entry"><div class="chat-bubble user">${esc(answer)}</div></article></div>`);
        continue;
      }
      if (card.kind === 'question') {
        if (message.text) push(`<div class="chat-run from-bot${animate}"${delay}><article class="chat-entry" data-message-id="${message.id}"><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(withoutCardChips(message.text, message.attachments)))}</div>${reactionsHtml(message)}${hoverBarHtml()}</article></div>`);
        const html = questionGroupHtml([message], closedBefore);
        if (html) push(`<div class="chat-run from-bot${animate}"${delay} data-card-run${spoken}>${html}</div>`);
        continue;
      }
      if (card.kind === 'error') {
        const fix = card.retried || card.fix === 'retry' && retryRefused(message) ? null : ERROR_FIXES[card.fix]; // the server runs an order again only once
        // Another model or key alone does not run the failed order again: the second button does.
        const again = (card.fix === 'model' || card.fix === 'key') && card.turn && !card.retried && !card.delegated && !retryRefused(message);
        push(`<div class="chat-run from-bot${animate}"${delay} data-card-run${spoken}>${noticeHtml(message.id, inlineMarkdown(serverText(message.text || '')), fix ? `<button class="btn${card.fix === 'retry' ? waits(message.id, 'retry').cls : ''}" type="button" data-error-fix="${esc(card.fix)}"${busyCards.has(message.id) ? ' disabled' : ''}>${fix()}</button>${again ? `<button class="btn${waits(message.id, 'retry').cls}" type="button" data-error-fix="retry"${waits(message.id, 'retry').attrs}>${ERROR_FIXES.retry()}</button>` : ''}` : '')}</div>`);
        continue;
      }
      if (message.text && card.kind !== 'approval' && card.kind !== 'batch') push(`<div class="chat-run from-bot${animate}"${delay}><article class="chat-entry" data-message-id="${message.id}"><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(withoutCardChips(message.text, message.attachments)))}</div>${reactionsHtml(message)}${hoverBarHtml()}</article></div>`);
      if (card.kind === 'block' || card.kind === 'stack') {
        // The Orbi's text under a card (`botctl show --text-after`) follows that card as a bubble of its own.
        // Its key (message and part) keeps a keyboard focus on it through a render, like the other blocks of SPOT_ATTRS.
        blockParts(message).forEach((part, index) => {
          push(`<div class="chat-run from-bot${animate}"${delay} data-card-run${spoken}>${part.html}</div>`);
          if (part.after) push(`<div class="chat-run from-bot${animate}"${delay}><article class="chat-entry" data-after-text data-focus-key="after:${message.id}:${index}"><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(part.after))}</div></article></div>`);
        });
        continue;
      }
      push(`<div class="chat-run from-bot${animate}"${delay} data-card-run${spoken}>${cardHtml(message, chat)}</div>`);
      continue;
    }
    if (type === 'bot' && message.role === 'bot' && message.error) {
      if (/^(?:Gestoppt|Okay, ich hab gestoppt)\b/.test(message.text || '')) continue; // old rows: the stop button already showed it
      if (closedCards.has(cardKey(message)) || message.card?.retried) continue; // signed in, and its order runs again
      const signIn = loginNeeded(message), raw = String(message.text || '').trim(), plain = serverText(raw) !== raw ? serverText(raw) : germanError(raw, '');
      const close = `<button class="btn quiet" type="button" data-close-card>${t('Schließen', 'Close')}</button>`;
      push(`<div class="chat-run from-bot${animate}"${delay} data-card-run${spoken}>${signIn && heldAccounts.has(signIn)
        ? noticeHtml(message.id, t('Die Anmeldung hat geklappt, aber Google gibt dieses Konto erst frei, wenn du es bei Google bestätigst.', 'Sign-in worked, but Google only allows this account once you verify it at Google.'), `${close}${heldAccounts.get(signIn) ? `<a class="btn" href="${esc(heldAccounts.get(signIn))}" target="_blank" rel="noopener noreferrer">${t('Bestätigen', 'Verify')}${svg('external', 14)}</a>` : ''}<button class="btn" type="button" data-sign-in-check="${signIn}">${t('Erneut prüfen', 'Check again')}</button>`)
        : signIn
        ? noticeHtml(message.id, t(`${esc(HARNESS_LABELS[signIn])} ist nicht angemeldet`, `${esc(HARNESS_LABELS[signIn])} is not signed in`), `${close}<button class="btn" type="button" data-sign-in="${signIn}">${t('Jetzt anmelden', 'Sign in now')}</button>`)
        : noticeHtml(message.id, esc(plain) || t('Das hat nicht geklappt', 'That did not work'), close, plain ? '' : raw.slice(0, 300))}</div>`);
      continue;
    }
    // A group's fixed notice (group.rs NOTICES) is no Orbi's answer: a small card with its figure.
    const notice = type === 'group' && message.sender && GROUP_NOTICES.get(String(message.text || '').trim());
    if (notice) {
      const bot = botById(message.sender);
      push(`<div class="chat-system" data-message-id="${message.id}" role="note"><span>${bot ? orbOf(bot, 20) : ''}<em>${esc(notice(bot?.name || 'Orbi'))}</em></span></div>`);
      continue;
    }
    const webhook = type === 'group' && message.routine && /<untrusted_data_webhook>/.test(message.text || '');
    if (type === 'group' && message.routine) push(systemHtml('clock', webhook ? t('Von außen gestartet: Routine', 'Started from outside: routine') : 'Routine', message.routine)); // a routine started this discussion (ADR 21)
    const user = isUser(message, type), sender = senderOf(message, type), who = user ? 'user' : `bot:${sender?.id || ''}`;
    const files = message.attachments || [];
    const text = message.text ? mentionHtml(markdown(user ? message.text : message.routine ? message.text.replace(/\s*<untrusted_data_[\s\S]*$/, '') : serverText(withoutCardChips(message.text, message.attachments)))) : '';
    // In a group the name comes back with a new request (old messages without a number stay one run).
    const newRequest = type === 'group' && !user && message.requestId != null && answer !== named;
    const joins = !day && run && run.who === who && !message.replyTo && !message.byItself && !newRequest;
    const bubble = text || message.replyTo ? `<div class="chat-bubble ${user ? 'user' : 'bot'}" tabindex="0" role="group" aria-label="${t('Nachricht von', 'Message from')} ${esc(user ? t('dir', 'you') : sender?.name || message.routine || chat.name)}">${quoteHtml(message, type)}${text}</div>` : '';
    // An Orbi's pictures and files come under its text ("ein Bild unter dem Text"); the user's stay above theirs.
    const fileList = files.map(file => attachmentHtml(file, user)).join('');
    const entry = `<article class="chat-entry${animate}"${delay} data-message-id="${message.id}">${user ? fileList + bubble : bubble + fileList}${reactionsHtml(message)}${bubble || fileList ? hoverBarHtml() : ''}</article>`;
    if (joins) run.items.push(entry);
    else {
      dayMark();
      // Nobody asked for it (ADR 40): one quiet word above, no badge.
      if (message.byItself) push(`<div class="chat-time" data-by-itself>${t('Von selbst gemeldet', 'Reached out on its own')}</div>`);
      const name = type === 'group' && !user && sender && (answer === null || answer !== named);
      named = user ? null : answer;
      run = { who, same: answer !== null && answer === above, shell: `chat-run ${user ? 'from-user' : 'from-bot'}`, items: [...(name ? [senderHtml(sender)] : []), entry] };
      blocks.push(run);
    }
    above = answer;
    if (groupCards) {
      blockParts(message).forEach(part => {
        push(`<div class="chat-run from-bot${animate}"${delay} data-card-run>${part.html}</div>`);
        if (part.after) push(`<div class="chat-run from-bot${animate}"${delay}><article class="chat-entry" data-after-text><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(part.after))}</div></article></div>`);
      });
      run = null;
    }
  }
  speak(null);
  return blocks;
}
/** The asking Orbi's sentence before a handoff line, as a normal bubble (in a group under the asking member's name). */
function sayBubbleHtml(text, botId, group, toIds = [], key = '') {
  const bot = botById(botId);
  return `<div class="chat-run from-bot">${group && bot ? senderHtml(bot) : ''}<article class="chat-entry" data-handoff-say data-focus-key="say:${esc(key)}"><div class="chat-bubble bot" tabindex="0">${mentionHtml(markdown(namesAsMentions(text, toIds.map(botById).filter(Boolean).map(other => other.name))))}</div></article></div>`;
}
/** Who writes in a group: the Orbi and its name, once above the first bubble of an answer. */
const senderHtml = bot => `<div class="chat-sender">${orbOf(bot, 20)}<span>${esc(bot.name)}</span></div>`;
/** How long a message may be on its way before its bubble stands in the chat by itself: the usual answer of the server is faster. */
const SEND_SHOWN_MS = 120;
/** What this window sent and shows already is on its way; `message` is the server's row of it. */
const isShownSend = (item, message) => item.shown && message.id > item.after && (message.clientId ? message.clientId === item.body.clientId : message.text?.trim() === item.body.text.trim());
/** Messages whose answer takes a moment: the text must not be gone from the field and nowhere to be seen. */
function sendingHtml(cur) {
  const last = [...(messages.get(cur.key)?.values() || [])].slice(-20);
  return (outbox.get(cur.key) || []).filter(item => item.sending && item.shown && !last.some(message => isUser(message, cur.type) && isShownSend(item, message))).map(({ body, files, reply }) => `<div class="chat-run from-user"><article class="chat-entry" data-sending="${esc(body.clientId)}">
      <span class="chat-sending" role="status">${loadingRing(14)}<span class="sr-only">${t('Wird gesendet …', 'Sending …')}</span></span>
      <div class="chat-bubble user">${quoteHtml(body, cur.type, reply)}${files.length ? `<p>${files.map(file => esc(file.name)).join(', ')}</p>` : ''}${mentionHtml(markdown(body.text))}</div></article></div>`).join('');
}
function failedHtml(cur) {
  return (outbox.get(cur.key) || []).filter(item => !item.sending && !item.editing).map(({ body, files, reply, error }) => {
    const id = esc(body.clientId), disabled = emptyGroup(cur) ? ' disabled' : '';
    const reason = error || t('Nicht gesendet', 'Not sent');
    const names = files.map(file => esc(file.name)).join(', ');
    return `<div class="chat-run from-user"><article class="chat-entry" data-failed="${id}" data-focus-key="failed:${id}">
      <div class="chat-bubble user">${quoteHtml(body, cur.type, reply)}${names ? `<p>${names}</p>` : ''}${mentionHtml(markdown(body.text))}</div>
      <p class="chat-status-line"><span>${esc(reason)}</span>
        <button type="button" data-retry="${id}"${disabled}>${t('Erneut senden', 'Send again')}</button>
        <button type="button" data-edit-failed${disabled}>${t('Bearbeiten', 'Edit')}</button>
        <button type="button" data-discard-failed>${t('Verwerfen', 'Discard')}</button></p></article></div>`;
  }).join('');
}
const WORK_STATE = 'working';
const THINKING = 'Ich denke nach'; // the server's sentence for "nothing to tell" (status.rs) // the Orbi's own animation state while it works (core/orbi.js)
/** The live line is no live region: its sentence changes often and would be read again every time. Screen readers hear
 *  it once when it appears, and when the Orbi starts to wait; in between it is there to be read. */
function sayLive(text) {
  const region = $('#chatAnnounce');
  if (region) region.textContent = text;
}
/** The live line: the working Orbi figure and one short sentence of what it does right now (a group's line: groupLiveRow). */
const ghostOf = ghost => { ghost.removeAttribute('data-live'); ghost.classList.remove('chat-live-in'); return ghost; };
let liveSwap = false; // the live line replaces another live line in the same render: no entry animation
/** Orbis whose final answer is in the chat: it took the place of their live line. A new sentence, turn or message of the user brings the line back. */
const answered = new Set();
const liveSince = new Map(); // bot id -> when its live line first showed (it fades in once; a re-render mid-animation continues it)
function liveRow(bot, text) {
  // Hard rule (maintainer, 2026-11-29): short plain status sentences ("Speichert eine Datei") show only here, in the live line; raw tool calls never show anywhere.
  const sentence = serverText(text) || t('Ich denke nach', 'Thinking');
  if (!liveSince.has(bot.id)) { liveSince.set(bot.id, liveSwap ? 0 : Date.now()); sayLive(`${bot.name}: ${sentence}`); }
  const age = Date.now() - liveSince.get(bot.id), fresh = age < ms(LIVE_MS) ? ` chat-live-in" data-entry-age="${age}` : '';
  return `<div class="chat-live${fresh}" data-live="${esc(bot.id)}">${orbOf(bot, 30, `data-state="${WORK_STATE}"`)}<span class="chat-live-text">${textShimmerHtml(sentence)}</span></div>`;
}
function liveHtml(cur) {
  if (cur.type === 'bot') {
    const bot = botById(cur.chat.id) || cur.chat, state = live.get(bot.id) || {};
    if (bot.paused || !(state.working ?? bot.working) || answered.has(bot.id)) { liveSince.delete(bot.id); return ''; }
    // Hard rule (maintainer, 2026-11-29): no streamed model text, only the live line. Interim text comes as real messages.
    return liveRow(bot, state.status || bot.status);
  }
  return groupLiveRow(cur.chat);
}
/** The sentences of the Orbis working for a group, from their current steps, each once. */
const groupSentences = ids => [...new Set(ids.map(id => serverText(live.get(id)?.status || botById(id)?.status) || t('Ich denke nach', 'Thinking')))];
const liveTurn = new Map(); // group id -> which sentence the group's live line shows
/** A group's one live line (D30, maintainer 2026-12-08: "nur die Orbi-Avatare und daneben nen Satz, der sich ständig aktualisiert"):
 *  the figures of every member working for this group, no names, and one sentence that goes through their current steps.
 *  Members whose turn is queued show the same way, still and quiet, until one starts. Nothing opens. */
function groupLiveRow(group) {
  const workers = group.members.filter(id => worksInGroup(id, group.id) && !answered.has(id));
  const ids = workers.length ? workers : group.members.filter(id => waitsInGroup(id, group));
  const key = `group:${group.id}`, waiting = !workers.length;
  if (!ids.length) { liveSince.delete(key); liveTurn.delete(group.id); return ''; }
  const bots = ids.map(botById);
  const sentences = waiting ? [bots.every(bot => bot.paused) ? t('Pausiert', 'Paused') : t('Wartet, bis es losgeht', 'Waiting to start')] : groupSentences(ids);
  const sentence = sentences[(liveTurn.get(group.id) || 0) % sentences.length];
  const names = bots.map(bot => bot.name).join(', ');
  if (!liveSince.has(key)) { liveSince.set(key, liveSwap ? 0 : Date.now()); sayLive(`${names}: ${sentence}`); }
  const age = Date.now() - liveSince.get(key), fresh = age < ms(LIVE_MS) ? ` chat-live-in" data-entry-age="${age}` : '';
  const figures = bots.map(bot => orbOf(bot, 26, waiting ? '' : `data-state="${WORK_STATE}"`)).join('');
  return `<div class="chat-live chat-live-group${waiting ? ' waiting' : ''}${fresh}" role="group" aria-label="${esc(names)}" data-live="${esc(key)}" data-bots="${esc(ids.join(' '))}"><span class="chat-live-figures" aria-hidden="true">${figures}</span><span class="chat-live-text">${waiting ? esc(sentence) : textShimmerHtml(sentence)}</span></div>`;
}
/** Every few seconds the group's live line shows the next working Orbi's step. */
const LIVE_TURN_MS = 2600;
setInterval(() => {
  const cur = current(), row = cur?.type === 'group' && document.querySelector('#chatColumn .chat-live-group:not(.waiting)');
  if (!row || document.hidden) return;
  const sentences = groupSentences(row.dataset.bots.split(' '));
  if (sentences.length < 2) return;
  const next = ((liveTurn.get(cur.chat.id) || 0) + 1) % sentences.length;
  liveTurn.set(cur.chat.id, next);
  swapLiveText(row, sentences[next]);
}, LIVE_TURN_MS);
/** Puts a new sentence into a live line in place, so the line does not flicker. */
function swapLiveText(row, text) {
  const span = row?.querySelector(':scope > .chat-live-text'), shimmer = span?.querySelector('.text-shimmer');
  if (!span || !shimmer || shimmer.querySelector('.text-shimmer__text')?.textContent === text) return !!span;
  redrawRow(row); setShimmerText(shimmer, text); span.classList.remove('new'); void span.offsetWidth; span.classList.add('new'); // both shimmer layers change together
  return true;
}
/** Changes the live sentence in place, so the line does not flicker on every update. */
function updateLive(botId, text) {
  const own = $(`#chatColumn .chat-live[data-live="${CSS.escape(botId)}"]`);
  if (own) return swapLiveText(own, text);
  // In a group the newest step of a working member shows at once in the group's line.
  const group = [...document.querySelectorAll('#chatColumn .chat-live-group:not(.waiting)')].find(row => row.dataset.bots.split(' ').includes(botId));
  const cur = current();
  if (!group || cur?.type !== 'group') return false;
  liveTurn.set(cur.chat.id, Math.max(0, groupSentences(group.dataset.bots.split(' ')).indexOf(text)));
  return swapLiveText(group, text);
}
/** A paused Orbi: one small button above the input bar lets it go on. */
function renderPaused(cur) {
  const box = $('#chatPaused'), name = cur?.type === 'bot' && cur.chat.paused ? cur.chat.name : '';
  if (box.dataset.name === name) return; // the button keeps its focus while the chat is drawn again
  const focused = box.contains(document.activeElement);
  box.dataset.name = name;
  box.innerHTML = name ? `<button type="button" data-resume title="${esc(t(`${name} ist pausiert. Fortsetzen`, `${name} is paused. Resume`))}" aria-label="${esc(t(`${name} ist pausiert. Fortsetzen`, `${name} is paused. Resume`))}">${svg('playfill', 14)}${t('Fortsetzen', 'Resume')}</button>` : '';
  if (focused && !name) $('#chatInput').focus();
}
/** The first questions a new user can tap: in an empty chat, and under the Orbi's greeting until the user writes. */
function suggestionsHtml(cur) {
  const first = cur.type === 'group' && botById(liveMembers(cur.chat)[0]);
  const suggestions = emptyGroup(cur) ? [] : first ? [t(`@${first.name} stell dich kurz vor`, `@${first.name} introduce yourself briefly`), t('Was könnt ihr gemeinsam für mich tun?', 'What can you do for me together?')] : [t('Was kannst du?', 'What can you do?'), t('Wie wird morgen das Wetter?', 'What will the weather be tomorrow?')];
  return suggestions.map(text => `<button type="button" class="suggestion" data-suggestion="${esc(text)}">${esc(text)}</button>`).join('');
}
/** A new Orbi greets at once, so its chat is never empty: the suggestions stay under the greeting until the user writes
 *  something or the Orbi is at work. Only a fresh chat counts: a few plain answers of the Orbi itself, no card, no error,
 *  nothing from a routine, another Orbi or a relayed job (a chat of routine reports is not a new chat). */
const FIRST_STEPS_MAX = 3;
const greetingLike = (message, type) => !message.card && !message.error && !message.routine && !message.delegationId && !isStatusAsk(message)
  && (type === 'group' ? message.sender != null && !message.kind && message.msgKind !== 'member' : message.role === 'bot' && !message.fromBot);
function firstStepsHtml(cur, list, live) {
  if (live || hasMore.get(cur.key) || !list.length || list.length > FIRST_STEPS_MAX || !list.every(message => greetingLike(message, cur.type))) return '';
  const buttons = suggestionsHtml(cur);
  return buttons ? `<div class="chat-actions chat-first-steps" data-focus-key="hello">${buttons}</div>` : '';
}
function helloHtml(cur) {
  return `<div class="chat-hello" data-focus-key="hello">${avatar(cur.chat, cur.type, 64)}<h2>${esc(cur.chat.name)}</h2><p>${esc(cur.type === 'group' ? t(`${liveMembers(cur.chat).length} ${liveMembers(cur.chat).length === 1 ? 'Orbi' : 'Orbis'}. Ein gemeinsamer Chat.`, `${liveMembers(cur.chat).length} ${liveMembers(cur.chat).length === 1 ? 'Orbi' : 'Orbis'}. One shared chat.`) : cur.chat.job || t('Womit legen wir los?', 'Where do we start?'))}</p><div class="chat-actions">${suggestionsHtml(cur)}</div></div>`;
}
/** The first-start texts only when the server really has no chat: before its state arrives (a slow or lost connection)
 *  and while a chat is being opened, the start value "no Orbis" is not the answer yet. */
const noChats = () => stateIsLoaded() && !store.get().bots.length && !store.get().groups.length;
const loadingChatsText = () => t('Wird geladen …', 'Loading …');
function emptyHtml() {
  return `<div class="chat-hello">${orb('rundi', 92, 'data-state="blick"')}<h2>${t('Dein Team. Deine Regeln.', 'Your team. Your rules.')}</h2><p>${t('Lege deinen ersten Orbi an und gib ihm eine eigene Aufgabe, ein Gedächtnis und Routinen.', 'Create your first Orbi and give it its own job, a memory and routines.')}</p><div class="chat-actions"><button type="button" class="btn primary" data-new-orbi>${t('Ersten Orbi anlegen', 'Create your first Orbi')}</button></div></div>`;
}

/** What a keyboard user can land on inside a message, a card or the column (in Tab order). */
const FOCUSABLE = 'button, a[href], input, select, textarea, summary, [tabindex]:not([tabindex="-1"])';
const canFocus = element => !element.disabled && !element.closest('[hidden], [inert]');
const focusables = root => [...root.querySelectorAll(FOCUSABLE)].filter(canFocus);
/** The blocks of the feed the focus can sit in, each by a key a render keeps: a message (a text and its card can share
 *  one id, hence nth) and every other block with controls (a failed send, the load
 *  error, the first suggestions, the asking Orbi's sentence before a handoff line, the text under a card), marked with
 *  data-focus-key. */
const SPOT_ATTRS = ['data-message-id', 'data-focus-key'];
const SPOT_BLOCK = SPOT_ATTRS.map(name => `[${name}]`).join(', ');
const spotBlock = (root, spot) => root.querySelectorAll(`[${spot.attr}="${CSS.escape(spot.key)}"]`)[Math.max(spot.nth, 0)];
/** Where the focus sits in the feed, by block rather than by element: a row that changed is built anew, so the focused
 *  bubble, card button or "Load older messages" would otherwise be gone and the focus fall to the page (keyboard users
 *  then start again at the sidebar). `visible`: a keyboard focus (:focus-visible), the only one that may move on to
 *  another control or into the message box; a tap or click that focused a button never opens the screen keyboard. */
function focusSpot(root, element) {
  if (!element || !root.contains(element) || element.closest('[data-keep]')) return null; // typed fields: see snapshot
  if (element.matches('[data-load-more]')) return { more: true, visible: element.matches(':focus-visible') };
  return entrySpot(root, element);
}
/** Controls known by what they are rather than by their place: a reaction chip (its emoji) and a hover bar button (its
 *  kind). Reactions come and go (a new one, one taken back, someone else's in a group), so a number would land on a
 *  neighbour, and Enter there would take a reaction back or add one. */
const CONTROL_IDS = ['data-reaction', 'data-hover'];
const controlId = element => {
  const name = CONTROL_IDS.find(attr => element.hasAttribute(attr));
  return name ? `[${name}="${CSS.escape(element.getAttribute(name))}"]` : null;
};
/** The block of `element` and its place among the block's controls, disabled ones included: a control that was just
 *  disabled keeps its number, and the one that comes back enabled after a failed request is the same one. `id`: see
 *  controlId. */
function entrySpot(root, element) {
  const block = element.closest(SPOT_BLOCK); if (!block || !root.contains(block)) return null;
  const attr = SPOT_ATTRS.find(name => block.hasAttribute(name)), key = block.getAttribute(attr);
  const same = [...root.querySelectorAll(`[${attr}="${CSS.escape(key)}"]`)];
  return { attr, key, nth: same.indexOf(block), index: [...block.querySelectorAll(FOCUSABLE)].indexOf(element), id: controlId(element), visible: element.matches(':focus-visible') };
}
/** A card decision disables its buttons, and a disabled button drops the focus at once. The card's place is noted here
 *  and the next render puts the focus back on it, or in the message box once the card has nothing left to press.
 *  Returns the controls and the spot: a request that fails gives the focus back to the card (focusBack). */
let lostSpot = null;
function disableCard(entry, selector = 'button, input') {
  const controls = [...entry.querySelectorAll(selector)], column = $('#chatColumn'), active = document.activeElement;
  const spot = (column && controls.includes(active) && entrySpot(column, active)) || null;
  if (spot) lostSpot = spot;
  controls.forEach(control => { control.disabled = true; });
  redrawRow(entry);
  return { controls, spot };
}
/** Puts the focus back on its spot (see focusSpot) when it fell to the page; a focus the user moved elsewhere stays.
 *  `again`: also when the focus sits where the last placeFocus put it (a card whose request failed takes it back). */
let refocusing = false; // the focus moved back by placeFocus, not by the user: no scroll of their own (focusin)
let placed = null; // the element the last placeFocus focused
function placeFocus(root, spot, { again = false } = {}) {
  const active = document.activeElement;
  if (!spot || active && active !== document.body && active.isConnected && !(again && active === placed)) return;
  let target, scroll = false;
  if (spot.more) {
    // The button stays the place to come back to; when the whole history is in, its place goes to the oldest message.
    target = root.querySelector('[data-load-more]') || focusables(root)[0]; scroll = spot.visible;
  } else {
    const block = spotBlock(root, spot), own = block ? [...block.querySelectorAll(FOCUSABLE)] : [];
    // A control known by what it is (controlId) is that one or gone (a reaction taken back), never the one now at its number.
    const same = spot.id ? block?.querySelector(spot.id) : own[spot.index];
    // The same control when it is still there; for a keyboard user else the next one of the block from its place on (the
    // first one when none follows), or (an answered card, a block that is gone) the message box, where the conversation goes on.
    const next = own.slice(Math.max(spot.index, 0)).find(canFocus) || own.find(canFocus);
    target = same && canFocus(same) ? same : spot.visible ? next || $('#chatInput:not(:disabled)') : null;
    // Nothing to land on yet (the message box is off in a group without members): the next render tries again.
    if (!target && spot.visible) { lostSpot = spot; return; }
  }
  if (!target) return;
  refocusing = true;
  try { target.focus({ preventScroll: !scroll }); placed = target; } finally { refocusing = false; }
}
// A focus the user moves themselves is theirs: a failed card request never takes it back from there. Typing, a key or a
// click where placeFocus put it (the message box) counts too: the user works there now, and a later Space or Enter must
// not land on the card's button and send the answer again. A card spot still waiting for a render (lostSpot) goes too.
const userActed = () => { if (!refocusing) { placed = null; lostSpot = null; } };
for (const type of ['focusin', 'keydown', 'input', 'pointerdown']) document.addEventListener(type, userActed, true);
/** After a card request that failed: the card works again and a keyboard user's focus goes back onto it, also from the
 *  message box where the render in between had put it. */
function focusBack(spot) {
  lostSpot = null;
  if (spot) placeFocus($('#chatColumn'), spot, { again: true });
}
const isTyped = element => element.value !== element.defaultValue.replace(/\r\n?/g, '\n');
/** Keeps typed values of card inputs (secure form, free answer, draft edit) and the focus across re-renders. */
function snapshot(root) {
  const values = new Map();
  root.querySelectorAll('[data-keep]').forEach(element => {
    // A draft field nobody typed into follows the server: kept, an old window would put old text back and send it.
    if (element.dataset.df && !isTyped(element)) return;
    values.set(element.dataset.keep, element.value);
  });
  const active = document.activeElement, focused = active?.closest?.('#chatColumn [data-keep]');
  // A control that was just disabled has lost the focus too, even while the browser still reports it as focused.
  const lost = !active || active === document.body || !!active.disabled;
  const spot = (lost && lostSpot) || focusSpot(root, active);
  lostSpot = null;
  return { values, focus: focused?.dataset.keep, start: focused?.selectionStart, end: focused?.selectionEnd, spot, sideways: sidewaysSpots(root) };
}
// What the user scrolled sideways inside a message (a wide table, the hours of the weather, a code block) stays there when the
// feed is drawn anew: the message, the element's first class and which one of them in that message it is.
const scrolledSideways = new Set();
const sidewaysIn = (root, id, kind) => [...root.querySelectorAll(`[data-message-id="${CSS.escape(id)}"] ${kind}`)];
function sidewaysSpots(root) {
  const spots = [];
  for (const el of scrolledSideways) {
    const id = el.scrollLeft && root.contains(el) && el.closest('[data-message-id]')?.dataset.messageId;
    if (!id) continue;
    const kind = el.classList[0] ? `.${CSS.escape(el.classList[0])}` : el.localName;
    spots.push({ id, kind, index: sidewaysIn(root, id, kind).indexOf(el), left: el.scrollLeft });
  }
  scrolledSideways.clear();
  return spots;
}
// Menus that open on a button in the feed: the arrow beside "Senden" of a mail draft, a handoff line to several Orbis.
const FEED_MENU_BUTTONS = '[data-draft-menu], [data-handoff-pair]';
/** The open menu's button when it is in the feed, and its place there (block, n-th menu button), before a rebuild. */
function feedMenuSpot(column) {
  const anchor = openMenuAnchor();
  if (!anchor || !column.contains(anchor)) return null;
  const spot = anchor.matches(FEED_MENU_BUTTONS) ? entrySpot(column, anchor) : null;
  return { anchor, spot, index: spot ? [...spotBlock(column, spot).querySelectorAll(FEED_MENU_BUTTONS)].indexOf(anchor) : -1 };
}
/** A rebuild of the feed (a live event, a poll, the Bcc row) keeps a menu open on a feed button: the button goes back in place
 *  of its new copy, so the menu, aria-expanded and the focus return stay with a button in the page. A button that is gone
 *  (the draft was sent, another chat is shown, no chat is left) closes its menu instead of leaving it on a removed element.
 *  Returns a function that places the kept menu at its button again (render calls it after its own scroll fix), or null. */
function keepFeedMenu(column, menu, same) {
  if (!menu) return null;
  // `false?.x` is no short cut (only null and undefined are): without the same chat there is no block to look in.
  const block = same && menu.spot ? spotBlock(column, menu.spot) : null, fresh = block?.querySelectorAll(FEED_MENU_BUTTONS)[menu.index];
  if (fresh && !fresh.disabled) return moveMenuAnchor(fresh);
  if (!menu.anchor.isConnected) closeMenuAt(menu.anchor);
  return null;
}
function fitMailText(areas) {
  if (!areas.length) return;
  // Measuring collapses the field for a moment; keep the feed where it was, or it jumps up.
  const feed = $('#chatFeed'), top = feed?.scrollTop;
  areas.forEach(area => { area.style.height = 'auto'; area.style.height = `${area.scrollHeight}px`; });
  if (feed && feed.scrollTop !== top) feed.scrollTop = top;
}
/** `find`: what is new in the column by selector (render). Rows that stayed have their values and the focus still. */
let fittedWidth = 0; // the width the letters of the drafts were last fitted to
function restore(root, state, find) {
  for (const { id, kind, index, left } of state.sideways || []) {
    const el = sidewaysIn(root, id, kind)[index];
    if (el) { el.scrollLeft = left; scrolledSideways.add(el); }
  }
  find('[data-keep]').forEach(element => {
    if (state.values.has(element.dataset.keep)) {
      element.value = state.values.get(element.dataset.keep);
      if (element.dataset.df) noteMailEdit(element); // the draft may have a new text of its own under it
    } else if (element.dataset.df) showMailEdit(element);
    if (element.dataset.keep === state.focus) {
      element.focus({ preventScroll: true });
      try { element.setSelectionRange(state.start, state.end); } catch {}
    }
  });
  find('[data-pay="number"]').forEach(updatePayScheme);
  const same = fittedWidth === root.clientWidth, areas = same ? find('textarea.chat-mailtext') : [...root.querySelectorAll('textarea.chat-mailtext')];
  fittedWidth = root.clientWidth;
  fitMailText(areas);
  if (areas.length) requestAnimationFrame(() => fitMailText(areas));
}
// While the user reads further up, the message at the top edge of the feed keeps its place when something above it
// changes size later: a picture that finishes loading (loading="lazy", 0 px until then), an older page, a card that
// measures itself. The browser's own scroll anchoring is off for the feed (overflow-anchor: none; WebKit has none),
// so the chat holds the reading spot itself: on the user's scroll, before a rebuild, and when the column grows.
let reading = null; // { key, id, offset }: the message at the top edge and its distance from the feed's visible top
const messageEl = (column, id) => column.querySelector(`[data-message-id="${CSS.escape(id)}"]`);
const visibleTop = feed => feed.getBoundingClientRect().top + (parseFloat(getComputedStyle(feed).scrollPaddingTop) || 0); // below the floating header
function noteReading(feed, column, key) {
  const items = column.querySelectorAll('[data-message-id]'), top = visibleTop(feed);
  reading = null;
  if (!items.length) return;
  // The first message that starts at or below the top edge (document order = top to bottom): whatever grows above it,
  // also inside the message cut by the edge, moves it. A message taller than the screen is the last one left.
  let low = 0, high = items.length - 1;
  while (low < high) { const mid = (low + high) >> 1; if (items[mid].getBoundingClientRect().top >= top) high = mid; else low = mid + 1; }
  const id = items[low].dataset.messageId, el = messageEl(column, id);
  reading = { key, id, offset: el.getBoundingClientRect().top - top };
}
/** Puts the noted message back at its distance from the top edge; false when there is none for this chat. */
function keepReading(feed, column, key) {
  const el = reading?.key === key && messageEl(column, reading.id);
  if (!el) return false;
  const delta = el.getBoundingClientRect().top - visibleTop(feed) - reading.offset;
  if (Math.abs(delta) >= 1) { layoutChanged(); feed.scrollTop += delta; }
  return true;
}
/** A tap on a card (another unit, "Mehr anzeigen", a tab, "Details") never moves the card away from under the pointer. The
 *  card redraws or grows, and two things used to move the chat then: it was pinned to its end, and WebKit clamps the
 *  scroll while the old content is out, so the chat slid up by the height of the card and stayed there.
 *  The tapped message keeps its top edge: at once after the click, and while it still changes its size (an animation,
 *  a late picture). A card that grew over the end of the chat leaves the reader there; the next message takes them down
 *  again (`following`). What gets smaller, or comes in below, at the end of the chat follows the end as before. */
const TAP_MS = 700;
let tapped = null; // { key, id, offset, top, height, total, at } of the tap
let following = ''; // the chat whose next message goes back to the end
const freshTap = () => !!tapped && tapped.key === activeKey && Date.now() - tapped.at < TAP_MS;
/** From the top of a message to its end: its text and its card are two elements with the same id. */
function messageBox(column, id) {
  const parts = column.querySelectorAll(`[data-message-id="${CSS.escape(id)}"]`);
  if (!parts.length) return null;
  const top = parts[0].getBoundingClientRect().top;
  return { top, height: Math.max(...[...parts].map(part => part.getBoundingClientRect().bottom)) - top };
}
function noteTap(event) {
  const feed = $('#chatFeed'), id = event.target.closest?.('#chatColumn [data-message-id]')?.dataset.messageId;
  const box = id && activeKey && messageBox($('#chatColumn'), id);
  tapped = null;
  if (!box) return;
  tapped = { key: activeKey, id, offset: box.top - visibleTop(feed), top: feed.scrollTop, height: box.height, total: feed.scrollHeight, at: Date.now() };
  if (seen.get(activeKey) === false) reading = { key: activeKey, id: tapped.id, offset: tapped.offset }; // the spot to hold from now on
}
/** True when the tap decides where the chat stands now. */
function holdTap() {
  if (!freshTap()) return false;
  const feed = $('#chatFeed'), column = $('#chatColumn'), box = messageBox(column, tapped.id);
  if (!box) return false;
  if (feed.scrollHeight === tapped.total) { // the same size as before: exactly where it was
    if (Math.abs(feed.scrollTop - tapped.top) >= 1) { layoutChanged(); feed.scrollTop = tapped.top; }
    return true;
  }
  if (seen.get(activeKey) === false) return keepReading(feed, column, activeKey);
  if (box.height <= tapped.height + 1) return false;
  reading = { key: activeKey, id: tapped.id, offset: tapped.offset };
  keepReading(feed, column, activeKey);
  if (feed.scrollHeight - feed.scrollTop - feed.clientHeight >= NEAR_BOTTOM) { seen.set(activeKey, false); following = activeKey; } else reading = null;
  return true;
}
/** What a tap unfolds at the foot of its card (a longer page of the calendar) must not open behind the input bar. At the end of the chat the chat
 *  goes along with it, further up it moves only by what would be out of sight. */
const FOOT_MS = 600;
let foot = null; // { el, until } of what unfolds now
function followFoot(el) {
  if (!el || !tapped || tapped.key !== activeKey || el.closest('[data-message-id]')?.dataset.messageId !== tapped.id) return;
  tapped = null; foot = { el, until: Date.now() + FOOT_MS };
}
function showFoot(feed) {
  if (!foot?.el.isConnected || Date.now() > foot.until) return;
  const box = foot.el.getBoundingClientRect(); // a card taller than the chat keeps its head in sight
  const hidden = Math.min(box.top - visibleTop(feed) - 8, box.bottom + 12 - (feed.getBoundingClientRect().bottom - parseFloat(getComputedStyle(feed).paddingBottom)));
  if (hidden < 1) return;
  layoutChanged(); feed.scrollTop += hidden; noteReading(feed, $('#chatColumn'), activeKey);
}
/** A click lands on the nearest element shared by its press and its release. A render between the two (an Orbi
 *  streaming, any store update) that builds the pressed card anew would take the button away and the release would click
 *  nothing. While the primary button is held inside the column, renders wait; the one render they add up to runs once the
 *  click has had its turn. A render the click itself asks for (a card that closes, a pay choice) runs at once and takes the
 *  waiting one with it. */
let pressHeld = false, heldRender = null, pressTimer = 0;
const PRESS_HOLD_MS = 3000; // a release the page never hears of (a context menu, a lost window) must not freeze the chat
/** Several waiting renders become one: any of them that asked to scroll or keep a spot still does. */
function mergeRender(a, b) {
  const out = { ...a };
  for (const [name, value] of Object.entries(b || {})) if (value || !(name in out)) out[name] = value;
  return out;
}
function releasePress() {
  if (!pressHeld) return;
  pressHeld = false; clearTimeout(pressTimer);
  // pointerup comes before mouseup and click in the same task: the waiting render runs in a later task, after the click.
  setTimeout(() => { if (!pressHeld && heldRender) render(); }, 0);
}
/** The column can still move under a pointer that stays put: it sticks to the bottom while an Orbi writes below a card,
 *  and WebKit clamps the scroll for a moment when content shrinks. The release then lands next to the pressed control and
 *  the click goes to an element around both. With the pointer where it was pressed, that click belongs to the control. A
 *  pointer the user moved away is their own way of taking the press back and clicks nothing, as anywhere else. */
const PRESS_CONTROLS = 'button, a[href], summary, label, [role="button"], [role="checkbox"], [role="radio"], [role="switch"], [role="tab"], [role="option"], [role="menuitem"], input[type="checkbox"], input[type="radio"]';
const PRESS_SLOP = 4; // px the pointer may wander and still be the same press
let pressAt = null; // { x, y, control } of the press in the column
document.addEventListener('pointerdown', event => {
  pressAt = null;
  if (event.button !== 0 || !event.target?.closest?.('#chatColumn')) return;
  pressHeld = true; clearTimeout(pressTimer); pressTimer = setTimeout(releasePress, PRESS_HOLD_MS);
  const control = event.target.closest(PRESS_CONTROLS);
  if (control?.closest('#chatColumn')) pressAt = { x: event.clientX, y: event.clientY, control };
}, { capture: true, passive: true });
document.addEventListener('click', event => {
  const press = pressAt; pressAt = null;
  if (!press || !event.isTrusted || event.button !== 0) return;
  const { control } = press, target = event.target;
  if (!control.isConnected || control.contains(target) || !target?.contains?.(control)) return; // landed on it, or elsewhere entirely
  if (Math.hypot(event.clientX - press.x, event.clientY - press.y) > PRESS_SLOP) return;
  if (control.disabled || control.getAttribute('aria-disabled') === 'true') return;
  event.preventDefault(); event.stopImmediatePropagation();
  control.click();
}, true);
window.addEventListener('pointercancel', () => { pressAt = null; }, { capture: true, passive: true });
for (const type of ['pointerup', 'pointercancel', 'dragend']) window.addEventListener(type, releasePress, { capture: true, passive: true });
window.addEventListener('blur', event => { if (event.target === window) releasePress(); }); // the window, not a field losing focus
document.addEventListener('visibilitychange', releasePress);

/** A chat that stays open for days keeps its last page: every message in it costs time with each change. What goes is
 *  further up, "Load older messages" brings it back. Only at the end of the chat, and never what is in use there. */
const SHOWN_MAX = PAGE + 100;
const quoted = new Map(); // chat key and message id -> a message that went while an answer below still quotes it
let jumping = false; // on the way to an older message (focusMessage)
function trimChat(key, column) {
  const map = mapFor(key);
  if (!loaded.has(key) || !map || map.size <= SHOWN_MAX || loadingOlder || jumping || unreadPill?.gliding || freshTap()) return;
  const marked = getSelection();
  if (!marked.isCollapsed && marked.containsNode(column, true)) return;
  const inUse = [...[...column.querySelectorAll('[data-keep]')].filter(isTyped), ...column.querySelectorAll('.chat-player.playing')];
  const cut = Math.min([...map.keys()].filter(Number.isFinite).sort((a, b) => b - a)[PAGE - 1], ...inUse.map(el => Number(el.closest('[data-message-id]')?.dataset.messageId) || Infinity));
  const gone = new Map([...map].filter(([id]) => id < cut));
  if (!gone.size) return;
  for (const id of gone.keys()) map.delete(id);
  for (const { replyTo } of map.values()) if (gone.has(Number(replyTo))) quoted.set(`${key}:${replyTo}`, gone.get(Number(replyTo)));
  hasMore.set(key, true); olderErrors.delete(key);
}

/** The marks chat.css needs for the tight corners between boxes that follow each other: the entry begins or ends with one. */
const BOX = '.chat-bubble, .chat-player.audio', DOC = '.chat-doc, .chat-doc-line';
function markBoxes(entry) {
  const last = entry.lastElementChild, end = last?.matches('.chat-hover') ? last.previousElementSibling : last;
  entry.toggleAttribute('data-box-start', !!entry.firstElementChild?.matches(BOX));
  entry.toggleAttribute('data-box-end', !!end?.matches(BOX));
  entry.toggleAttribute('data-doc-start', !!entry.firstElementChild?.matches(DOC));
  entry.toggleAttribute('data-doc-end', !!end?.matches(DOC));
  for (const box of entry.children) box.toggleAttribute('data-box-last', box === end && box.matches(BOX));
}

function render(options = {}) {
  if (pressHeld) { heldRender = mergeRender(heldRender, options); return; }
  if (heldRender) { options = mergeRender(heldRender, options); heldRender = null; }
  const feed = $('#chatFeed'), column = $('#chatColumn'); if (!feed || !column) return;
  bindHandoffLines(column, { stop: id => { const asked = api(`delegations/${encodeURIComponent(id)}/stop`, 'POST', {}, true); void act(asked).catch(() => {}); return asked; } });
  const carried = stopGlide(true); // before anything is measured
  const cur = current(), previousHeight = feed.scrollHeight, previousTop = feed.scrollTop;
  // Following stops only when the user scrolls up themselves (see onScroll), never because the
  // feed happened to be off the bottom for a moment while it was rebuilt.
  // The scroll of a focus that just moved up is only reported with the next frame; a rebuild before that must not undo it.
  if (Date.now() - focusMovedAt < 100 && seen.has(activeKey) && previousHeight - previousTop - feed.clientHeight >= NEAR_BOTTOM) seen.set(activeKey, false);
  const stick = options.bottom || seen.get(activeKey) !== false;
  if (options.bottom) { tapped = null; following = ''; } // the way to the end beats the spot of a tap just before
  // Switching to another Orbi or group is a clean cut: nothing of the chat that was shown (typed card values, focus, a playing video,
  // a live line fading out, a card collapsing) is carried over to the new one.
  const same = !!cur && shownKey === cur.key;
  // A new message of a chat that shows its end: the older ones glide up to make room.
  const follows = same && stick && !options.preserveOlder && !options.atTop && !unreadPill?.gliding && previousHeight - previousTop - feed.clientHeight < NEAR_BOTTOM;
  const glides = follows && !!options.smooth;
  // The live line that comes or goes moves the chat as much as a message does.
  const lineBefore = !!column.querySelector('.chat-live[data-live]');
  // How far the chat moves is read off its last message: the scroll alone would not say it when old messages go at the top.
  const last = same && (follows || carried) ? [...column.querySelectorAll('[data-message-id]')].at(-1) : null;
  const lastTop = () => (last?.isConnected ? last : last && column.querySelector(`[data-message-id="${CSS.escape(last.dataset.messageId)}"]`))?.getBoundingClientRect().top;
  const was = lastTop();
  if (!same) lostSpot = null; // a card answered in the chat that was shown: its focus spot does not carry over
  // `atTop`: "Load older messages" pressed with the keyboard, the view stays at the top with the focused button (no reading
  // spot further down pulls it away, neither here nor when the column grows later).
  const holdSpot = same && (!stick || options.preserveOlder) && !options.bottom && !options.atTop;
  if (holdSpot) noteReading(feed, column, cur.key); // the spot in the feed that is shown now, before it is rebuilt
  stopThumbnails?.();
  stopThumbnails = null;
  const kept = same ? snapshot(column) : { values: new Map() };
  const menuSpot = feedMenuSpot(column); // a menu open on a button in the feed (see keepFeedMenu)
  // A card that was just answered, allowed, sent or saved shrinks to its short form smoothly, and its tick pops.
  const openCards = new Map();
  if (same) for (const el of column.querySelectorAll(CARDS)) { const state = stateOf(el); if (state !== 'done') openCards.set(el.dataset.messageId, { state, height: el.offsetHeight, content: reducedMotion() ? null : contentGhost(el) }); }
  const leaving = same && loaded.has(cur.key) && !reducedMotion() ? [...column.querySelectorAll('.chat-live[data-live]')].filter(el => !(el.dataset.bots?.split(' ') || [el.dataset.live]).some(id => answered.has(id))).map(el => ({ id: el.dataset.live, ghost: ghostOf(ghost(el, column)) })) : []; // not where the answer now stands // the live line fades out instead of vanishing
  liveSwap = leaving.length > 0;
  if (!same) closeMessageMenu(); // in the same chat the menu of a message stays through a redraw, see below
  unreadPill?.chat(cur?.key || '');
  if (!cur) { drawRows(column, [noChats() ? emptyHtml() : `<div class="chat-loading" role="status">${loadingRing(14)}${loadingChatsText()}</div>`], true); keepFeedMenu(column, menuSpot, false); activeKey = shownKey = ''; delete column.dataset.chatKey; cartPill?.sync(); renderHeader(); renderComposer(); mountAll(column); return; }
  if (activeKey !== cur.key) activeKey = cur.key;
  shownKey = cur.key;
  column.dataset.chatKey = cur.key; // the chat of the cards in it (blocks.js chatOf)
  if (stick && !options.atTop && !options.preserveOlder) trimChat(cur.key, column);
  const list = listFor(cur.key), failed = failedHtml(cur) + sendingHtml(cur);
  let parts;
  if (loadErrors.has(cur.key)) parts = [loadErrorHtml(loadErrors.get(cur.key)), failed];
  else if (!loaded.has(cur.key)) parts = [`<div class="chat-loading" role="status">${loadingRing(14)}${t('Wird geladen …', 'Loading …')}</div>`, failed];
  else if (!list.length && !failed) parts = [helloHtml(cur)];
  else { const liveLine = liveHtml(cur); parts = [hasMore.get(cur.key) ? `<button type="button" class="chat-load-more" data-load-more>${olderErrors.has(cur.key) ? t('Nicht geladen · Erneut versuchen', 'Not loaded · Try again') : t('Ältere Nachrichten laden', 'Load older messages')}</button>` : '', ...blocksFor(list, cur), failed, liveLine, failed ? '' : firstStepsHtml(cur, list, liveLine)]; }
  retryPictures();
  const { added, removed } = drawRows(column, parts.filter(Boolean), !same);
  // A menu goes with its message, and one opened on a button of its row goes with that button.
  if (messageMenu && (!messageById(messageMenu.message) || messageMenu.button && !messageMenu.button.isConnected)) closeMessageMenu();
  const find = (selector, nodes = added) => nodes.flatMap(node => [...(node.matches(selector) ? [node] : []), ...node.querySelectorAll(selector)]);
  // A playing video keeps playing, a drawn thumbnail stays, also when their row was built anew.
  const players = new Map(find('[data-player]', removed).map(el => [el.dataset.player, el]));
  // One that did not load is not kept: the new one asks for its file again.
  find('[data-player]').forEach(el => { const old = players.get(el.dataset.player); if (old && !old.querySelector('video, audio')?.error) { el.replaceWith(old); players.delete(el.dataset.player); } });
  loadSnippets(column); wirePlayers(column);
  if (column.querySelector('.fp-thumb')) {
    const savedThumbs = new Map(find('.fp-thumb[data-ready]', removed).map(el => [el.dataset.thumbnail, el]));
    for (const el of find('.fp-thumb')) {
      const old = savedThumbs.get(el.dataset.thumbnail);
      if (old) { el.replaceWith(old); savedThumbs.delete(el.dataset.thumbnail); }
    }
    stopThumbnails = observeFileThumbnails(column, list.flatMap(message => message.attachments || []), { native: hasNative() ? { invoke: nativeInvoke } : null });
  }
  find('.chat-entry').forEach(markBoxes);
  // Only messages of one answer join; a card between them or at the end stands on its own.
  for (const block of column.children) {
    const joined = block.hasAttribute('data-same-request') && !!block.firstElementChild?.matches('.chat-entry[data-box-start]')
      && !!block.previousElementSibling?.lastElementChild?.matches('.chat-entry[data-box-end]');
    block.toggleAttribute('data-joined', joined);
    block.toggleAttribute('data-goes-on', false);
    if (joined) block.previousElementSibling.toggleAttribute('data-goes-on', true);
  }
  find('[data-entry-age]').forEach(el => { el.style.animationDelay = `-${el.dataset.entryAge}ms`; });
  find('[data-new-age]').forEach(el => { el.style.setProperty('--age', `${el.dataset.newAge}ms`); });
  for (const el of find('.chat-details:not([data-bc])')) { // the batch card keeps its own, per item
    const open = detailsOpen.get(detailsKey(el));
    if (open !== undefined) el.open = open;
  }
  loadCart(cur); cartPill?.sync();
  for (const node of added) hydrateBlocks(node, id => messageById(id)?.card); // block cards: data-c, data-l, data-r, data-w → custom properties (the CSP blocks style="")
  for (const [id, at] of animated) if (Date.now() - at >= ms(NEW_MS)) animated.delete(id);
  seen.set(cur.key, stick);
  // All of this before the first read below: each one afterwards made the browser lay out the whole chat once more.
  mountAll(column); renderHeader();
  if (!same && (loaded.has(cur.key) || loadErrors.has(cur.key)) && !reducedMotion()) fadeInChat(column); // the new chat fades in instead of snapping; one that still loads fades in when it is there (activate)
  const placeMenu = keepFeedMenu(column, menuSpot, same);
  restore(column, kept, find);
  let allowed = false; // a yes came back from the server: the Orbi in the head answers it
  if (!reducedMotion()) find(CARDS).forEach(el => {
    const id = el.dataset.messageId, before = openCards.get(id), state = stateOf(el);
    if (state === 'open') return;
    const changed = before && before.state !== state;
    if (changed) collapsing.set(id, { what: before.height, at: Date.now() });
    if (changed && state === 'done' && el.matches('.approval-card') && el.querySelector('.chat-result:not(.off) svg')) allowed = true;
    const c = collapsing.get(id), now = el.offsetHeight;
    if (!c) return;
    el.classList.add('is-settling');
    el.style.setProperty('--age', `${Date.now() - c.at}ms`);
    if (changed && before.content) { // what was asked fades out over what stands there now, never an empty card
      el.style.position = 'relative';
      el.append(before.content);
      const gone = before.content.animate({ opacity: [1, 0] }, { duration: ms(100), easing: curve('orbit-ease'), fill: 'forwards' });
      gone.finished.then(() => before.content.remove(), () => before.content.remove());
    }
    if (c.what < now + 4 || Date.now() - c.at >= ms(220)) return;
    const delay = -(Date.now() - c.at); // a re-render mid-collapse continues it
    el.style.overflow = 'hidden';
    const move = el.animate({ height: [`${c.what}px`, `${now}px`] }, { duration: ms(220), delay, easing: curve('orbit-ease-out') });
    el.querySelector(':scope > .approval-card__content:not(.card-ghost)')?.animate({ opacity: [0, 1] }, { duration: ms(220), delay, easing: curve('orbit-ease-out') });
    move.finished.then(() => { el.style.overflow = ''; }, () => { el.style.overflow = ''; });
  });
  for (const [id, c] of collapsing) if (Date.now() - c.at >= ms(SETTLE_MS)) collapsing.delete(id);
  for (const { id, ghost } of leaving) if (!column.querySelector(`.chat-live[data-live="${CSS.escape(id)}"]`)) ghostFadeOut(ghost, column); // "wartet" -> "works" swaps in place, no ghost
  renderComposer();
  if (allowed) liven($('#chatAvatarNew .orbi')?._orbi, 'yes', .2); // as the tick comes up
  // After every swap of old elements back into the feed (players, thumbnails) and after renderComposer, so the
  // message box it may fall back to is on or off as this render left it.
  placeFocus(column, kept.spot);
  announceNew(cur.key, list);
  // WebKit moves the feed while the column is rebuilt. Put it back in this same task, before
  // the next paint, or the chat flashes a screen higher for one frame. Once more in the next
  // frame for late layout (fonts, cards that measure themselves). A menu kept open on a feed button
  // follows its button each time, after the scroll is final (this frame callback runs after restore's).
  layoutChanged();
  makeRoom(feed); // the room of the field you sent from goes with the message, in the same way
  const place = late => {
    if (late && stick && seen.get(cur.key) === false) { keepReading(feed, column, cur.key); return; } // the user scrolled up since: theirs wins
    if (unreadPill?.gliding) { if (!options.bottom) return; unreadPill.stop(); }
    if (!options.bottom && !options.atTop && !options.preserveOlder && holdTap()) return;
    if (holdSpot && keepReading(feed, column, cur.key)) return;
    if (options.preserveOlder) feed.scrollTop = previousTop + feed.scrollHeight - previousHeight;
    else if (stick) feed.scrollTop = feed.scrollHeight;
    else feed.scrollTop = previousTop;
  };
  place();
  placeMenu?.();
  // `carried`: a redraw while the column still glided (the live line, a second message) carries on from there.
  const comes = glides || follows && lineBefore !== !!column.querySelector('.chat-live[data-live]'); // a new message or line: it holds for a frame
  const moves = comes || follows && !!carried;
  const travelled = from => (moves && !messageMenu ? (from - (lastTop() ?? from)) : 0);
  startGlide((same ? carried : 0) + travelled(was), comes);
  requestAnimationFrame(() => {
    if (activeKey !== cur.key) return;
    const late = stopGlide(true), before = lastTop();
    place(true); placeMenu?.();
    startGlide(late + travelled(before), comes); // late layout (fonts, a card that measures itself) is part of the same way
  });
}
/** Cards and lines are drawn anew when they change, so a live region around the chat would read them again.
 *  Instead one small status line says each new Orbi message once, after the message has settled. */
const announced = new Map();
function announceNew(key, list) {
  if (!loaded.has(key)) return;
  const known = announced.get(key);
  if (!known) { announced.set(key, new Map(list.map(message => [message.id, message.msgKind]))); return; }
  const fresh = [];
  for (let i = list.length - 1; i >= 0 && !known.has(list[i].id); i--) fresh.unshift(list[i]); // only the tail: older pages that load in at the top are not news
  // An interim that became the final answer keeps its place in the chat: it is news once more.
  const promoted = list.filter(message => known.get(message.id) === 'interim' && message.msgKind === 'final');
  for (const message of list) if (known.has(message.id)) known.set(message.id, message.msgKind);
  for (const message of [...promoted, ...fresh]) {
    known.set(message.id, message.msgKind);
    if (!fromOrbi(message)) continue;
    setTimeout(() => { // a message that is still being written is read when it is done
      const now = messageById(message.id) || message, text = plainText(now), live = $('#chatAnnounce');
      if (!text || !live) return;
      const name = now.role == null && now.sender ? botById(now.sender)?.name : '';
      live.textContent = '';
      requestAnimationFrame(() => { live.textContent = (name ? `${name}: ${text}` : text).slice(0, 400); });
    }, 700);
  }
}
let renderQueued = false;
function scheduleRender(options) {
  if (options) { requestAnimationFrame(() => render(options)); return; }
  if (renderQueued) return;
  renderQueued = true;
  requestAnimationFrame(() => { renderQueued = false; render(); });
}
onNewDay(() => scheduleRender()); // "Heute" and "Morgen" in the chat and its cards move on at midnight

const loadErrorHtml = message => `<div class="chat-hello" data-focus-key="load-error"><h2>${t('Der Chat konnte nicht geladen werden.', 'The chat could not be loaded.')}</h2><p>${esc(germanError(message, t('OrbitBot erreicht gerade nichts. Prüf kurz dein Netz.', 'OrbitBot cannot reach anything right now. Check your network.')))}</p><div class="chat-actions"><button type="button" class="btn" data-reload-chat>${t('Erneut versuchen', 'Try again')}</button></div></div>`;
/** The one entrance of a chat: a second one never runs against it. */
function fadeInChat(column) {
  column._chatEntrance?.cancel();
  column._chatEntrance = column.animate({ opacity: [0, 1] }, { duration: ms(140), easing: curve('orbit-ease-out') });
}
async function activate() {
  const cur = current(), seq = ++loadSequence;
  const column = $('#chatColumn');
  const switching = !!activeKey && activeKey !== cur?.key;
  column._chatEntrance?.cancel();
  const enter = () => { if (switching && !reducedMotion()) fadeInChat(column); };
  closePops(); closeMessageMenu(); hideMentions();
  if (!cur) { activeKey = ''; $('#chatInput').value = ''; resizeInput(); render({ bottom: true }); return; }
  loadChatMissions(cur.key);
  if (activeKey !== cur.key && !cartOf(cur.key)) cartAsked.delete(cur.key);
  if (activeKey !== cur.key) {
    activeKey = cur.key;
    $('#chatInput').value = drafts.get(cur.key) || '';
    resizeInput(); render({ bottom: true });
    if (cur.chat.unread && chatInView()) api(`${cur.type === 'group' ? 'groups' : 'bots'}/${cur.chat.id}/read`, 'POST', {}, true).catch(() => {});
  } else render();
  if (loaded.has(cur.key)) return; // render() faded it in
  const resyncs = resyncSequence;
  try {
    const list = await api(messagesPath(cur), 'GET', undefined, true);
    if (seq !== loadSequence || activeKey !== cur.key) return;
    const merged = new Map(list.map(message => [message.id, message]));
    mapFor(cur.key)?.forEach((message, id) => merged.set(id, message));
    messages.set(cur.key, merged); confirmSends(cur.key, list);
    loaded.add(cur.key); loadErrors.delete(cur.key); hasMore.set(cur.key, list.length === PAGE);
    seen.set(cur.key, true); render({ bottom: true });
    enter();
    watchConnectCards();
    // A resync came while the list was on its way: what was said before the live stream opened may be in neither.
    if (resyncs !== resyncSequence) resyncChat();
  } catch (error) {
    if (seq !== loadSequence || activeKey !== cur.key) return;
    // Kept apart from `loaded`, so the next render (any store update) still shows the error and its retry button.
    loadErrors.set(cur.key, error); render();
    enter();
  }
}
/** Every message of chat `cur` older than `before`, back to the message `id` or the chat's start. Throws when a read fails. */
async function pagesBackTo(cur, before, id) {
  const rows = [];
  let more = true;
  while (more && before > id) {
    const list = await api(`${messagesPath(cur)}?before=${before}&limit=${BACK_PAGE}`, 'GET', undefined, true);
    rows.push(...list); more = list.length === BACK_PAGE; before = oldestId(list);
  }
  return { rows, more };
}
async function loadOlder(tries = 3) {
  const cur = current(); if (!cur || loadingOlder || !hasMore.get(cur.key)) return;
  const first = listFor(cur.key)[0], map = mapFor(cur.key); if (!first) return;
  loadingOlder = true; olderErrors.delete(cur.key);
  $('#chatFeed')?.setAttribute('aria-busy', 'true');
  const more = $('#chatColumn [data-load-more]');
  // aria-disabled, not disabled: a disabled button drops the focus to the page (loadingOlder already blocks a second load).
  if (more) { redrawRow(more); more.setAttribute('aria-disabled', 'true'); more.innerHTML = `${loadingRing(12)}${t('Wird geladen …', 'Loading …')}`; }
  // Pressed with the keyboard, the view stays at the top with the button, so its focus ring stays in sight; a click or a
  // scroll keeps the messages that were on screen in place.
  const keyboard = !!more && more === document.activeElement && more.matches(':focus-visible');
  const done = () => { if (cur.key !== activeKey) return; if (keyboard) { seen.set(cur.key, false); reading = null; render({ atTop: true }); } else render({ preserveOlder: true }); };
  try {
    const list = await api(`${messagesPath(cur)}?before=${encodeURIComponent(first.id)}&limit=${PAGE}`, 'GET', undefined, true);
    if (map !== mapFor(cur.key)) return olderAgain(cur, tries);
    list.forEach(message => map.set(message.id, message));
    hasMore.set(cur.key, list.length === PAGE); done();
  } catch {
    if (map !== mapFor(cur.key)) return olderAgain(cur, tries);
    // One request per click: the button says so and waits for the next click, scrolling no longer retries.
    olderErrors.add(cur.key); done();
  } finally { loadingOlder = false; $('#chatFeed')?.removeAttribute('aria-busy'); }
}
/** A reload after a lost connection replaced the list while older messages were on their way: they are read once more for the new list. */
const olderAgain = (cur, tries) => { if (tries > 0 && activeKey === cur.key) setTimeout(() => { if (activeKey === cur.key) loadOlder(tries - 1); }, 0); };
function upsert(message, type, animate = false, shown = false) {
  const id = type === 'group' ? message.groupId : message.botId, key = keyOf(type, id), map = mapFor(key, key === activeKey);
  if (!map) return;
  const known = map.has(message.id); // a row sent again with a new handoff state does not play its entry again
  // The bubble of a slow send stands there already: the server's row takes its place without coming in again.
  const stands = !known && isUser(message, type) && (shown || (outbox.get(key) || []).some(item => isShownSend(item, message)));
  // A later change of a message older than what is loaded stays out: alone it would leave a hole that "load older" skips.
  if (!known && hasMore.get(key) && message.id < oldestId([...map.values()])) return;
  if (known && ['block', 'stack'].includes(message.card?.kind) && (map.get(message.id).card?.rev ?? 0) > (message.card.rev ?? 0)) return; // a late push of an older card version
  const arrival = animate && key === activeKey && !known && !isUser(message, type) && !isHidden(message);
  // The answer replaces the live line of its Orbi as it is drawn, not only when the run has ended.
  if (animate && message.msgKind === 'final' && !isUser(message, type) && (!known || map.get(message.id).msgKind === 'interim')) answered.add(type === 'group' ? message.sender : id);
  else if (animate && !known && isUser(message, type)) (type === 'group' ? groupById(id)?.members || [] : [id]).forEach(member => answered.delete(member));
  map.set(message.id, message); confirmSends(key, [message]);
  if (message.card?.kind === 'draft' && !['draft', 'error'].includes(message.card.status) && mailEdits.has(String(message.id))) setMailEdit(String(message.id), null); // sent or discarded
  if (animate && !known && !stands && key === activeKey) animated.set(`${key}:${message.id}`, Date.now());
  if (key === activeKey && loaded.has(key)) { render({ bottom: isUser(message, type) || (arrival && following === key), smooth: animate && !known }); if (arrival && message.msgKind !== 'stopped') unreadPill?.arrived(key, message.id, message.role === 'reply' ? message.handoff?.id ?? null : null); }
}
/** `kept`: the messages the server did not clear (the cards of open orders). */
function clearMessages(type, id, kept = []) {
  if (!type || !id) return;
  const key = keyOf(type, id);
  for (const message of messages.get(key)?.values() || []) { ccOpened.delete(String(message.id)); bccOpened.delete(String(message.id)); }
  for (const [id, edit] of [...mailEdits]) if (edit.chat === key) setMailEdit(id, null);
  for (const kept of [...detailsOpen.keys()]) if (kept.startsWith(`${key}:`)) detailsOpen.delete(kept);
  messages.set(key, new Map(kept.map(message => [message.id, message]))); loaded.add(key); hasMore.delete(key); loadErrors.delete(key); olderErrors.delete(key);
  reveal.queue = reveal.queue.filter(event => !(event.message && (type === 'group' ? event.message.groupId : event.message.botId) === id));
  for (const item of outbox.get(key) || []) forgetSend(item.body.clientId);
  outbox.delete(key);
  for (const file of attachments.get(key) || []) file.controller?.abort();
  attachments.delete(key); saveFiles(key, []); replies.delete(key); setDraft(key, '');
  if (key === activeKey) {
    ++loadSequence; // invalidate a still-pending first page, including its error path
    closeMessageMenu(); hideMentions(); hideChatError();
    $('#chatInput').value = ''; resizeInput(); render({ bottom: true });
  }
}
/** The element that shows message `id` in the feed: its own, a member's text in its routing line (opened for it), the
 *  question card it is part of, or the handoff line it is folded into. */
function rowOf(column, id, handoffId) {
  const own = column.querySelector(`[data-message-id="${id}"]`);
  if (own) return own;
  const member = column.querySelector(`[data-member-id="${id}"]`);
  if (member) {
    const toggle = member.closest('.hl-line')?.querySelector('[data-handoff-toggle]');
    if (toggle?.getAttribute('aria-expanded') === 'false') toggle.click(); // the line remembers it across renders
    return member;
  }
  return [...column.querySelectorAll('[data-question-group]')].find(el => el.dataset.questionGroup.split(',').includes(String(id)))
    || handoffLineOf(column, handoffId);
}
/** Loads chat `key` back to message `id`, so the history stays without a hole. False when a read failed. A reload
 *  after a lost connection may replace the list meanwhile: then the new list is loaded back the same way. */
async function loadBackTo(cur, id, tries = 3) {
  while (loadingOlder) await new Promise(resolve => setTimeout(resolve, 50));
  const map = mapFor(cur.key);
  if (activeKey !== cur.key || !map || map.has(id) || !hasMore.get(cur.key)) return true;
  loadingOlder = true; olderErrors.delete(cur.key);
  try {
    const { rows, more } = await pagesBackTo(cur, oldestId([...map.values()]), id);
    if (map === mapFor(cur.key)) {
      rows.forEach(message => map.set(message.id, message));
      hasMore.set(cur.key, more);
      if (activeKey === cur.key) render({ preserveOlder: true });
      return true;
    }
  } catch {
    if (map === mapFor(cur.key)) {
      olderErrors.add(cur.key); if (activeKey === cur.key) render({ preserveOlder: true }); // "Nicht geladen · Erneut versuchen"
      return false;
    }
  } finally { loadingOlder = false; }
  return tries > 0 && loadBackTo(cur, id, tries - 1);
}
/** Lights a message up for a moment. */
function flash(el) { el?.classList.add('flash'); setTimeout(() => el?.classList.remove('flash'), 1300); }
/** Jumps to a message of a chat (a search hit, a quote): loads back to it first. */
async function focusMessage(message) {
  if (!message) return;
  const type = message.groupId ? 'group' : 'bot', id = message.groupId || message.botId, key = keyOf(type, id);
  const pause = () => new Promise(resolve => setTimeout(resolve, 50));
  for (let attempt = 0; attempt < 40 && activeKey !== key; attempt++) await pause();
  // However slow the first page is: a message of a chat that is not loaded yet is not "gone". A failed read says so in the chat.
  while (activeKey === key && !loaded.has(key) && !loadErrors.has(key)) await pause();
  if (activeKey !== key || !loaded.has(key)) return;
  jumping = true;
  if (!await loadBackTo(current(), message.id)) { jumping = false; return; }
  requestAnimationFrame(() => {
    jumping = false;
    if (activeKey !== key) return;
    const known = mapFor(key)?.get(message.id);
    const entry = rowOf($('#chatColumn'), message.id, known?.handoff?.id ?? message.handoff?.id);
    // Nothing to jump to: the feed keeps following its end.
    if (!entry) return toast(known ? t('Die Nachricht ist im Chat nicht zu sehen.', 'That message is not visible in the chat.') : t('Die Nachricht ist nicht mehr da.', 'That message is gone.'), true);
    seen.set(activeKey, false); reading = null; tapped = null; // jumping to a found message must not snap back down (nor back to the old spot)
    entry.scrollIntoView({ block: 'center', behavior: reducedMotion() ? 'auto' : 'smooth' });
    flash(entry.querySelector('.chat-bubble') || entry);
  });
}


/** The server takes this many characters in one message (main.rs MAX_MESSAGE), counted without the space around them. */
const MAX_MESSAGE = 100_000;
const tooLong = text => text.length > MAX_MESSAGE && [...text.trim()].length > MAX_MESSAGE;
/** A pasted text that does not fit into one message goes along whole, as a text file. */
function pasteLong(event) {
  const input = $('#chatInput'), text = event.clipboardData?.getData('text/plain') || '';
  if (!text || !tooLong(input.value.slice(0, input.selectionStart) + text + input.value.slice(input.selectionEnd))) return;
  event.preventDefault();
  addFiles([new File([text], t('Eingefügter Text.txt', 'Pasted text.txt'), { type: 'text/plain' })]);
}
async function addFiles(fileList, cur = current()) {
  // Copy first: the input's FileList is cleared right after this call starts. `cur` is the chat the files were given to.
  const files = [...(fileList || [])]; if (!cur || !files.length) return;
  const owner = uploadOwner(cur);
  if (!owner) return toast(t('In dieser Gruppe ist kein Orbi, der Dateien annehmen kann.', 'There is no Orbi in this group that can accept files.'), true);
  const list = attachments.get(cur.key) || [];
  if (list.length + files.length > MAX_FILES) return toast(t(`Höchstens ${MAX_FILES} Dateien pro Nachricht.`, `At most ${MAX_FILES} files per message.`), true);
  attachments.set(cur.key, list);
  // All of them stand in the list at once: files added while the first one uploads count against the limit.
  const waiting = files.map(file => ({ file, item: { localId: crypto.randomUUID(), name: uploadName(file.name), mediaType: file.type || 'application/octet-stream', size: file.size, uploading: true } }));
  list.push(...waiting.map(({ item }) => item));
  for (const { file, item } of waiting) {
    if (attachments.get(cur.key) !== list) return;
    if (!list.includes(item)) continue; // removed before its turn
    if (/^(image|video)\//.test(file.type) && file.size <= MAX_FILE) previews.set(item.localId, URL.createObjectURL(file)); // the HeroUI thumbnail
    const refused = file.size > MAX_FILE ? t('Die Datei ist größer als 25 MB.', 'The file is larger than 25 MB.') : !file.size ? t('Die Datei ist leer.', 'The file is empty.') : '';
    if (refused) { item.uploading = false; item.error = refused; renderAttachments(); renderComposer(); continue; }
    const controller = new AbortController(); item.controller = controller; renderAttachments(); renderComposer();
    try {
      const { response, result } = await uploadFile(`/api/bots/${owner}/attachments?name=${encodeURIComponent(item.name)}`, file, item.mediaType, {
        signal: controller.signal, onLate: late => api(`attachments/${late.id}`, 'DELETE', undefined, true).catch(() => {}),
      });
      if (!response.ok || !result.id) throw failure(response, result);
      Object.assign(item, result, { uploading: false }); delete item.controller;
    } catch (error) {
      item.uploading = false; item.error = error.name === 'AbortError' ? t('Hochladen abgebrochen', 'Upload cancelled') : germanError(error, t('Hochladen hat nicht geklappt.', 'Uploading did not work.'));
    }
    syncEdit(cur.key); renderAttachments(); renderComposer();
  }
}
/** A file deleted elsewhere (the library, another window) cannot be sent any more: its chip says so. */
function attachmentGone(id) {
  for (const [key, list] of attachments) {
    const item = list.find(file => file.id === id);
    if (!item) continue;
    item.error = t('Die Datei gibt es nicht mehr.', 'The file no longer exists.');
    syncEdit(key);
    if (key === activeKey) { renderAttachments(); renderComposer(); }
  }
}
/** The same owner rule as addFiles: a direct chat's Orbi, or the first member of a group. */
function uploadOwner(cur) { return cur.type === 'bot' ? cur.chat.id : liveMembers(groupById(cur.chat.id) || cur.chat)[0]; }
/**
 * A folder is one chip in the composer. It goes file by file (a few at a time) to `bots/:id/folders`, so each request
 * stays small; the server moves it into the Orbi's folder at the end (ADR 27). Removing the chip stops it and cleans up.
 */
async function addFolder(folder, cur = current()) {
  if (!cur || !folder) return;
  const owner = uploadOwner(cur);
  if (!owner) return toast(t('In dieser Gruppe ist kein Orbi, der Dateien annehmen kann.', 'There is no Orbi in this group that can accept files.'), true);
  const list = attachments.get(cur.key) || [];
  if (list.length + 1 > MAX_FILES) return toast(t(`Höchstens ${MAX_FILES} Dateien pro Nachricht.`, `At most ${MAX_FILES} files per message.`), true);
  const checked = prepareFolder(folder);
  if (checked.error) return toast(checked.error, true);
  const left = checked.skipped + checked.tooBig;
  if (left) toast(t(`${left} ${left === 1 ? 'Eintrag wurde' : 'Einträge wurden'} nicht mitgeschickt (Dateien oder ganze Ordner: versteckt, ein Build-Ordner, nicht lesbar oder über 25 MB).`, `${left} ${left === 1 ? 'item was' : 'items were'} not sent (files or whole folders: hidden, a build folder, not readable or over 25 MB).`), true);
  attachments.set(cur.key, list);
  const controller = new AbortController(), { signal } = controller;
  const item = { localId: crypto.randomUUID(), name: folder.name, mediaType: FOLDER_TYPE, size: checked.size, files: checked.entries.length, uploading: true, controller, owner };
  list.push(item); renderAttachments(); renderComposer();
  // Opening the upload is not cancelled in flight: the server would have it open without the page knowing its id.
  const call = async (path, method, body, cancellable = true) => {
    const response = await fetch(`/api/bots/${owner}/${path}`, { method, headers: body ? { 'content-type': 'application/octet-stream' } : {}, body, signal: cancellable ? signal : undefined });
    const result = await response.json().catch(() => ({}));
    if (!response.ok) throw failure(response, result);
    return result;
  };
  try {
    item.uploadId = (await call(`folders?name=${encodeURIComponent(folder.name)}`, 'POST', undefined, false)).uploadId;
    openUploads.add(item);
    if (signal.aborted) throw new DOMException('Aborted', 'AbortError'); // the chip was removed while the upload was opening
    const queue = [...checked.entries];
    let sent = 0;
    const worker = async () => {
      for (let next = queue.shift(); next; next = queue.shift()) {
        await call(`folders/${item.uploadId}/files?path=${encodeURIComponent(next.path)}`, 'PUT', next.file);
        const size = document.querySelector(`#chatAttachments [data-local-id="${item.localId}"] .chat-attachment__size`);
        sent += 1;
        if (size) size.textContent = t(`${sent} von ${item.files} ${item.files === 1 ? 'Datei' : 'Dateien'}`, `${sent} of ${item.files} ${item.files === 1 ? 'file' : 'files'}`); // in place: a new chip every file would restart the spinner
      }
    };
    await Promise.all(Array.from({ length: 4 }, worker));
    // Not cancelled in flight: the server moves the folder at once, and an abort would hide the finished attachment.
    const result = await call(`folders/${item.uploadId}/done`, 'POST', undefined, false);
    openUploads.delete(item);
    if (signal.aborted) { // the chip was removed meanwhile: the finished folder goes too
      api(`attachments/${result.id}`, 'DELETE', undefined, true).catch(() => {});
      return;
    }
    Object.assign(item, result, { uploading: false }); delete item.controller; delete item.uploadId;
  } catch (error) {
    controller.abort(); // the other workers stop with the first failure
    item.uploading = false; item.error = error.name === 'AbortError' ? t('Hochladen abgebrochen', 'Upload cancelled') : germanError(error, t('Hochladen hat nicht geklappt.', 'Uploading did not work.'));
    if (item.uploadId) fetch(`/api/bots/${owner}/folders/${item.uploadId}`, { method: 'DELETE' }).catch(() => {});
    openUploads.delete(item);
  }
  syncEdit(cur.key); renderAttachments(); renderComposer();
}
/** Folder uploads that are open on the server. A closed tab gives them back (they would hold a place for hours). */
const openUploads = new Set();
addEventListener('pagehide', () => {
  for (const item of openUploads) fetch(`/api/bots/${item.owner}/folders/${item.uploadId}`, { method: 'DELETE', keepalive: true }).catch(() => {});
});
/**
 * A drop on the feed or the composer: plain files and folders. The DataTransfer must be read at once (it is empty after the
 * first `await`), so readDroppedItems takes its entries synchronously here, before the folders are walked.
 */
async function handleDrop(dataTransfer, fallback) {
  const reading = readDroppedItems(dataTransfer), cur = current(); // the chat of the drop, not the one open after the walk
  try {
    const { files, folders } = await reading;
    if (files.length) await addFiles(files, cur);
    for (const folder of folders) await addFolder(folder, cur);
  } catch { if (fallback?.length) addFiles(fallback, cur); }
}
async function removeAttachment(localId) {
  const list = attachments.get(activeKey) || [], item = list.find(file => file.localId === localId); if (!item) return;
  const at = list.indexOf(item), focused = $('#chatAttachments').contains(document.activeElement);
  item.controller?.abort();
  if (item.uploadId && !item.id) fetch(`/api/bots/${item.owner}/folders/${item.uploadId}`, { method: 'DELETE' }).catch(() => {});
  // A send that got no answer may be in the chat all the same: its message still shows this file.
  const maybeSent = editingSend(activeKey)?.posted?.attachments?.includes(item.id);
  if (item.id && !maybeSent) api(`attachments/${item.id}`, 'DELETE', undefined, true).catch(() => {});
  list.splice(at, 1); // in place: files that are still uploading keep pushing into this same array
  syncEdit(activeKey);
  renderAttachments(); renderComposer();
  if (focused) (document.querySelectorAll('#chatAttachments .chat-attachment__remove')[Math.min(at, list.length - 1)] || $('#chatInput')).focus();
}
/** Shows a short message above the input bar (the only error slot of the composer); the next send clears it. */
function chatError(text) {
  const element = $('#chatError'); if (!element) return;
  element.textContent = text; element.hidden = false;
  clearTimeout(element._timer); element._timer = setTimeout(() => { if (unheard) dictationFailed(); else element.hidden = true; }, 6000);
}
function hideChatError() { const element = $('#chatError'); clearTimeout(element._timer); element.hidden = true; if (unheard) dictationFailed(); }
/** Runs an action quietly and shows a short German message if it fails. */
async function act(promise, text = t('Das hat nicht geklappt. Versuch es noch einmal.', 'That did not work. Try again.')) {
  try { return await promise; } catch (error) { toast(germanError(error, text), true); throw error; }
}
function sendBody(text, files, reply, clientId = crypto.randomUUID()) {
  return { clientId, text, ...(reply ? { replyTo: reply.id } : {}), ...(files.length ? { attachments: files.map(file => file.id) } : {}) };
}
/** Same request content as the server fingerprints it (trimmed text, reply target, attachments): only then may a key be reused. */
const sameContent = (a, b) => a.text.trim() === b.text.trim() && (a.replyTo ?? null) === (b.replyTo ?? null)
  && (a.attachments || []).join('\n') === (b.attachments || []).join('\n');
// Card answers carry a key too. Retrying the same click reuses it (no second answer); another choice gets a new one.
const answerKeys = new Map();
function answerKey(scope, body) {
  const content = JSON.stringify(body), known = answerKeys.get(scope);
  if (known?.content === content) return known.clientId;
  const clientId = crypto.randomUUID();
  answerKeys.set(scope, { content, clientId });
  return clientId;
}
function removeSend(key, item) {
  const remaining = outbox.get(key).filter(entry => entry !== item);
  if (remaining.length) outbox.set(key, remaining); else outbox.delete(key);
  forgetSend(item.body.clientId);
}
/** A send whose answer never came (the page was reloaded, the connection broke) is no longer unconfirmed once its message is
 *  there: it would stand in the chat twice. One that is on its way settles itself, one being edited stays the user's. */
function confirmSends(key, list) {
  if (!outbox.has(key)) return;
  const saved = new Set(list.map(message => message.clientId).filter(Boolean));
  for (const item of [...outbox.get(key)]) if (!item.sending && !item.editing && saved.has(item.body.clientId)) removeSend(key, item);
}
// Draft text is saved on input. Keep the edited reply and uploaded file references across reloads too.
function syncEdit(key) {
  const item = editingSend(key);
  saveFiles(key, item ? [] : attachments.get(key) || []); // an edited message keeps its own files (saveSend)
  if (!item) return;
  const files = (attachments.get(key) || []).filter(file => file.id && !file.error), reply = replies.get(key);
  if (!drafts.get(key) && !reply && !attachments.get(key)?.length) return removeSend(key, item);
  const previous = item.body.clientId, next = sendBody(drafts.get(key)?.trim() || '', files, reply);
  // Back to what was already sent (a reply removed and set again): the key of that send, never a second one.
  const base = item.posted || item.body;
  item.body = sameContent(base, next) ? { ...next, clientId: base.clientId } : next;
  item.files = files; item.reply = reply;
  if (saveSend(key, item) && item.body.clientId !== previous) forgetSend(previous);
}
async function deliver(cur, item) {
  const { key } = cur;
  item.sending = true; item.error = ''; item.posted = item.body;
  if (!saveSend(key, item)) toast(t('Die Nachricht bleibt nur in diesem Fenster gespeichert.', 'The message is only saved in this window.'), true);
  const pending = () => outbox.get(key)?.includes(item);
  item.shown = false; item.after = Math.max(0, ...(messages.get(key)?.keys() || []));
  const show = setTimeout(() => { if (!pending()) return; item.shown = true; if (key === activeKey) render({ bottom: true, smooth: true }); }, SEND_SHOWN_MS);
  let message;
  try {
    await flushEffort(key);
    await settleModel(current()?.key === key ? current() : cur);
    if (!pending()) return; // cleared while the setting was saved
    message = await api(messagesPath(cur), 'POST', item.body, true);
    if (!message?.id) throw new Error('Missing message');
  } catch (error) {
    clearTimeout(show);
    if (!pending()) return;
    item.sending = false;
    confirmSends(key, [...(messages.get(key)?.values() || [])]); // the live stream brought it, only the answer was lost
    if (!pending()) { if (key === activeKey) render(); return; }
    if (error.code === 'client_id_reused') {
      // The key belongs to other content on the server: this message was not saved. "Erneut senden" uses a new key.
      forgetSend(item.body.clientId);
      item.body = { ...item.body, clientId: crypto.randomUUID() }; item.posted = null;
    }
    const reason = error.code === 'group_empty' ? addMemberText : germanError(error);
    item.error = `${error.status ? t('Nicht gesendet', 'Not sent') : t('Versand nicht bestätigt', 'Delivery unconfirmed')}. ${reason}`;
    saveSend(key, item);
    if (key === activeKey) render({ bottom: true });
    return;
  }
  clearTimeout(show);
  if (!pending()) return;
  removeSend(key, item);
  upsert(message, cur.type, true, item.shown);
}
/** How long after "Anhalten" the state is read again. */
const STOP_CHECK_MS = 1500;
async function sendCurrent(event) {
  event?.preventDefault();
  const cur = current(); if (!cur || emptyGroup(cur)) return;
  const input = $('#chatInput'), text = input.value.trim(), files = attachments.get(cur.key) || [];
  if (files.some(file => file.uploading)) return toast(t('Dateien werden noch hochgeladen.', 'Files are still uploading.'), true);
  if (files.some(file => file.error || !file.id)) return toast(t('Entferne zuerst die Dateien, die nicht hochgeladen wurden.', 'First remove the files that failed to upload.'), true);
  if (!text && !files.length) {
    // Only the round button stops the Orbi; Enter on an empty field does nothing.
    // An event can get lost: once the run had time to end, ask how things stand.
    if (event?.submitter?.id === 'chatSend' && stoppable(cur)) {
      // A stopped run is no success: the sidebar must know before anything the server still sends for it.
      const stopping = failed => { for (const botId of cur.type === 'group' ? cur.chat.members : [cur.chat.id]) window.dispatchEvent(new CustomEvent('orbit:run-stopped', { detail: { botId, failed } })); };
      stopping(false);
      await act(api(`${cur.type === 'group' ? 'groups' : 'bots'}/${cur.chat.id}/stop`, 'POST', {}, true)).then(() => setTimeout(resync, STOP_CHECK_MS), () => stopping(true));
    }
    return;
  }
  if (tooLong(text)) return chatError(germanError({ code: 'text_too_long' })); // the text stays in the field
  const reply = replies.get(cur.key), edit = editingSend(cur.key);
  const fresh = sendBody(text, files, reply);
  // A changed text, reply target or file list is a new message: it needs a new key, or the server refuses it (409 client_id_reused).
  const base = edit && (edit.posted || edit.body);
  const body = base && sameContent(base, fresh) ? { ...fresh, clientId: base.clientId } : fresh;
  const item = { body, files, reply };
  outbox.set(cur.key, [...(outbox.get(cur.key) || []).filter(entry => entry !== edit), item]);
  sentRoom = { key: cur.key, item, height: $('#chatComposer').offsetHeight };
  const sent = deliver(cur, item); // store before clearing the composer, even if the page is reloaded mid-request
  if (edit && edit.body.clientId !== body.clientId) forgetSend(edit.body.clientId);
  $('#chatSend').disabled = true; hideChatError();
  input.value = ''; setDraft(cur.key, ''); replies.delete(cur.key); attachments.delete(cur.key); saveFiles(cur.key, []);
  resizeInput(); renderComposer(); input.focus();
  return sent;
}
function failedAction(button) {
  const cur = current(), id = button.closest('[data-failed]').dataset.failed;
  const item = outbox.get(cur?.key)?.find(entry => entry.body.clientId === id);
  if (!item || item.sending || item.editing) return;
  if (button.hasAttribute('data-discard-failed')) removeSend(cur.key, item);
  else if (emptyGroup(cur)) return;
  else if (button.hasAttribute('data-retry')) deliver(cur, item);
  else {
    const input = $('#chatInput');
    if (input.value || replies.has(cur.key) || attachments.get(cur.key)?.length) return chatError(t('Sende oder leere zuerst deinen aktuellen Entwurf.', 'Send or clear your current draft first.'));
    input.value = item.body.text; setDraft(cur.key, input.value);
    item.editing = true;
    if (item.reply) replies.set(cur.key, item.reply);
    attachments.set(cur.key, item.files.map(file => ({ ...file, localId: crypto.randomUUID() })));
    saveSend(cur.key, item); resizeInput(); input.focus();
  }
  render();
}

async function loadConnectedPlugins() {
  if (Date.now() - connectedPlugins.at < 60000) return;
  connectedPlugins.at = Date.now();
  try {
    const result = await api('plugins?connected=1&limit=50', 'GET', undefined, true);
    connectedPlugins.list = (result.plugins || []).map(plugin => ({ name: plugin.name, slug: plugin.slug, logoUrl: plugin.logoUrl }));
    renderMentions();
  } catch {}
}
function mentionState() {
  const cur = current(); if (!cur) return null;
  const input = $('#chatInput'), before = input.value.slice(0, input.selectionStart), match = /(^|\s)@([\p{L}\p{N}_-]*)$/u.exec(before);
  if (!match) return null;
  return { start: before.length - match[2].length - 1, query: match[2].toLowerCase() };
}
let pluginsFirst = false; // the list was asked for with "+" > Plugins
/** "+" > Erwähnen or Plugins: writes the "@" at the caret, and the list opens as if it was typed. */
function startMention(plugins) {
  const input = $('#chatInput'), before = input.value.slice(0, input.selectionStart), gap = before && !/\s$/.test(before) ? ' ' : '';
  if (plugins) connectedPlugins.at = 0; // one connected a moment ago is there too
  input.value = `${before}${gap}@${input.value.slice(input.selectionEnd)}`;
  const position = before.length + gap.length + 1;
  input.focus(); input.setSelectionRange(position, position);
  pluginsFirst = plugins; // only now: the focus itself draws the list, in WebKit still without the caret, which resets this
  setDraft(activeKey, input.value); resizeInput(); renderComposer(); renderMentions();
}
function hideMentions() { pluginsFirst = false; foldPanel($('#chatMentions'), false); $('#chatInput').removeAttribute('aria-activedescendant'); }
/** The row Enter takes: marked, in sight, and named to a screen reader (the focus itself stays in the message box). */
function markMention(row) {
  for (const other of $('#chatMentions').querySelectorAll('[data-mention]')) { other.classList.toggle('on', other === row); other.setAttribute('aria-selected', String(other === row)); }
  if (row) { $('#chatInput').setAttribute('aria-activedescendant', row.id); row.scrollIntoView({ block: 'nearest' }); }
  else $('#chatInput').removeAttribute('aria-activedescendant');
}
function renderMentions() {
  const at = mentionState(), box = $('#chatMentions'); if (!at) { hideMentions(); return; }
  const cur = current();
  loadConnectedPlugins();
  const pool = cur.type === 'group' ? cur.chat.members.map(botById) : store.get().bots.filter(bot => bot.id !== cur.chat.id);
  const bots = pool.filter(bot => bot?.name.toLowerCase().includes(at.query)).slice(0, 12);
  const plugins = connectedPlugins.list.filter(plugin => plugin.name.toLowerCase().includes(at.query)).slice(0, 6);
  const logo = plugin => brandLogo(plugin.slug, 16) || (plugin.logoUrl && /^https:\/\//i.test(plugin.logoUrl) ? `<img src="${esc(plugin.logoUrl)}" alt="" referrerpolicy="no-referrer">` : svg('plug', 16));
  const orbis = bots.length ? `<small role="presentation">Orbis</small>${bots.map(bot => `<button type="button" role="option" data-mention="${esc(bot.name)}">${orbOf(bot, 18)}<span>${esc(bot.name)}</span></button>`).join('')}` : '';
  const apps = plugins.length ? `<small role="presentation">Plugins</small>${plugins.map(plugin => `<button type="button" role="option" data-mention="${esc(plugin.name)}">${logo(plugin)}<span>${esc(plugin.name)}</span></button>`).join('')}` : pluginsFirst && !at.query ? `<small role="presentation">Plugins</small><span>${t('Noch kein Plugin verbunden.', 'No plugin connected yet.')}</span>` : '';
  box.innerHTML = (pluginsFirst ? apps + orbis : orbis + apps) || `<span>${t('Kein Orbi gefunden.', 'No Orbi found.')}</span>`;
  box.querySelectorAll('[data-mention]').forEach((row, index) => { row.id = `chatMention${index}`; });
  foldPanel(box, true);
  markMention(box.querySelector('[data-mention]'));
  mountAll(box);
  box.querySelectorAll('[data-mention]').forEach(button => { button.onmousedown = event => { event.preventDefault(); chooseMention(button.dataset.mention); }; });
}
function chooseMention(name) {
  const at = mentionState(), input = $('#chatInput'); if (!at) return;
  input.value = `${input.value.slice(0, at.start)}@${name} ${input.value.slice(input.selectionStart)}`;
  const position = at.start + name.length + 2; input.focus(); input.setSelectionRange(position, position);
  setDraft(activeKey, input.value); hideMentions(); renderMarked(); renderComposer();
}
function inputKeydown(event) {
  const box = $('#chatMentions');
  if (!box.hidden && !box.dataset.exiting && box.querySelector('[data-mention]')) {
    const buttons = [...box.querySelectorAll('[data-mention]')], active = box.querySelector('.on') || buttons[0], index = buttons.indexOf(active);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      markMention(buttons[(index + (event.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length]); return;
    }
    if ((event.key === 'Enter' || event.key === 'Tab') && !composing(event)) { event.preventDefault(); chooseMention(active.dataset.mention); return; }
    if (event.key === 'Escape') { event.preventDefault(); hideMentions(); return; }
  }
  if (event.key === 'Enter' && !event.shiftKey && !composing(event)) { event.preventDefault(); $('#chatForm').requestSubmit(); }
}

/** Dictation: the input bar turns into a voice bubble (live level, time, discard, done), then a
 *  ring while the server transcribes, then the text fades into the input. */
let dictation = null; // { stream, rec, chunks, ctx, analyser, frame, start, tick, verwerfen }
let unheard = null; // { blob, key, reason }: a recording that could not be turned into text, kept until it could or is thrown away
let micStarting = false; // the microphone is being asked for: a second press must not start a second recording
function dictationMode(mode) {
  const bar = $('#chatForm');
  bar.classList.toggle('dictation', !!mode);
  bar.classList.toggle('dictation-working', mode === 'working');
  // What is only faded out must not take the keyboard either (Enter in the hidden input would send).
  for (const part of $('#chatRow').children) part.inert = (part.id === 'chatDictation') !== !!mode;
  if (mode === 'aufnahme') bar.querySelector('[data-dictation-ok]').focus({ preventScroll: true });
  const status = bar.querySelector('.chat-dictation-status'), discard = bar.querySelector('[data-dictation-discard]');
  discard.title = mode === 'working' ? t('Umwandeln abbrechen', 'Cancel converting') : t('Diktat verwerfen', 'Discard dictation');
  discard.setAttribute('aria-label', discard.title);
  if (mode === 'working') status.innerHTML = `${loadingRing(14)}<span>${t('Wird umgewandelt …', 'Converting …')}</span>`;
  else if (mode === 'aufnahme') status.innerHTML = '<span class="chat-dictation-dot"></span><span class="chat-dictation-time">0:00</span>';
}
/** What was spoken is not lost with a failed request: the line stays, with a second try, until it works or is thrown away. */
function dictationFailed() {
  const element = $('#chatError');
  clearTimeout(element._timer);
  element.innerHTML = `<span>${esc(unheard.reason)} ${t('Deine Aufnahme ist noch da.', 'Your recording is still here.')}</span> <button type="button" class="btn small" data-dictation-again>${t('Erneut versuchen', 'Try again')}</button>${unheard.settings ? `<button type="button" class="btn small" data-dictation-settings>${t('Einstellungen', 'Settings')}</button>` : ''}<button type="button" class="btn small quiet" data-dictation-drop>${t('Verwerfen', 'Discard')}</button>`;
  element.hidden = false;
}
function dictationUnready(problem) {
  const element = $('#chatError');
  clearTimeout(element._timer);
  element.innerHTML = `<span>${esc(problem)}</span> <button type="button" class="btn small" data-dictation-settings>${t('Einstellungen', 'Settings')}</button>`;
  element.hidden = false;
}
function dropUnheard() { if (!unheard) return; unheard = null; hideChatError(); }
/** Longer than the server works on one recording (5 minutes), with time for the upload. */
const TRANSCRIBE_LIMIT_MS = 10 * 60_000;
/** A finished dictation takes the keyboard only while nobody works elsewhere: in another chat, the settings, a dialog or a
 *  list, what is typed next would land unseen in this chat's box. */
const dictationHasFocus = key => key === activeKey
  && !document.querySelector('#settingsWindow.open, .modal.open, .pop.open, .popover:not([data-exiting]), .command__backdrop')
  && (!document.activeElement || document.activeElement === document.body || !!document.activeElement.closest('#chatComposer'));
/** The recording as text at the end of the draft of chat `key`. */
async function transcribe(blob, key) {
  // A second try after a partial answer replaces the part that is already in the field.
  const earlier = unheard?.blob === blob ? unheard.partial : '';
  const without = value => earlier && value?.endsWith(earlier) ? value.slice(0, -earlier.length).trimEnd() : value;
  dictationMode('working');
  // A connection that went away without a word never answers: the user can stop the wait, and it ends by itself. The recording stays.
  const controller = new AbortController();
  const stopped = new Promise((_, reject) => controller.signal.addEventListener('abort', () => reject(controller.signal.reason), { once: true }));
  stopped.catch(() => {});
  const stop = reason => controller.abort(Object.assign(new Error(reason), { dictationStopped: true }));
  if (dictation) dictation.cancel = () => stop(t('Umwandeln abgebrochen.', 'Converting cancelled.'));
  const limit = setTimeout(() => stop(t('Das Umwandeln hat zu lange gedauert.', 'Converting took too long.')), TRANSCRIBE_LIMIT_MS);
  try {
    // Without the settings a chosen "mac" is unknown, and the recording must not go to the server by mistake.
    if (!store.get().appSettings) applyAppSettings(await Promise.race([api('settings', 'GET', undefined, true), stopped]));
    let result;
    if (dictationSource(serverSpeech()) === 'mac') result = await Promise.race([transcribeOnMac(blob, lang), stopped]);
    else {
      const response = await fetch('/api/transcribe', { method: 'POST', headers: { 'content-type': blob.type || 'audio/webm' }, body: blob, signal: controller.signal });
      result = await response.json().catch(() => ({}));
      controller.signal.throwIfAborted();
      if (!response.ok) throw failure(response, result);
    }
    const input = $('#chatInput'), text = String(result.text || '').trim();
    // A second try that gives nothing does not throw the kept recording away.
    if (!text && !result.partial && unheard?.blob === blob) throw new Error(t('Ich habe nichts verstanden.', 'I did not catch that.'));
    const takeFocus = dictationHasFocus(key); // asked while the focused button still shows
    dropUnheard();
    if (text && key !== activeKey) setDraft(key, joinDictation(without(drafts.get(key)), text));
    else if (text) {
      input.value = joinDictation(without(input.value), text); setDraft(activeKey, input.value);
      input.classList.remove('chat-new'); void input.offsetWidth; input.classList.add('chat-new');
    } else if (!result.partial) chatError(t('Ich habe nichts verstanden. Versuch es noch einmal.', 'I did not catch that. Try again.'));
    dictation = null; dictationMode(null);
    if (result.partial) {
      unheard = { blob, key, partial: text || earlier, reason: result.notice || t('Nur ein Teil wurde erkannt.', 'Only a part was recognised.') };
      dictationFailed();
    }
    resizeInput(); renderComposer();
    if (takeFocus) { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }
  } catch (error) {
    dictation = null; dictationMode(null);
    unheard = { blob, key, partial: earlier, settings: !!error?.dictationSettings, reason: error?.dictationSettings || error?.dictationStopped ? error.message : germanError(error, t('Das Diktat hat nicht geklappt.', 'Dictation did not work.')) };
    dictationFailed();
  } finally { clearTimeout(limit); }
}
/** Why the microphone gave nothing: only a refusal is a matter of the settings. */
function micProblem(error) {
  if (['NotFoundError', 'DevicesNotFoundError', 'OverconstrainedError'].includes(error?.name)) return t('Es ist kein Mikrofon da. Schließ eins an und versuch es noch einmal.', 'There is no microphone. Connect one and try again.');
  if (['NotReadableError', 'TrackStartError', 'AbortError'].includes(error?.name)) return t('Das Mikrofon lässt sich gerade nicht nutzen. Vielleicht verwendet es eine andere App.', 'The microphone cannot be used right now. Another app may be using it.');
  return t('OrbitBot darf das Mikrofon nicht nutzen. Erlaube es in den Systemeinstellungen unter Mikrofon.', 'OrbitBot is not allowed to use the microphone. Allow it in System Settings under Microphone.');
}
function dictationEnd() {
  if (!dictation) return;
  cancelAnimationFrame(dictation.frame); clearInterval(dictation.tick);
  dictation.stream.getTracks().forEach(track => track.stop());
  dictation.ctx?.close().catch(() => {});
}
async function toggleRecording() {
  if (dictation?.rec.state === 'recording') { dictation.rec.stop(); return; }
  if (dictation || micStarting) return; // still transcribing, or the microphone is on its way
  if (!speechReady()) return chatError(t('Spracheingabe ist noch nicht installiert. Du findest sie in den Einstellungen.', 'Voice input is not installed yet. You can find it in Settings.'));
  if (!navigator.mediaDevices?.getUserMedia || !window.MediaRecorder) return chatError(t('Hier ist keine Audioaufnahme möglich.', 'Audio recording is not possible here.'));
  micStarting = true;
  try {
    // Said before anyone speaks: this Mac is chosen and cannot dictate.
    const problem = dictationSource(serverSpeech()) === 'mac' ? await macDictationProblem() : null;
    if (problem) return dictationUnready(problem);
    // A kept recording only goes when the user says so.
    if (unheard && !await confirmDialog({ title: t('Letzte Aufnahme verwerfen?', 'Discard the last recording?'), text: t('Sie wurde noch nicht ganz in Text umgewandelt.', 'It has not been fully turned into text yet.'), confirm: t('Verwerfen und neu aufnehmen', 'Discard and record again'), danger: true })) return;
  } finally { micStarting = false; }
  const key = activeKey; // the text belongs to the chat the microphone was pressed in, also after a switch
  let stream;
  micStarting = true;
  try { stream = await navigator.mediaDevices.getUserMedia({ audio: true }); }
  catch (error) { return toast(micProblem(error), true); }
  finally { micStarting = false; } // no await between here and `dictation = …`
  let rec;
  try { rec = new MediaRecorder(stream); }
  catch { stream.getTracks().forEach(track => track.stop()); return chatError(t('Hier ist keine Audioaufnahme möglich.', 'Audio recording is not possible here.')); }
  const chunks = [];
  dictation = { stream, rec, chunks, start: Date.now(), discard: false };
  // Live level: 32 bars follow the microphone, quiet bars stay small dots.
  try {
    dictation.ctx = new AudioContext();
    dictation.analyser = dictation.ctx.createAnalyser();
    dictation.analyser.fftSize = 256;
    dictation.ctx.createMediaStreamSource(stream).connect(dictation.analyser);
    const values = new Uint8Array(dictation.analyser.frequencyBinCount), bar = [...$('#chatForm').querySelectorAll('.chat-wave i')];
    const draw = () => {
      dictation.analyser.getByteFrequencyData(values);
      bar.forEach((b, i) => {
        const v = values[Math.min(values.length - 1, 2 + i * 2)] / 255;
        b.style.transform = `scaleY(${(0.15 + 0.85 * Math.min(1, v * 1.4)).toFixed(3)})`;
      });
      dictation.frame = requestAnimationFrame(draw);
    };
    draw();
  } catch { /* level is decoration only */ }
  dictation.tick = setInterval(() => {
    const seconds = Math.floor((Date.now() - dictation.start) / 1000), time = $('#chatForm').querySelector('.chat-dictation-time');
    if (time) time.textContent = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
  }, 250);
  rec.ondataavailable = event => { if (event.data.size) chunks.push(event.data); };
  rec.onstop = async () => {
    const { discard } = dictation;
    dictationEnd();
    if (discard || !chunks.length) {
      const takeFocus = dictationHasFocus(discard ? activeKey : key); // discarding is a press in the chat that shows now
      dictation = null; dictationMode(null);
      if (takeFocus) $('#chatInput').focus();
      return;
    }
    await transcribe(new Blob(chunks, { type: rec.mimeType || 'audio/webm' }), key);
  };
  rec.start();
  dropUnheard(); // spoken anew
  dictationMode('aufnahme');
}

let messageMenu = null;
/** `restoreFocus`: after a choice in the menu the focus goes back to its hover bar button (or, for a menu at a point, to
 *  what had it), so the next render finds it there (entrySpot) instead of the focus falling to the page. */
function closeMessageMenu(restoreFocus = false) { messageMenu?.close(restoreFocus); messageMenu = null; }
/**
 * The message menu (right-click or the context-menu key on a message): the HeroUI Context Menu rows (Reply, Copy, Info) under a
 * row of quick reactions (HeroUI Emoji Reaction Buttons); "+" opens the HeroUI Emoji Picker in its place.
 * Up/Down walk reactions and rows, Left/Right move along the reactions, Escape closes.
 * `anchor`: a point ({x, y}) or the hover bar's button (focus goes back to it). `reactionsOnly`: just the reaction row
 * (the hover bar's emoji button).
 */
function openMessageMenu(id, anchor, { reactionsOnly = false } = {}) {
  // Every open popover goes first (the emoji picker of this same button too): one closing after holdHoverBar below would
  // take the bar's hold away while this menu is open.
  closeMessageMenu(); closeAllPopovers(); closeModelPicker();
  const message = messageById(id), key = activeKey; if (!message) return;
  const mine = emoji => !!message.reactions?.find(reaction => reaction.me && reaction.emoji === emoji);
  const box = document.createElement('div');
  box.className = 'chat-message-menu';
  const label = reactionsOnly ? t('Reagieren', 'React') : t('Nachrichtenmenü', 'Message menu');
  box.innerHTML = `<div class="chat-quick" role="group" aria-label="${t('Reagieren', 'React')}">${QUICK.map(emoji => `<button type="button" class="chat-quick-emoji" data-menu-reaction="${esc(emoji)}" aria-pressed="${mine(emoji)}" aria-label="${esc(t(`Mit ${emoji} reagieren`, `React with ${emoji}`))}">${esc(emoji)}</button>`).join('')}<button type="button" class="button button--ghost button--icon-only button--sm chat-quick-more" data-more-emoji aria-label="${t('Alle Emojis', 'All emojis')}" aria-expanded="false">${svg('plus', 16)}</button></div>${reactionsOnly ? '' : `<div class="separator" role="separator"></div>${contextMenuHtml([
    { id: 'reply', label: t('Antworten', 'Reply'), icon: 'reply' },
    { id: 'copy', label: t('Kopieren', 'Copy'), icon: 'copy' },
    { id: 'info', label: t('Info', 'Info'), icon: 'info' },
  ], { label: t('Nachrichtenmenü', 'Message menu') })}`}`;
  const at = anchor instanceof Element ? anchor : { x: anchor.x, y: anchor.y };
  const release = holdHoverBar(at);
  const entry = openPopover(box, at, {
    placement: 'bottom', align: 'start', offset: 2, role: 'dialog', label,
    className: 'context-menu__popover chat-message-popover',
    onClose: () => { nav.destroy(); entry.el.removeAttribute('id'); if (messageMenu === entry) messageMenu = null; release(); },
  });
  entry.el.id = 'chatMessageMenu';
  messageMenu = Object.assign(entry, { message: id, button: anchor instanceof Element ? anchor : null });
  const action = async item => {
    if (item.dataset.menuReaction) { closeMessageMenu(true); await react(message, item.dataset.menuReaction, key); return; }
    if (item.hasAttribute('data-more-emoji')) { // "+" swaps the menu for the full HeroUI Emoji Picker at the same spot
      closeMessageMenu();
      openEmojiPicker(at, { skinTones: false, placement: 'bottom', align: 'start', label: t('Alle Emojis', 'All emojis'), onSelect: emoji => react(message, emoji, key), onClose: holdHoverBar(at) });
      return;
    }
    const kind = item.dataset.key; closeMessageMenu(true);
    if (kind === 'reply') replyTo(message);
    else if (kind === 'copy') {
      // The menu is closed by now: the bubble flashes once on success, a failure shows in the composer.
      const copied = await copyText(message.text || message.card?.question || message.card?.text || '');
      if (copied) { const bubble = $(`#chatColumn [data-message-id="${message.id}"]`); flash(bubble?.querySelector('.chat-bubble') || bubble); }
      else chatError(t('Kopieren hat nicht geklappt.', 'Copying did not work.'));
    } else if (kind === 'info') openInfo(message);
  };
  const nav = listNavigation(box, { itemSelector: '.chat-quick > button, .menu-item', onAction: item => { action(item); } });
  box.addEventListener('keydown', event => { // Left / Right along the reaction row
    const row = event.target.closest('.chat-quick'); if (!row || !['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
    event.preventDefault(); const buttons = [...row.querySelectorAll('button')], index = buttons.indexOf(document.activeElement);
    nav.focus(buttons[(index + (event.key === 'ArrowRight' ? 1 : -1) + buttons.length) % buttons.length], true);
  });
  if (isKeyboardModality()) nav.focusFirst(true);
  else { box.tabIndex = -1; box.focus({ preventScroll: true }); }
}
/**
 * Keeps the hover bar of a popover's anchor shown while the popover is open; returns the release for its onClose. The
 * popover gives the focus back to the anchor before onClose runs, so the button is still visible (focusable) then.
 */
function holdHoverBar(anchor) {
  const bar = anchor instanceof Element ? anchor.closest('.chat-hover') : null;
  bar?.setAttribute('data-open', '');
  return () => bar?.removeAttribute('data-open');
}
/** Reply to a message (the menu's "Antworten" and the hover bar's reply icon): the composer shows what it answers. */
function replyTo(message) {
  setReply({ id: message.id, name: nameOf(message, activeKey.split(':')[0]), text: plainText(message).slice(0, 240) });
}
/** `key`: the chat the message stands in. By the time the server answers another chat may be shown, and the message itself may
 *  be a newer one (the answer took the place of its interim text), so only the reactions are set. */
async function react(message, emoji, key = activeKey) {
  try {
    const result = await act(api(`messages/${message.id}/reactions`, 'POST', { emoji }, true));
    const now = mapFor(key)?.get(message.id);
    if (now) { now.reactions = result.reactions; if (key === activeKey) render(); }
  } catch {}
}

function openInfo(message) {
  const type = activeKey.split(':')[0];
  modal({ title: t('Info', 'Info'), layerClass: 'chat-modal', body: `<dl class="chat-info"><dt>${t('Von', 'From')}</dt><dd>${esc(nameOf(message, type))}</dd><dt>${t('Zeit', 'Time')}</dt><dd>${esc(when(message.at))}</dd>${message.attachments?.length ? `<dt>${t('Dateien', 'Files')}</dt><dd>${message.attachments.length}</dd>` : ''}</dl>` });
}
/** The bound website of a login card as a bare host ("https://auth.schulportal.example" -> "auth.schulportal.example"), or ''. */
const siteHost = card => card.site ? String(card.site).replace(/^https?:\/\//i, '').replace(/[/?#].*$/, '') : '';
/** Icon, title and note of a secure-form card, by what it asks for. */
function secureMeta(card) {
  const name = String(card.secretName || ''), kind = card.secretKind;
  if (kind === 'login') return { icon: 'key', title: ((site) => t(`Bei ${site} anmelden`, `Sign in to ${site}`))(readableSiteName(name, card.site)), note: t('Wird verschlüsselt im Tresor gespeichert. Dein Orbi sieht das Passwort nie.', 'Stored encrypted in the vault. Your Orbi never sees the password.') };
  if (kind === 'address') return { icon: 'mappin', title: card.shop ? t(`Lieferadresse für ${card.shop}`, `Delivery address for ${card.shop}`) : card.label || t(`Adresse ${name}`, `Address ${name}`), note: t('Wird im Tresor gespeichert. Bei späteren Käufen gilt weiter deine Standardadresse; das ist die erste, die du einträgst.', 'Stored in the vault. Later purchases keep using your default address, the first one you enter.') };
  if (kind === 'payment_card') return { icon: 'card', title: card.label || t(`Karte ${name}`, `Card ${name}`), note: t('Wird verschlüsselt im Tresor gespeichert. Dein Orbi sieht die Kartennummer nie.', 'Stored encrypted in the vault. Your Orbi never sees the card number.') };
  if (kind === 'note') return { icon: 'fileText', title: card.label || name, note: t('Wird verschlüsselt im Tresor gespeichert.', 'Stored encrypted in the vault.') };
  return { icon: 'key', title: serverText(card.label) || name, note: t('Wird verschlüsselt im Tresor gespeichert. Dein Orbi sieht den Wert nie.', 'Stored encrypted in the vault. Your Orbi never sees the value.') };
}
/** The fields of the secure-form dialog: only what the card lists, a password with an eye to show it. */
function secureFieldsHtml(message) {
  const card = message.card, address = card.secretKind === 'address', note = card.secretKind === 'note', fields = card.fields || ['value'];
  const prefill = address ? formValuesOf(card.prefillId) : null;
  return fields.map((field, index) => {
    const first = index === 0 ? ' data-autofocus' : '';
    if (note && field === 'value') return `<label class="chat-secure-field"><span>${t('Inhalt', 'Content')}</span><textarea class="chat-field" data-secret="value" rows="4" autocomplete="off" placeholder="${t('Hier einfügen', 'Paste here')}"${first}></textarea></label>`;
    let [label, type, auto] = SECRET_FIELDS[field] || [field, 'password'];
    if (card.secretKind === 'login' && field === 'username') label = t('E-Mail oder Benutzername', 'Email or username');
    const value = prefill?.[field] ? ` value="${esc(prefill[field])}"` : '';
    if (address && field === 'country') return `<div class="chat-secure-field" data-field-row="country"><span>${esc(label)}</span>${dropdownHtml({ id: 'secureCountry', options: COUNTRIES, value: prefill?.country || 'DE', label }).replace('<orbit-cell-select', '<orbit-cell-select data-secret="country"')}</div>`;
    const extra = field === 'zip' ? ' inputmode="numeric" maxlength="10"' : field === 'number' ? ' inputmode="numeric"' : '';
    const inputHtml = `<input class="chat-field" data-secret="${esc(field)}" data-field="${esc(field)}" type="${type}" autocomplete="${field === 'password' ? 'new-password' : auto || 'off'}"${extra}${value}${first}>`;
    const eye = field === 'password' ? `<button class="chat-secure-eye" type="button" aria-pressed="false" aria-label="${t('Passwort anzeigen', 'Show password')}">${svg('eye', 16)}</button>` : '';
    return `<label class="chat-secure-field" data-field-row="${esc(field)}"><span>${esc(label)}</span>${eye ? `<span class="chat-secure-pw">${inputHtml}${eye}</span>` : inputHtml}</label>`;
  }).join('');
}
/** "Öffnen" on a secure-form card: the form in a small dialog (focus trap, Esc and the close button from core/ui.js `modal`). */
function openSecure(message) {
  const meta = secureMeta(message.card);
  const ctl = modal({
    title: meta.title, form: true, className: 'chat-secure-dialog', start: '[data-autofocus]',
    body: `<div class="dialog-body">${siteHost(message.card) ? `<p class="chat-secure-site" data-secure-site>${svg('globe', 14)}<span>${esc(t(`Wird nur auf ${siteHost(message.card)} eingetragen.`, `Only entered on ${siteHost(message.card)}.`))}</span></p>` : ''}<div class="chat-secure-fields">${secureFieldsHtml(message)}</div><p class="chat-secure-note">${svg('lock', 14)}<span>${esc(meta.note)}</span></p><p class="dialog-error" role="alert" hidden></p></div>`,
    foot: `<button class="btn primary" type="submit" data-secure-save disabled>${t('Speichern', 'Save')}</button>`,
  });
  const form = ctl.layer, button = form.querySelector('[data-secure-save]');
  const update = () => { button.disabled = ![...form.querySelectorAll('[data-secret]')].some(input => input.value); };
  form.addEventListener('input', update);
  form.addEventListener('click', event => {
    const eye = event.target.closest('.chat-secure-eye'); if (!eye) return;
    const input = eye.parentElement.querySelector('input'), shown = input.type === 'password';
    input.type = shown ? 'text' : 'password';
    eye.setAttribute('aria-pressed', String(shown));
    eye.setAttribute('aria-label', shown ? t('Passwort verbergen', 'Hide password') : t('Passwort anzeigen', 'Show password'));
  });
  form.addEventListener('submit', event => { event.preventDefault(); saveSecure(form, message, ctl); });
}
async function saveSecure(form, message, ctl) {
  const values = {};
  form.querySelectorAll('[data-secret]').forEach(input => { if (input.value) values[input.dataset.secret] = input.value; });
  if (!Object.keys(values).length) return;
  // The same fields as in the vault: half a login would be saved, the card would close and the Orbi would go on without the rest.
  const kind = message.card.secretKind;
  for (const input of form.querySelectorAll('[data-secret]')) {
    const field = input.dataset.secret, empty = !String(input.value ?? '').trim();
    let wrong = vaultFieldError(kind, field, input.value);
    if (!wrong) continue;
    const label = input.closest('.chat-secure-field')?.querySelector('span')?.textContent;
    if (empty && label) wrong = t(`Fülle „${label}“ aus.`, `Fill in “${label}”.`);
    const line = form.querySelector('.dialog-error');
    line.textContent = wrong; line.hidden = false; input.focus();
    return;
  }
  const button = form.querySelector('[data-secure-save]'); setBusy(button); // no double save
  try {
    const updated = await api(`secure-forms/${message.id}`, 'POST', { values }, true);
    ctl.close(true);
    upsert(updated, 'bot'); toast(t('Sicher im Tresor gespeichert', 'Saved securely in the vault'));
  } catch (error) {
    const line = form.querySelector('.dialog-error'); // written now: typing empties every error line of a dialog
    line.textContent = germanError(error, t('OrbitBot konnte das Speichern nicht bestätigen. Versuch es noch einmal.', 'OrbitBot could not confirm saving. Try again.'));
    line.hidden = false; setBusy(button, false);
  }
}
/** A file of this chat by id: an attachment of a bubble or a file in a handoff line. */
function fileById(id) {
  for (const message of listFor(activeKey)) {
    const own = filesOfMessage(message).find(item => String(item.id) === String(id));
    if (own) return own;
  }
  return null;
}
const macFileActions = () => ({ invoke: hasNative() ? nativeInvoke : null, toast });
/** Every file of a message (its attachments and the files of a handoff line): what the preview window leafs through. */
function filesOfMessage(message) { return [...message?.attachments || [], ...message?.handoff?.files || [], ...message?.card?.kind === 'draft' && message.card.attachments || []].filter(file => file.mediaType !== FOLDER_TYPE); } // a folder has no preview (ADR 27)
/** The preview window for a file of this chat. Left and right arrow keys leaf through the files of the same message. */
function openPreview(id) {
  const file = fileById(id); if (!file) return;
  const message = listFor(activeKey).find(item => filesOfMessage(item).some(own => String(own.id) === String(id)));
  previewFiles(message ? filesOfMessage(message) : [file], id);
}
/** A path chip of a file this chat shows opens its preview (a picture, a player or the text); one whose original lies on
 *  this Mac offers to open it, show it in Finder or copy its path. Any other chip copies its path (core/markdown.js). */
function chipPreview(event) {
  const chip = event.target.closest?.('[data-slot="markdown-path"]');
  if (!chip || event.type === 'keydown' && event.key !== 'Enter' && event.key !== ' ') return;
  const files = listFor(activeKey).flatMap(message => [...message.attachments || [], ...message.handoff?.files || []]).reverse();
  const found = fileOfPath(chip.dataset.path || '', files);
  if (!found || !(found.macPath && hasNative()) && !found.onlyOnMac && previewKind(found) === 'none') return;
  event.preventDefault(); event.stopPropagation(); // before bindMarkdown copies the path
  if (!found.macPath || !hasNative()) return openPreview(found.id);
  openContextMenu(chip, {
    label: found.name,
    items: [{ id: 'open', label: t('Öffnen', 'Open') }, { id: 'finder', label: t('Im Finder zeigen', 'Show in Finder') }, { id: 'copy', label: t('Pfad kopieren', 'Copy path') }],
    onAction: action => {
      if (action !== 'copy') return void openOnMac(found, { ...macFileActions(), reveal: action === 'finder' });
      navigator.clipboard.writeText(chip.dataset.path).then(() => toast(t('Kopiert', 'Copied')), () => toast(t('Nicht kopiert', 'Not copied'), true));
    },
  });
}

function watchConnectCards() {
  const find = card => { for (const map of messages.values()) for (const message of map.values()) if (cardKey(message) === card) return message; return null; };
  const pending = [...connectOpened.entries()].filter(([key, at]) => {
    const message = find(key);
    return message?.card?.kind === 'connect' && message.card.status === 'pending' && !closedCards.has(key) && Date.now() - at < 10 * 60000;
  });
  clearTimeout(connectTimer);
  if (!pending.length) return;
  connectTimer = setTimeout(async () => {
    for (const [key] of document.hidden ? [] : pending) { // a hidden window waits; the next round checks again
      const card = find(key)?.card;
      if (!card?.plugin) continue;
      await api(`plugins/${encodeURIComponent(card.plugin)}/status${card.accountId ? `?accountId=${encodeURIComponent(card.accountId)}` : ''}`, 'GET', undefined, true).catch(() => {});
    }
    watchConnectCards();
  }, 3000);
}

async function feedClick(event) {
  const secureOpen = event.target.closest('[data-secure-open]');
  if (secureOpen) { const message = messageById(secureOpen.closest('[data-message-id]')?.dataset.messageId); if (message) openSecure(message); return; }
  const pick = event.target.closest('[data-pay-pick]');
  if (pick) {
    const key = String(pick.closest('[data-message-id]')?.dataset.messageId), kind = pick.dataset.payPick;
    if (payOpen.get(key) === kind) payOpen.delete(key); else payOpen.set(key, kind);
    const play = watchPay(key);
    render();
    play();
    document.querySelector(`#chatColumn [data-message-id="${key}"] [data-pay-pick="${kind}"]`)?.focus({ preventScroll: true });
    return;
  }
  const choice = event.target.closest('[data-pay-option]');
  if (choice) { const message = messageById(choice.closest('[data-message-id]')?.dataset.messageId); if (message) choosePay(choice, message); return; }
  const keep = event.target.closest('[data-pay-save]');
  if (keep) {
    const key = String(keep.closest('[data-message-id]')?.dataset.messageId), on = payNoSave.has(key);
    if (on) payNoSave.delete(key); else payNoSave.add(key);
    keep.setAttribute('aria-checked', String(on));
    return;
  }
  const byDefault = event.target.closest('[data-pay-default]');
  if (byDefault) {
    const key = String(byDefault.closest('[data-message-id]')?.dataset.messageId), on = !payDefaultAddress.delete(key);
    if (on) payDefaultAddress.add(key);
    byDefault.setAttribute('aria-checked', String(on));
    return;
  }
  const remove = event.target.closest('[data-remove-file]'); if (remove) return;
  const entry = event.target.closest('[data-message-id]'), id = entry?.dataset.messageId;
  const message = id ? messageById(id) : null;
  const hover = event.target.closest('[data-hover]');
  if (hover && message) {
    // Its own button again closes what it opened: the message menu, or the emoji picker that took the menu's place.
    if (hover.getAttribute('aria-expanded') === 'true') { closeMessageMenu(); closeAllPopovers(); }
    else if (hover.dataset.hover === 'reply') replyTo(message);
    else openMessageMenu(id, hover, { reactionsOnly: hover.dataset.hover === 'react' });
    return;
  }
  if (event.target.closest('[data-new-orbi]')) { window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: {} })); return; }
  if (event.target.closest('[data-reload-chat]')) { loaded.delete(activeKey); loadErrors.delete(activeKey); activate(); return; }
  if (event.target.closest('[data-load-more]')) { olderErrors.delete(activeKey); loadOlder(); return; }
  const action = event.target.closest('[data-retry], [data-edit-failed], [data-discard-failed]'); if (action) { failedAction(action); return; }
  const suggestion = event.target.closest('[data-suggestion]');
  if (suggestion && $('#chatInput').value.trim()) { $('#chatInput').focus(); return; } // never replaces a typed draft
  if (suggestion) { $('#chatInput').value = suggestion.dataset.suggestion; setDraft(activeKey, $('#chatInput').value); $('#chatForm').requestSubmit(); return; }
  const quote = event.target.closest('[data-quote]');
  if (quote) {
    const cur = current();
    if (cur) focusMessage({ id: Number(quote.dataset.quote), [cur.type === 'group' ? 'groupId' : 'botId']: cur.chat.id });
    return;
  }
  const preview = event.target.closest('[data-preview]'); if (preview) { event.preventDefault(); openPreview(preview.dataset.preview); return; }
  const reaction = event.target.closest('[data-reaction]'); if (reaction && message) { react(message, reaction.dataset.reaction); return; }
  const errorFix = event.target.closest('[data-error-fix]')?.dataset.errorFix;
  if (errorFix) {
    const open = (name, detail) => window.dispatchEvent(new CustomEvent(name, { detail, cancelable: true }));
    if (errorFix === 'login' || errorFix === 'key') { speak(null); open('orbit:open-settings', { page: 'programs' }); }
    else if (errorFix === 'model') setTimeout(() => $('#chatModel')?.click()); // the model is chosen in the chat bar's picker; one tick later so the picker's outside-click close does not take this same click
    else if (errorFix === 'retry' && message) await retryFailed(message, entry);
    return;
  }
  if (!message || !entry) return;
  if (event.target.closest('[data-limit-next]')) { await continueWithNext(message, entry); return; }
  if (entry.dataset.questionGroup) { questionGroupClick(event, entry, message); return; }
  if (event.target.closest('[data-close-card]')) { closeCard(message); render(); return; }
  const signIn = event.target.closest('[data-sign-in]')?.dataset.signIn;
  if (signIn) { speak(null); if (await openLogin(signIn)) await signedIn(message, signIn); return; }
  const recheck = event.target.closest('[data-sign-in-check]');
  if (recheck) { speak(null); setBusy(recheck); redrawRow(entry); await signedIn(message, recheck.dataset.signInCheck, true); return; }
  const connect = event.target.closest('[data-connect]');
  if (connect) {
    if (connect.dataset.connect === 'later') { closeCard(message); render(); }
    else if (connect.dataset.connect === 'renew') await renewConnectLink(message, entry);
    else if (!message.card.manual) { connectOpened.set(cardKey(message), Date.now()); setTimeout(() => { render(); watchConnectCards(); }, 0); }
    return;
  }
  // The radios and ticks of a batch card carry data-option too (core/batch-card.js): they are that card's own.
  const option = event.target.closest('[data-option]:not([data-bc])');
  if (option) {
    option.classList.add('chosen');
    const { spot } = disableCard(entry, 'button');
    const index = Number(option.dataset.option), scope = `pick:${message.botId}:${message.id}`;
    const body = { text: message.card.options[index], answer: { messageId: message.id, option: index } };
    try {
      upsert(await act(api(`bots/${message.botId}/messages`, 'POST', { ...body, clientId: answerKey(scope, body) }, true)), 'bot', true);
      answerKeys.delete(scope);
    } catch (error) { if (error.code === 'client_id_reused') answerKeys.delete(scope); render(); focusBack(spot); }
    return;
  }
  if (event.target.closest('[data-screen]')) { speak(null); nav.setPanel('computer'); setTimeout(() => $('#takeoverBtn:not([hidden])')?.click(), 60); return; }
  if (event.target.closest('[data-pay-self]')) { paySelf(message); return; } // the link itself opens the shop
  const payCancel = event.target.closest('[data-pay-cancel]');
  if (payCancel && message.card?.orderId) {
    // The order waits for the payment: cancelling ends it, the Orbi learns it from the order state.
    const key = String(message.id);
    if (busyCards.has(message.id)) return;
    payWaits(entry, message, 'cancel');
    try { await api(`orders/${encodeURIComponent(message.card.orderId)}/cancel`, 'POST', {}, true); payErrors.delete(key); }
    catch (error) { payErrors.set(key, germanError(error, t('Abbrechen hat nicht geklappt.', 'Cancelling did not work.'))); busyCards.delete(message.id); render(); }
    finally { busyCards.delete(message.id); }
    return;
  }
  const approval = event.target.closest('[data-approval]');
  if (approval) {
    const action = approval.dataset.approval, card = message.card;
    if ([...entry.querySelectorAll('[data-approval]')].some(button => button.disabled)) return; // one decision per click, a double click must not add a second rule
    if (deciding.has(card.approvalId)) return;
    deciding.set(card.approvalId, action);
    entry.toggleAttribute('data-deciding', true);
    approval.toggleAttribute('data-chosen', true);
    const { controls: buttons, spot } = disableCard(entry, '[data-approval]');
    try {
      if (action === 'always') await act(card.site && card.secretId ? api(`secrets/${card.secretId}/sites`, 'POST', { site: card.site }, true) : api('approval-rules', 'POST', { reason: card.reason, mode: 'allow', botId: message.botId }, true));
      await act(api(`approvals/${card.approvalId}`, 'POST', { decision: action === 'deny' ? 'deny' : 'allow' }, true));
    } catch {
      deciding.delete(card.approvalId);
      entry.removeAttribute('data-deciding');
      approval.removeAttribute('data-chosen');
      buttons.forEach(button => { button.disabled = false; });
      if (!entry.isConnected) render(); // a redraw while waiting built the card anew
      focusBack(spot);
    }
    return;
  }
  if (draftUploads.has(message.id) || busyCards.has(message.id)) return;
  const dropFile = event.target.closest('[data-draft-file-remove]');
  if (dropFile) { await editDraftFiles(message, (message.card.attachments || []).map(file => file.id).filter(id => id !== dropFile.dataset.draftFileRemove)); return; }
  const more = event.target.closest('[data-draft-menu]');
  if (more) { openDraftMenu(more, message); return; }
  const draft = event.target.closest('[data-draft]');
  if (draft) {
    const action = draft.dataset.draft, unclear = message.card.errorCode === 'send_unclear';
    const maybeOut = t('Die Nachricht ist vielleicht schon raus. Schau erst in deinen Gesendet-Ordner.', 'The message may be out already. Check your Sent folder first.');
    if (action === 'send') {
      if (unclear && !await confirmDialog({ title: t('Noch einmal senden?', 'Send again?'), text: maybeOut, confirm: t('Noch einmal senden', 'Send again'), danger: true })) return;
      // An answer to a mail has only its text to edit; the rest goes back as the server wrote it.
      const reply = !!message.card.inReplyTo;
      // A hidden (empty) Bcc row keeps the card's own list.
      const list = key => { const field = entry.querySelector(`[data-df="${key}"]`); return reply || !field ? message.card[key] || [] : recipientsOf(field.value, message.card[key]); };
      const value = key => { const field = entry.querySelector(`[data-df="${key}"]`); return reply && key !== 'body' || !field ? message.card[key] || '' : field.value.trim(); };
      const fields = { channel: message.card.channel, recipients: list('recipients'), cc: list('cc'), bcc: list('bcc'), subject: value('subject'), body: value('body') };
      await draftRequest(message, entry, 'send', async () => {
        upsert(await act(api(`drafts/${message.id}`, 'PATCH', fields, true)), 'bot');
        upsert(await act(api(`drafts/${message.id}/send`, 'POST', {}, true)), 'bot');
      });
    } else if (action === 'discard' && await confirmDialog({ title: t('Entwurf verwerfen?', 'Discard draft?'), text: unclear ? maybeOut : t('Der Entwurf wird nicht gesendet.', 'The draft will not be sent.'), confirm: t('Verwerfen', 'Discard'), danger: true })) {
      await draftRequest(message, entry, 'discard', async () => upsert(await act(api(`drafts/${message.id}`, 'DELETE', undefined, true)), 'bot'));
    }
  }
}
/** One request chain of a draft card at a time. A failure writes nothing back: the server's push already brought the card's new state
 *  (sent, or the reason it failed), and an older copy must not cover it. */
async function draftRequest(message, entry, what, run) {
  if (busyCards.has(message.id)) return;
  const { spot } = disableCard(entry, '[data-draft], [data-draft-menu]');
  setBusy(entry.querySelector(`[data-draft="${what}"]`));
  busyCards.set(message.id, what);
  const saving = draftSaves.get(message.id); // an older text must not arrive behind the one that is sent
  if (saving) { clearTimeout(saving.timer); draftSaves.delete(message.id); }
  try { await saving?.running; await run(); } catch {} finally { busyCards.delete(message.id); render(); focusBack(spot); }
}
/** Text typed into an open draft is saved by itself: a new version of the Orbi then leaves this card in the chat. Addresses wait
 *  for "Senden" (half of one is none). */
const draftSaves = new Map();
function saveTyped(field) {
  const id = Number(field.closest('[data-message-id]')?.dataset.messageId), key = field.dataset.df;
  if (!id || busyCards.has(id)) return;
  const own = draftSaves.get(id) || { fields: {}, running: null };
  draftSaves.set(id, own);
  own.fields[key] = field.value.trim();
  clearTimeout(own.timer);
  own.timer = setTimeout(() => {
    const fields = own.fields; own.fields = {};
    if (!fields.body) delete fields.body; // the server takes no empty text
    if (!Object.keys(fields).length) return;
    own.running = Promise.resolve(own.running).then(() => api(`drafts/${id}`, 'PATCH', fields, true)).catch(() => {});
  }, 600);
}
/** "Weiter" on a full limit: only this click changes the program. The held work goes on once, with it. */
async function continueWithNext(message, entry) {
  if (busyCards.has(message.id)) return;
  disableCard(entry, '[data-limit-next]');
  setBusy(entry.querySelector('[data-limit-next]'));
  busyCards.set(message.id, 'next');
  const { harness, model, effort } = message.card.next, id = message.botId;
  try { putSavedBot(await act(api(`bots/${id}`, 'PATCH', { harness, model, effort, version: botById(id)?.version }, true))); }
  catch {} finally { busyCards.delete(message.id); render(); }
}
/** A failed sign-in: the server puts a new link on the same card. */
async function renewConnectLink(message, entry) {
  if (busyCards.has(message.id)) return;
  disableCard(entry, '[data-connect="renew"]');
  setBusy(entry.querySelector('[data-connect="renew"]'));
  busyCards.set(message.id, 'renew');
  try {
    const renewed = await act(api(`bots/${message.botId}/connect-link`, 'POST', { messageId: message.id }, true));
    connectOpened.delete(cardKey(message));
    upsert(renewed, 'bot');
  } catch {} finally { busyCards.delete(message.id); render(); }
}
/** "Erneut versuchen" on an error card: the server runs the failed order again (only the newest failed one, and only once). */
/** Programs whose sign-in worked while Google still holds the account back: program → link to verify it, or ''. */
const heldAccounts = new Map();
/** After a sign-in from a card: the program may still be held back (as in Settings → Programs); else the order that failed for
 *  want of it runs again. The server decides whether it can; when not, the card says to send it again. */
async function signedIn(message, harness, again = false) {
  const state = (await loadAuth())?.[harness];
  if (state?.state === 'login' && state.reason === 'verify') {
    heldAccounts.set(harness, state.verifyUrl || '');
    if (again) toast(t('Google hält das Konto noch zurück.', 'Google is still holding the account back.'), true);
    render(); return;
  }
  heldAccounts.delete(harness);
  toast(t(`${HARNESS_LABELS[harness]} ist angemeldet`, `${HARNESS_LABELS[harness]} is signed in`));
  if (message.card?.turn && !message.card.delegated) {
    try { await api(`bots/${message.botId}/retry`, 'POST', { messageId: message.id }, true); }
    catch (error) {
      if (error.status !== 409) { toast(germanError(error, t('Das hat nicht geklappt. Versuch es noch einmal.', 'That did not work. Try again.')), true); render(); return; }
      // Something else runs or waits already (a first greeting starts by itself): only an order of the user has to be sent again.
      const order = mapFor(keyOf('bot', message.botId))?.get(message.card.turn);
      if (order?.role === 'user') toast(t('Angemeldet. Schick den Auftrag bitte noch einmal.', 'Signed in. Please send the task again.'), true);
    }
  }
  closeCard(message); render();
}
async function retryFailed(message, entry) {
  if (current()?.type !== 'bot' || busyCards.has(message.id)) return;
  const { spot } = disableCard(entry, '[data-error-fix]');
  setBusy(entry.querySelector('[data-error-fix="retry"]'));
  busyCards.set(message.id, 'retry');
  try { await api(`bots/${message.botId}/retry`, 'POST', { messageId: message.id }, true); }
  catch (error) {
    toast(error.status === 409 && error.code !== 'setup_retry_unavailable' ? t('Nicht wiederholt: Es läuft schon, oder es ist nicht mehr der letzte Fehler.', 'Not repeated: it is already running, or this is no longer the latest error.')
      : germanError(error, t('Das hat nicht geklappt. Versuch es noch einmal.', 'That did not work. Try again.')), true);
  } finally { busyCards.delete(message.id); render(); focusBack(spot); }
}
/** The arrow beside "Senden": attach a file, add a Bcc row. Nothing in it sends. */
function openDraftMenu(button, message) {
  if (closeMenuAt(button)) return; // a second press on the arrow closes the menu
  const id = String(message.id), full = draftUploads.has(message.id) || (message.card.attachments?.length || 0) >= MAX_DRAFT_FILES;
  const items = [{ id: 'attach', icon: 'paperclip', label: t('Datei anhängen', 'Attach file'), disabled: full }];
  if (!message.card.inReplyTo && isMail(message.card) && !ccShownOf(message)) items.push({ id: 'cc', icon: 'user', label: t('Cc hinzufügen', 'Add Cc') });
  if (!message.card.inReplyTo && isMail(message.card) && !bccShownOf(message)) items.push({ id: 'bcc', icon: 'user', label: t('Bcc hinzufügen', 'Add Bcc') });
  button.setAttribute('aria-expanded', 'true');
  openContextMenu(button, {
    label: t('Weitere Optionen', 'More options'), placement: 'bottom end', offset: 8, items,
    onAction: key => {
      if (key === 'attach') pickDraftFiles(message);
      if (key !== 'cc' && key !== 'bcc') return;
      (key === 'cc' ? ccOpened : bccOpened).add(id); render();
      $('#chatColumn')?.querySelector(`.chat-card.draft[data-message-id="${CSS.escape(id)}"] [data-df="${key}"]`)?.focus();
    },
    onClose: () => button.setAttribute('aria-expanded', 'false'),
  });
}
/** Lets the user pick files for an open draft and uploads them (at most MAX_DRAFT_FILES in all). */
function pickDraftFiles(message) {
  const input = Object.assign(document.createElement('input'), { type: 'file', multiple: true });
  input.addEventListener('change', async () => {
    if (draftUploads.has(message.id) || busyCards.has(message.id)) return;
    const fresh = mapFor(keyOf('bot', message.botId))?.get(message.id);
    if (!['draft', 'error'].includes(fresh?.card?.status)) return;
    const ids = (fresh.card.attachments || []).map(file => file.id), count = ids.length;
    if (count + input.files.length > MAX_DRAFT_FILES) return toast(t(`Höchstens ${MAX_DRAFT_FILES} Anhänge pro E-Mail.`, `At most ${MAX_DRAFT_FILES} attachments per email.`), true);
    draftUploads.add(message.id); render();
    try {
      for (const file of [...input.files]) {
        if (file.size > MAX_FILE) { toast(t('Die Datei ist größer als 25 MB.', 'The file is larger than 25 MB.'), true); continue; }
        try {
          const response = await fetch(`/api/bots/${message.botId}/attachments?name=${encodeURIComponent(uploadName(file.name))}`, { method: 'POST', headers: { 'content-type': file.type || 'application/octet-stream' }, body: file });
          const result = await response.json().catch(() => ({}));
          if (!response.ok || !result.id) throw failure(response, result);
          ids.push(result.id);
        } catch (error) { toast(germanError(error, t('Hochladen hat nicht geklappt.', 'Uploading did not work.')), true); }
      }
      if (ids.length > count) await editDraftFiles(fresh, ids);
    } finally { draftUploads.delete(message.id); render(); }
  }, { once: true });
  input.click();
}
/** Sets the files of an open draft card (the server checks that each belongs to this chat). */
async function editDraftFiles(message, ids) {
  try { upsert(await act(api(`drafts/${message.id}`, 'PATCH', { attachments: ids }, true)), 'bot'); } catch {}
}
/** After an answer the Orbi's working line shows at once, before the server reports the turn. The returned function takes that
 *  back when the answer did not go through: to what was known before, unless a status event brought something newer meanwhile. */
function showWorking(botId) {
  const before = live.get(botId), shown = { ...before, working: true };
  live.set(botId, shown); render({ bottom: true });
  return () => {
    if (live.get(botId) === shown) { if (before) live.set(botId, before); else live.delete(botId); }
    render();
  };
}
function questionGroupClick(event, entry, first) { applyQuestionAction(entry, first, clickAction(event)); }
/** The open card set behind a rendered question card. */
function questionContext(entry, first) {
  const items = entry.dataset.questionGroup.split(',').map(messageById).filter(Boolean);
  return { items, questions: normalizeQuestions(items.map(questionOf)), state: groupSteps.get(`${activeKey}:${first.id}`) };
}
function applyQuestionAction(entry, first, action) {
  if (!action || action.type === 'none') return;
  const { items, questions, state } = questionContext(entry, first);
  if (!state || !items.length) return;
  const sentView = entry.hasAttribute('data-sent');
  if (sentView && action.type !== 'step') return;
  const out = reduce(questions, { ...state, sent: sentView }, action);
  if (out.dismiss) { sendQuestionGroup(first, items, questions, { answers: {}, skipped: questions.map(question => question.id) }); return; }
  Object.assign(state, out.state, { sent: sentView ? false : out.state.sent });
  if (out.submit) {
    // A question that cannot be skipped and has no answer yet: show it instead of sending.
    const missing = questions.findIndex(question => !question.allowSkip && out.submit.skipped.includes(question.id));
    if (missing >= 0) { Object.assign(state, { sent: false, step: missing, swapAt: Date.now() }); render(); focusQuestion(questionCard(first)); return; }
    sendQuestionGroup(first, items, questions, out.submit); return;
  }
  if (out.moved) { render(); const card = questionCard(first); if (action.type === 'step') card?.querySelector('.approval-card__step[data-current]')?.focus(); else focusQuestion(card); return; }
  syncCard(entry, questions, state);
}
const questionCard = first => $(`#chatColumn [data-question-group][data-message-id="${CSS.escape(String(first.id))}"]`);
/** The approval-card result → the `answers` API: picked options, typed answer, yes, or skipped. */
async function sendQuestionGroup(first, items, questions, { answers }) {
  const state = groupSteps.get(`${activeKey}:${first.id}`);
  const body = items.map(item => {
    const id = String(item.id), question = questions.find(entry => entry.id === id), answer = answers[id], messageId = Number(id);
    if (!answer) return { messageId, skip: true };
    if (isConfirmation(question)) return { messageId, confirm: true };
    const picked = answer.selected.map(Number), text = answer.custom ? { text: answer.custom } : {};
    if (question.selectionMode === 'multiple') return { messageId, ...(picked.length ? { options: picked } : {}), ...text };
    return answer.custom ? { messageId, ...text } : { messageId, option: picked[0] };
  });
  const inGroup = first.groupId != null, asker = inGroup ? first.sender : first.botId;
  const scope = `answers:${inGroup ? first.groupId : asker}:${first.id}`;
  if (state) state.sent = true;
  const card = questionCard(first), { spot } = card ? disableCard(card) : {};
  const undoWorking = showWorking(asker);
  try {
    const sent = await act(api(inGroup ? `groups/${first.groupId}/messages` : `bots/${asker}/messages`, 'POST', { answers: body, clientId: answerKey(scope, body) }, true));
    answerKeys.delete(scope);
    // A group's card keeps the answer itself.
    if (inGroup) { if (state) Object.assign(state, { step: 0, sent: false }); upsert(sent, 'group'); return; }
    // A dismissed next card: the card comes back, no message and no run.
    if (sent.role !== 'user') { undoWorking(); upsert(sent, 'bot'); return; }
    answerMessages.add(String(sent.id)); if (state) Object.assign(state, { step: 0, sent: false }); upsert(sent, 'bot', true);
  } catch (error) { if (error.code === 'client_id_reused') answerKeys.delete(scope); if (state) state.sent = false; undoWorking(); focusBack(spot); }
}
/** Every event of a batch card (core/batch-card.js): ticks and typed answers stay in this window, one click sends them. */
async function feedBatch(event) {
  const el = event.target.closest?.('.batch-card[data-message-id]'), card = el && messageById(el.dataset.messageId)?.card;
  if (card?.kind !== 'batch') return;
  const state = batchStateOf(card.approvalId), out = batchEvent(event, card, state);
  if (out === 'sync') syncBatchCard(el, card, state);
  if (!out?.submit) return;
  state.sending = true; render();
  try { await act(api(`approvals/${card.approvalId}`, 'POST', out.submit, true)); }
  catch (error) { state.sending = false; if (error.status === 409 || error.code === 'already_decided') await resyncChat(); else render(); } // another window was faster
}
function feedInput(event) {
  if (event.target.matches?.('.approval-card__custom-input')) {
    const entry = event.target.closest('[data-question-group]'), first = entry && messageById(entry.dataset.messageId);
    if (first) applyQuestionAction(entry, first, { type: 'custom', text: event.target.value });
    return;
  }
  if (event.target.matches?.('textarea.chat-mailtext')) fitMailText([event.target]);
  if (event.target.matches?.('[data-df]')) noteMailEdit(event.target);
  if (event.target.matches?.('[data-df="body"], [data-df="subject"]')) saveTyped(event.target);
  if (event.target.matches?.('[data-pay="number"],[data-pay="expiry"]')) formatPayInput(event.target, event.inputType?.startsWith('delete'));
  if (event.target.matches?.('[data-pay="number"]')) updatePayScheme(event.target);
}
async function feedSubmit(event) {
  const pay = event.target.closest('form.chat-pay');
  if (pay) { event.preventDefault(); const message = messageById(pay.dataset.messageId); if (message) submitPay(pay, message); return; }
}

/** Only the user's own scrolling (wheel, trackpad, touch, keys, the bar) may stop the feed from
 *  following new messages; jumps caused by re-rendering or growing cards never do. The feed follows as long as its end
 *  is in sight. Further up nothing pulls the reader down: the round button above the input bar leads back
 *  (core/unread-pill.js), and it shows exactly then. */
let userScrollAt = 0, layoutAt = 0, shownHeight = 0, focusMovedAt = 0;
const userScroll = () => { userScrollAt = Date.now(); tapped = null; stopGlide(); };
/** The feed was rebuilt or a card changed size: a scroll right after it is a jump, not the user. */
const layoutChanged = () => { layoutAt = Date.now(); };
function onScroll() {
  const feed = $('#chatFeed'), distance = feedEnd(feed) - feed.scrollTop, atBottom = distance < NEAR_BOTTOM;
  // A scroll with steady content and no input came from the browser on the user's behalf (find in
  // page, a link to a message, scrollIntoView, assistive tech): it counts like the user's own.
  const jump = Date.now() - layoutAt < 400 || feed.scrollHeight !== shownHeight;
  shownHeight = feed.scrollHeight;
  if (unreadPill?.gliding) return;
  if (glide && Date.now() - userScrollAt > 800) return; // the scroll of a new message while the column still glides
  if (Date.now() - userScrollAt > 800 && (jump || atBottom)) { // not the user: stay at the very end if they were there
    if (distance > 1 && seen.get(activeKey) !== false && !loadingOlder && !holdTap()) feed.scrollTop = feedEnd(feed);
    return;
  }
  following = '';
  seen.set(activeKey, atBottom);
  if (seen.get(activeKey) === false) noteReading(feed, $('#chatColumn'), activeKey); else reading = null;
  // A scroll that only follows the focus (Tab) leaves the loading to the button: it is right there to press.
  if (feed.scrollTop < 100 && hasMore.get(activeKey) && !loadingOlder && !olderErrors.has(activeKey) && Date.now() - focusMovedAt > 600) loadOlder();
}
/** Messages of the Orbi appear one after another (at least STAGGER_MS apart), never all at once.
 *  Status events wait behind them, so the working row goes away with the last message. */
const reveal = { queue: [], last: 0, timer: 0 };
function isFresh(value) {
  const message = value.message; if (!message) return false;
  // More of a message that is here already is no new one: a card reaches the chat as its text first and itself right after it.
  if (mapFor(value.type === 'groupMessage' ? keyOf('group', message.groupId) : keyOf('bot', message.botId))?.has(message.id)) return false;
  if (value.type === 'message') return message.role !== 'user' && !isHidden(message) && keyOf('bot', message.botId) === activeKey;
  return value.type === 'groupMessage' && message.sender != null && keyOf('group', message.groupId) === activeKey;
}
function onEvent(value) {
  const ordered = value.type === 'message' || value.type === 'groupMessage' || value.type === 'status';
  if (ordered && !reducedMotion() && (reveal.queue.length || isFresh(value) && Date.now() - reveal.last < ms(STAGGER_MS))) { reveal.queue.push(value); pump(); return; }
  if (isFresh(value)) reveal.last = Date.now();
  apply(value);
}
function pump() {
  if (reveal.timer) return;
  reveal.timer = -1;
  while (reveal.queue.length) {
    const next = reveal.queue[0], wait = isFresh(next) ? reveal.last + ms(STAGGER_MS) - Date.now() : 0;
    if (wait > 0) { reveal.timer = setTimeout(() => { reveal.timer = 0; pump(); }, wait); return; }
    reveal.queue.shift();
    if (isFresh(next)) reveal.last = Date.now();
    // One broken event must not hold up everything after it (reveal.timer would stay set).
    try { apply(next); } catch (error) { console.error(error); }
  }
  reveal.timer = 0;
}
function apply(value) {
  if (value.type === 'attachmentDeleted') attachmentGone(value.attachmentId);
  if (value.type === 'message' && value.message) {
    // The server attaches the Orbi as it is at that moment: no run left means this was the final message.
    if (value.bot?.working === false && value.message.role === 'bot') live.set(value.bot.id, { ...(live.get(value.bot.id) || {}), working: false, status: '' });
    upsert(value.message, 'bot', true); if (value.message.card?.kind === 'connect') watchConnectCards();
  }
  else if (value.type === 'groupMessage' && value.message) upsert(value.message, 'group', true);
  else if (value.type === 'reaction') {
    const key = keyOf(value.chatType, value.chatId), message = mapFor(key)?.get(value.messageId);
    if (message) { message.reactions = value.reactions; if (key === activeKey) scheduleRender(); }
  } else if (value.type === 'messagesCleared') clearMessages(value.chatType, value.chatId, value.kept);
  // Nobody can open a deleted chat again: what was typed or failed to send there must not stay in this browser.
  else if (value.type === 'botDeleted') clearMessages('bot', value.botId);
  else if (value.type === 'groupDeleted') clearMessages('group', value.groupId);
  else if (value.type === 'cart') setCart(keyOf('bot', value.botId), value.cart);
  else if (value.type === 'status') {
    const state = live.get(value.botId) || {}, whatWorking = !!(state.working ?? botById(value.botId)?.working);
    // Still working after the answer: only a new step or a new turn brings the line back, a plain "Denkt nach" does not.
    if (!value.working || value.turn && state.turn != null && value.turn !== state.turn || value.status && value.status !== THINKING) answered.delete(value.botId);
    live.set(value.botId, { ...state, working: value.working, status: value.status, groupId: value.groupId ?? null, turn: value.turn ?? (value.working ? state.turn : null) });
    if (current()?.type === 'bot' && current()?.chat.id === value.botId || current()?.type === 'group' && current()?.chat.members.includes(value.botId)) {
      if (value.working && value.status?.startsWith('Wartet') && value.status !== state.status) sayLive(`${botById(value.botId)?.name || ''}: ${serverText(value.status)}`);
      if (!(value.working && state.working && updateLive(value.botId, serverText(value.status) || t('Ich denke nach', 'Thinking')))) scheduleRender();
      if (whatWorking !== !!value.working) renderComposer(); // the stop button only follows working / idle
    }
  } else if (value.type === 'bot') {
    if (current()?.type === 'bot' && current()?.chat.id === value.bot.id) { scheduleRender(); }
  }
}

/** The cart of an Orbi's chat, once; after that every change arrives by itself ({type: 'cart'}). One that could not be read is
 *  asked for again with the next opening of the chat (activate), not with every redraw. */
const cartAsked = new Set();
function loadCart(cur) {
  if (cur.type !== 'bot' || cartAsked.has(cur.key)) return;
  cartAsked.add(cur.key);
  askCart(cur.key, () => api(`bots/${cur.chat.id}/cart`, 'GET', undefined, true)).catch(() => {});
}

/** The live stream was down or lagged: working lines, cards and messages may be stale, so reload the open chat. */
async function resyncChat() {
  const sequence = ++resyncSequence;
  clearTimeout(resyncTimer);
  live.clear(); answered.clear(); cartAsked.clear();
  const cur = current(), keep = cur && activeKey === cur.key ? cur.key : null;
  for (const key of [...loaded]) if (key !== keep) { loaded.delete(key); messages.delete(key); }
  // The open chat keeps its "load older" state until the fresh list replaces it: a failed read must not hide older messages.
  for (const key of [...hasMore.keys()]) if (key !== keep) hasMore.delete(key);
  for (const key of [...olderErrors]) if (key !== keep) olderErrors.delete(key);
  if (!keep) return;
  if (loadErrors.has(keep)) { loadErrors.delete(keep); activate(); return; }
  if (!loaded.has(keep)) return; // still loading: activate() reads once more when that request is back
  const previous = messages.get(keep), known = new Map(previous);
  try {
    const list = await api(messagesPath(cur), 'GET', undefined, true);
    const stale = () => sequence !== resyncSequence || activeKey !== keep || messages.get(keep) !== previous;
    if (stale()) return;
    // Older pages the reader had loaded are read again, so they stay with their cards up to date. A short page is the
    // whole chat (a cleared one too); a failed read keeps the old list.
    let rows = list, more = list.length === PAGE;
    const oldest = oldestId([...known.values()]), from = oldestId(list);
    if (more && oldest < from) {
      const older = await pagesBackTo(cur, from, oldest);
      if (stale()) return;
      const kept = older.rows.filter(message => message.id >= oldest);
      rows = [...kept, ...list]; more = older.more || kept.length < older.rows.length;
    }
    const next = new Map(rows.map(message => [message.id, message]));
    // The list was read before the live stream may have delivered a message (the first open resyncs right after the page
    // loaded, exactly when an Orbi answers): a message that arrived while the list was on its way is newer than the list.
    for (const [id, message] of previous || []) if (known.get(id) !== message) next.set(id, message);
    messages.set(keep, next); confirmSends(keep, rows);
    hasMore.set(keep, more); olderErrors.delete(keep);
    resyncDelay = RESYNC_RETRY_MS;
    render(); watchConnectCards();
  } catch {
    if (sequence !== resyncSequence) return;
    // What was missed is still missing: read once more, or with the next opening when another chat is shown by then.
    resyncTimer = setTimeout(() => {
      if (activeKey === keep) resyncChat(); else { loaded.delete(keep); messages.delete(keep); }
    }, resyncDelay);
    resyncDelay = Math.min(resyncDelay * 2, REOPEN_MAX_MS);
  }
}
window.addEventListener('orbit:resync', () => resyncChat());

/** Another window saved drafts: take them over. The composer follows unless the user is typing in it right now. */
function adoptDrafts() {
  const input = $('#chatInput'), follow = activeKey && input.value === (drafts.get(activeKey) || '') && !(document.hasFocus() && document.activeElement === input);
  drafts.clear();
  for (const [key, text] of loadDrafts()) drafts.set(key, text);
  if (follow && input.value !== (drafts.get(activeKey) || '')) { input.value = drafts.get(activeKey) || ''; resizeInput(); renderMarked(); renderComposer(); }
}
/** Another window changed one of its sends: gone means delivered or discarded there, a new value brings its error text.
 *  A send this window is making or editing itself stays as it is. */
function adoptSend(clientId, value) {
  for (const [key, items] of outbox) {
    const item = items.find(entry => entry.body.clientId === clientId);
    if (!item || item.sending || item.editing) continue;
    if (value == null) { const rest = items.filter(entry => entry !== item); if (rest.length) outbox.set(key, rest); else outbox.delete(key); }
    else try { item.error = JSON.parse(value).error; } catch { return; }
    if (key === activeKey) render();
    return;
  }
}
/** Files another window attached, sent or removed follow here too: this window saves its whole list, so one it does not know
 *  would vanish there, and removing the chip of a sent file would delete it. Never saves, or the windows would answer each other. */
function adoptFiles(oldValue) {
  const now = loadFiles(), before = loadFiles({ getItem: () => oldValue });
  for (const key of new Set([...before.keys(), ...now.keys()])) {
    if (editingSend(key)) continue;
    const list = attachments.get(key) || [], had = before.get(key) || [], stored = now.get(key) || [];
    const kept = new Set(stored.map(file => file.id)), known = new Set([...had, ...list].map(file => file.id));
    const gone = new Set(had.map(file => file.id).filter(id => !kept.has(id)));
    const added = stored.filter(file => !known.has(file.id)).map(file => ({ ...file, localId: crypto.randomUUID() }));
    if (!added.length && !list.some(file => gone.has(file.id))) continue;
    list.splice(0, list.length, ...list.filter(file => !gone.has(file.id)), ...added); // in place: running uploads push into it
    attachments.set(key, list);
    if (key === activeKey) { renderAttachments(); renderComposer(); }
  }
}
window.addEventListener('storage', event => {
  if (event.key === DRAFTS_KEY) adoptDrafts();
  else if (event.key === FILES_KEY) adoptFiles(event.oldValue);
  else if (event.key?.startsWith(OUTBOX)) adoptSend(event.key.slice(OUTBOX.length), event.newValue);
});

/** True when a change of the store shows nowhere in the open chat: another Orbi works, stops or got a message, or the chat's own
 *  Orbi reports its next step (updateLive writes that into its line). Drawing the feed anew for it would only take away the text
 *  the user has just marked. */
function changedElsewhere(state, previous) {
  const cur = current(), ours = cur?.type === 'group' ? cur.chat.members : [cur?.chat.id];
  const differ = (a, b) => [...new Set([...Object.keys(a), ...Object.keys(b)])].filter(key => a[key] !== b[key]);
  const face = bot => `${bot.name}|${JSON.stringify(lookOf(bot))}`; // all a chat shows of an Orbi that is not in it
  const quiet = (list, same) => state[list] === previous[list] || state[list].length === previous[list].length
    && state[list].every((item, i) => item === previous[list][i] || item.id === previous[list][i].id && same(item, previous[list][i]));
  return !!cur && differ(state, previous).every(key => ['bots', 'groups', 'current'].includes(key))
    && quiet('bots', (a, b) => (ours.includes(a.id) ? differ(a, b).every(key => key === 'status') : face(a) === face(b)))
    && quiet('groups', a => !(cur.type === 'group' && cur.chat.id === a.id));
}

build();
store.subscribe((state, previous) => {
  const before = previous.current && keyOf(previous.currentType, previous.current.id), after = state.current && keyOf(state.currentType, state.current.id);
  if (before !== after || !activeKey && after) activate();
  else if (!changedElsewhere(state, previous)) scheduleRender();
});
onServerEvent(onEvent);
activate();
loadConnectedPlugins();
