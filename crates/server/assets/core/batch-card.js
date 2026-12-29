// The batch approval card (ADR 34, "Sammelkarte"): several actions on one card, each one ticked or
// not, the questions of the same task below, and one click that decides all of it. It uses the shell,
// buttons and tokens of the question card (core/approval-card.css); its own parts are in
// core/batch-card.css.
//
//   card:  { approvalId, status: 'pending'|'allowed'|'denied'|'closed'|'expired',
//            items: [{ n, reason, text, detail, folder?, account?, why?, rule?, overwrite?, status }],
//            questions: [a stored question card: question, options, descriptions?, multi?, allowCustom?,
//                        allowSkip?, recommended?; answered: picked | answer | skipped | confirmed] }
//   state: what this window has ticked and typed; it outlives a re-render (createBatchState).
//
// batchCardHtml renders; batchEvent answers a DOM event of the card; syncBatchCard updates the buttons
// without a re-render (focus and typed text stay); mountBatchCard wires all of it for a standalone card.
// Only clicks decide: Enter never sends.
import { esc } from './ui.js';
import { svg } from './icons.js';
import { serverText, t } from './i18n.js';
import { deletionTitle, readableDetail } from './approval-text.js';

const REASONS = () => ({
  loeschen: ['trash', t('Endgültig löschen', 'Delete for good')],
  nachricht: ['send', t('In deinem Namen senden', 'Send in your name')],
  veroeffentlichen: ['globe', t('Veröffentlichen', 'Publish')],
  geheimnis: ['key', t('Zugangsdaten nutzen', 'Use login details')],
  system: ['shield', t('Systemeinstellung ändern', 'Change system settings')],
  dauerhaft: ['settings', t('Dauerhaft ändern', 'Change for good')],
  kalender: ['calendar', t('Kalender lesen', 'Read calendar')],
  privat: ['shield', t('Private Daten lesen', 'Read private data')],
});
const kindOf = item => item.overwrite ? ['pen', t('Überschreiben', 'Overwrite')] : REASONS()[item.reason] || ['shield', t('Freigabe', 'Approval')];
/** Escaped, with a place to break after "/" and before "@": a path or an address breaks between its parts. */
const breakable = text => String(text ?? '').split(/(?<=\/)|(?=@)/).map(esc).join('<wbr>');
/** A step that loses something: its mark is red, and so is the button that allows it. */
const isLoss = item => item.reason === 'loeschen' || !!item.overwrite;
/** What deletes, publishes or sends, or has a shortened line, shows its details unfolded while it is asked. */
const isLoud = item => isLoss(item) || item.reason === 'veroeffentlichen' || item.reason === 'nachricht' || String(item.text).includes('…');
/** Where it runs and with which account: the server's own fields, never part of the command text. */
const places = item => [[t('Ordner', 'Folder'), item.folder], [t('Konto', 'Account'), item.account]]
  .filter(([, value]) => value).map(([label, value]) => `${esc(label)}: ${breakable(value)}`).join(' · ');

export const createBatchState = () => ({ off: new Set(), answers: {}, open: new Set(), shut: new Set(), sending: false, chosen: '' });

const isConfirmation = question => !question.options?.length && !question.allowCustom;
const answerOf = (state, index) => state.answers[index] || { selected: [], custom: '' };
const isAnswered = (question, answer) => answer.selected.length > 0 || !!(question.allowCustom && answer.custom.trim());
/** Required questions without an answer: they block the allow button. */
export const openQuestions = (card, state) => (card.questions || []).filter((question, i) => question.allowSkip === false && !isAnswered(question, answerOf(state, i))).length;

const asked = card => card.items.filter(item => item.status === 'pending');
const ticked = (card, state) => asked(card).filter(item => !state.off.has(item.n));

/** The answers as the server takes them; an optional question without one is skipped. */
function answers(card, state) {
  return (card.questions || []).map((question, index) => {
    const { selected, custom } = answerOf(state, index), own = question.allowCustom ? custom.trim() : '';
    if (!isAnswered(question, answerOf(state, index))) return { question: index, skip: true };
    if (isConfirmation(question)) return selected[0] === 0 ? { question: index, confirm: true } : { question: index, skip: true };
    if (question.multi) return { question: index, ...(selected.length ? { options: [...selected].sort((a, b) => a - b) } : {}), ...(own ? { text: own } : {}) };
    return own ? { question: index, text: own } : { question: index, option: selected[0] };
  });
}

/** The body of `POST approvals/{id}`; null while the click may not decide yet. */
export function batchSubmission(card, state, decision) {
  if (card.status !== 'pending' || state.sending) return null;
  if (decision === 'deny') return { decision: 'deny' };
  if (openQuestions(card, state)) return null;
  const reply = answers(card, state);
  return { decision: 'allow', items: ticked(card, state).map(item => item.n), ...(reply.length ? { answers: reply } : {}) };
}

/** The allow button: its words, whether it is red, whether it is blocked. */
export function allowButton(card, state) {
  const all = asked(card).length, on = ticked(card, state), open = openQuestions(card, state);
  if (open) return { label: open === 1 ? t('Noch 1 Frage offen', '1 question open') : t(`Noch ${open} Fragen offen`, `${open} questions open`), danger: false, disabled: true };
  const label = !on.length ? t('Nichts erlauben', 'Allow nothing')
    : on.length < all ? t(`${on.length} von ${all} erlauben`, `Allow ${on.length} of ${all}`)
      : all === 1 ? t('Erlauben', 'Allow') : t(`Alle ${all} erlauben`, `Allow all ${all}`);
  return { label, danger: on.some(isLoss), disabled: state.sending };
}

const STATE_WORD = () => ({ allowed: t('Erlaubt', 'Allowed'), denied: t('Abgelehnt', 'Denied'), used: t('Erledigt', 'Done'), ended: t('Nicht mehr gültig', 'No longer valid') });

function cardResult(card) {
  if (card.status === 'closed') return t('Geschlossen', 'Closed');
  if (card.status === 'expired') return t('Abgelaufen', 'Expired');
  const all = card.items.length, yes = card.items.filter(item => item.status !== 'denied').length;
  if (card.status === 'denied' || !yes) return t('Abgelehnt', 'Denied');
  if (card.items.every(item => item.status === 'denied' || item.status === 'ended')) return t('Nicht mehr gültig', 'No longer valid');
  return yes < all ? t(`${yes} von ${all} erlaubt`, `${yes} of ${all} allowed`) : t('Erlaubt', 'Allowed');
}

/** What the line says: a deletion names its files; the checked text of the server for everything else. */
const said = item => (item.sentence ? t(item.sentence.de, item.sentence.en) : deletionTitle(item.text, item.detail) || serverText(item.text));
// The text and the detail of a plain request are the same words: they stand there once.
const code = item => `<pre class="batch-card__code" tabindex="0">${esc([...new Set([item.sentence ? serverText(item.text) : '', readableDetail(item.detail)])].filter(Boolean).join('\n') || serverText(item.text))}</pre>`;
const detailsAttrs = (state, item, loud = false) => ` data-bc="detail" data-n="${item.n}"${loud ? ' data-loud' : ''}${(loud ? !state.shut.has(item.n) : state.open.has(item.n)) ? ' open' : ''}`;

/** An open action: what it does, where, why, the tick; the whole command below it. */
function itemHtml(state, item, id) {
  const [icon, kind] = kindOf(item);
  const textId = `${id}-t${item.n}`, whyId = `${id}-w${item.n}`, placeId = `${id}-p${item.n}`;
  const place = places(item);
  const off = state.off.has(item.n), why = item.why || item.rule;
  const files = item.sentence && item.reason === 'loeschen' ? deletionTitle(item.text, item.detail) : '';
  const rule = item.rule ? `<span class="batch-card__meta">${t('Deine Regel: zuerst fragen', 'Your rule: ask first')}</span>` : '';
  const mark = `<span class="batch-card__mark"${isLoss(item) ? ' data-loss' : ''} title="${esc(kind)}">${svg(icon, 16)}<span class="batch-card__sr">${esc(kind)}: </span></span>`;
  const texts = `<span class="batch-card__texts"><span class="batch-card__text" id="${textId}">${breakable(said(item))}</span>${files ? `<span class="batch-card__meta">${breakable(files)}</span>` : ''}${why ? `<span class="batch-card__why" id="${whyId}">${item.why ? esc(item.why) : ''}${rule}</span>` : ''}${place ? `<span class="batch-card__meta" id="${placeId}">${place}</span>` : ''}</span>`;
  const described = [why ? whyId : '', place ? placeId : ''].filter(Boolean).join(' ');
  const tick = `<input class="batch-card__check" type="checkbox" data-bc="item" data-n="${item.n}" aria-labelledby="${textId}"${described ? ` aria-describedby="${described}"` : ''}${off ? '' : ' checked'}${state.sending ? ' disabled' : ''}>`;
  const detail = item.sentence || (item.detail && item.detail !== item.text)
    ? `<details class="batch-card__details chat-details"${detailsAttrs(state, item, isLoud(item))}><summary aria-describedby="${textId}">${t('Details', 'Details')}${svg('chevd', 14)}</summary>${code(item)}</details>` : '';
  return `<li class="batch-card__item"${off ? ' data-off' : ''}><label class="batch-card__row">${mark}${texts}${tick}</label>${detail}</li>`;
}

/** A decided action: one quiet line; a tap shows all of it. */
function lineHtml(state, item) {
  const [icon, kind] = kindOf(item);
  // An unanswered item of a closed card says nothing: the card's own word covers it.
  const word = STATE_WORD()[item.status] || '';
  const off = item.status === 'denied' || item.status === 'ended';
  return `<li class="batch-card__item"${off ? ' data-off' : ''}><details class="batch-card__line chat-details"${detailsAttrs(state, item)}>`
    + `<summary><span class="batch-card__mark" title="${esc(kind)}">${svg(icon, 16)}<span class="batch-card__sr">${esc(kind)}: </span></span>`
    + `${word ? `<span class="batch-card__state" data-status="${esc(item.status)}">${esc(word)}</span><span aria-hidden="true">·</span>` : ''}`
    + `<span class="batch-card__text">${esc(said(item))}</span></summary>${places(item) ? `<span class="batch-card__meta">${places(item)}</span>` : ''}${code(item)}</details></li>`;
}

/** What was answered to a sent question, as plain text ('' for a card closed without answers). */
function sentAnswer(question) {
  if (question.confirmed) return t('Ja', 'Yes');
  if (question.skipped) return isConfirmation(question) ? t('Nein', 'No') : t('Übersprungen', 'Skipped');
  const picked = question.picked == null ? [] : [question.picked].flat().map(i => question.options?.[i]);
  return [...picked, ...(question.answer ? [question.answer] : [])].filter(Boolean).join(', ');
}

function questionHtml(card, state, question, index, id) {
  const open = card.status === 'pending', titleId = `${id}-q${index}`;
  if (!open) {
    const answer = sentAnswer(question);
    return answer ? `<li class="batch-card__answer"><span class="batch-card__why">${esc(question.question)}</span><span class="batch-card__given">${question.skipped && !isConfirmation(question) ? '' : `<span class="batch-card__given-mark">${svg('check', 12)}</span>`}<span class="batch-card__text">${esc(answer)}</span></span></li>` : '';
  }
  const answer = answerOf(state, index), confirm = isConfirmation(question);
  const options = confirm ? [t('Ja', 'Yes'), t('Nein', 'No')] : question.options || [];
  const described = !!question.descriptions?.some(Boolean);
  const choices = options.map((label, i) => {
    const description = question.descriptions?.[i] || '';
    return `<label class="batch-card__choice"><input type="${question.multi ? 'checkbox' : 'radio'}" name="${titleId}" data-bc="pick" data-question="${index}" data-option="${i}"${answer.selected.includes(i) ? ' checked' : ''}${state.sending ? ' disabled' : ''}><span class="batch-card__choice-label">${esc(label)}${description ? `<span class="batch-card__why">${esc(description)}</span>` : ''}</span></label>`;
  }).join('');
  const custom = question.allowCustom
    ? `<input class="batch-card__custom" type="text" data-bc="custom" data-question="${index}" data-keep="batch:${id}:${index}" maxlength="10000" autocomplete="off" aria-labelledby="${titleId}" placeholder="${esc(options.length ? t('Etwas anderes …', 'Something else…') : t('Deine Antwort …', 'Your answer…'))}" value="${esc(answer.custom)}"${state.sending ? ' disabled' : ''}>` : '';
  const need = question.allowSkip === false ? `<span class="batch-card__need">${t('Pflicht', 'Required')}</span>` : '';
  return `<li class="batch-card__question"><p class="batch-card__ask" id="${titleId}">${esc(question.question)}${need ? ` ${need}` : ''}</p>`
    + (choices ? `<div class="batch-card__choices"${described ? ' data-stacked' : ''} role="${question.multi ? 'group' : 'radiogroup'}" aria-labelledby="${titleId}">${choices}</div>` : '')
    + `${custom}</li>`;
}

/** The card's markup. options: { name: the Orbi's name, id: prefix of the element ids, attrs: on the root }. */
export function batchCardHtml(card, state, options = {}) {
  const id = esc(options.id || `bc${card.approvalId}`), open = card.status === 'pending';
  const name = options.name || t('Der Orbi', 'The Orbi'), n = card.items.length;
  const title = !open ? t(`${esc(name)} hat gefragt`, `${esc(name)} asked`) : n === 1
    ? t(`${esc(name)} braucht dein Okay`, `${esc(name)} needs your okay`)
    : t(`${esc(name)} braucht dein Okay für ${n} Dinge`, `${esc(name)} needs your okay for ${n} things`);
  const items = card.items.map(item => (open ? itemHtml(state, item, id) : lineHtml(state, item))).join('');
  const questions = (card.questions || []).map((question, i) => questionHtml(card, state, question, i, id)).join('');
  let footer = '', result = '';
  if (open) {
    const allow = allowButton(card, state);
    footer = `<div class="approval-card__footer"><div class="approval-card__actions"><button class="btn quiet" type="button" data-bc="deny"${state.sending ? ' disabled' : ''}${state.sending && state.chosen === 'deny' ? ' data-chosen' : ''}>${t('Ablehnen', 'Deny')}</button><button class="btn ${allow.danger ? 'danger' : 'primary'}" type="button" data-bc="allow"${allow.disabled ? ' disabled' : ''}${state.sending && state.chosen === 'allow' ? ' data-chosen' : ''}>${esc(allow.label)}</button></div></div>`;
  } else {
    result = `<span aria-hidden="true">·</span><span class="batch-card__result">${esc(cardResult(card))}</span>`;
  }
  return `<div class="approval-card batch-card" role="group" aria-labelledby="${id}-title" data-batch="${esc(card.approvalId)}"${open ? '' : ' data-done'}${open && state.sending && state.chosen ? ' data-deciding' : ''}${options.attrs || ''}>`
    + `<div class="approval-card__header"><div class="approval-card__title" id="${id}-title">${title}</div>${result}</div>`
    + `<ul class="batch-card__items">${items}</ul>`
    + (questions ? `<ul class="batch-card__questions">${questions}</ul>` : '')
    + `${footer}</div>`;
}

/**
 * One DOM event of a card → 'sync' (ticks or text changed: call syncBatchCard), { submit } or null.
 * Handles change, input, click, toggle and keydown.
 */
export function batchEvent(event, card, state) {
  const el = event.target.closest?.('[data-bc]');
  if (!el) return null;
  const what = el.dataset.bc;
  if (event.type === 'toggle' && what === 'detail') {
    const n = Number(el.dataset.n);
    if (el.dataset.loud !== undefined) state.shut[el.open ? 'delete' : 'add'](n);
    else state.open[el.open ? 'add' : 'delete'](n);
    return null;
  }
  if (event.type === 'keydown') {
    if (event.key === 'Enter' && (what === 'allow' || what === 'deny')) event.preventDefault(); // Space and clicks decide
    return null;
  }
  if (card.status !== 'pending' || state.sending) return null;
  if (event.type === 'change' && what === 'item') {
    state.off[el.checked ? 'delete' : 'add'](Number(el.dataset.n));
    return 'sync';
  }
  if ((event.type === 'change' && what === 'pick') || (event.type === 'input' && what === 'custom')) {
    const index = Number(el.dataset.question), question = card.questions[index], answer = { ...answerOf(state, index) };
    if (what === 'custom') {
      answer.custom = el.value;
      if (!question.multi && el.value) answer.selected = []; // one answer: typing clears the pick
    } else {
      const option = Number(el.dataset.option);
      answer.selected = !question.multi ? [option] : el.checked ? [...answer.selected, option] : answer.selected.filter(i => i !== option);
      if (!question.multi) answer.custom = '';
    }
    state.answers[index] = answer;
    return 'sync';
  }
  if (event.type === 'click' && (what === 'allow' || what === 'deny')) {
    const submit = batchSubmission(card, state, what);
    if (submit) state.chosen = what;
    return submit ? { submit } : null;
  }
  return null;
}

/** Brings a rendered card up to date with the state, without a re-render. */
export function syncBatchCard(root, card, state) {
  for (const input of root.querySelectorAll('[data-bc="item"]')) input.closest('.batch-card__item').toggleAttribute('data-off', !input.checked);
  for (const input of root.querySelectorAll('[data-bc="pick"]')) input.checked = answerOf(state, Number(input.dataset.question)).selected.includes(Number(input.dataset.option));
  for (const input of root.querySelectorAll('[data-bc="custom"]')) {
    const value = answerOf(state, Number(input.dataset.question)).custom;
    if (input.value !== value) input.value = value;
  }
  const button = root.querySelector('[data-bc="allow"]');
  if (!button) return;
  const allow = allowButton(card, state);
  button.textContent = allow.label;
  button.disabled = allow.disabled;
  button.classList.toggle('danger', allow.danger);
  button.classList.toggle('primary', !allow.danger);
}

/**
 * A card on its own (the gallery, tests). `onDecide(body)` sends the click; while its promise runs
 * the card is locked, and it opens again if it fails. `update(card)` shows a newer card, for
 * example the one another window decided.
 */
export function mountBatchCard(host, { card: first, name, id, onDecide } = {}) {
  let card = first;
  const state = createBatchState();
  const render = () => { host.innerHTML = batchCardHtml(card, state, { name, id }); };
  const handle = event => {
    const out = batchEvent(event, card, state);
    if (out === 'sync') syncBatchCard(host, card, state);
    else if (out?.submit) {
      state.sending = true;
      render();
      Promise.resolve(onDecide?.(out.submit)).then(
        () => { state.sending = false; if (card.status === 'pending') render(); },
        () => { state.sending = false; render(); },
      );
    }
  };
  for (const type of ['change', 'input', 'click', 'keydown']) host.addEventListener(type, handle);
  host.addEventListener('toggle', handle, true); // toggle does not bubble
  render();
  return {
    state,
    update(next) { card = next; state.sending = false; render(); },
  };
}
