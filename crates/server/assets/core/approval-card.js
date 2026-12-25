// THE card for everything an Orbi asks the user: one question or several, single or multiple
// choice, a typed answer, or a plain yes/no confirmation. It follows the anatomy, props, states
// and keys of the HeroUI Pro Approval Card (heroui.pro/docs/react/components/approval-card),
// rebuilt as a plain ES module (ADR 3: no React, no Tailwind). Styles: core/approval-card.css.
//
//   questions: [{ id, title, options?: [{ id, label, description? }], selectionMode?: 'single'|'multiple',
//                 allowCustom?: false, allowSkip?: true }]
//   value:     { [questionId]: { selected: [optionId], custom? } }
//   result:    { answers: value (answered questions only, custom trimmed), skipped: [questionId] }
//
// approvalCardHtml(questions, state, options) renders; reduce(questions, state, action) answers a
// click or key; keyAction(event, …) maps the documented keys to an action; syncCard(root, …)
// updates a rendered card in place (no re-render while the user types); mountApprovalCard(root, …)
// wires all of it for a standalone card (the gallery). The chat (chat.js) wires the same functions
// into its feed. Risky actions never use this card: they go through `botctl approve` (ADR 12, 16).
import { closeButton, composing, esc } from './ui.js';
import { svg } from './icons.js';
import { t } from './i18n.js';

const SWAP_MS = 260; // a re-render inside this window after a question change replays the enter transition

// Old cards carry the recommendation in the label ("Ja (Empfehlung)"); show it as the mark instead.
const RECOMMENDED_SUFFIX = /\s*\((?:Empfehlung|Empfohlen|Recommended)\)\s*$/i;
/** One option of a stored question card. */
export const optionOf = (label, index, recommended) => {
  const text = String(label), suffix = RECOMMENDED_SUFFIX.test(text);
  // A set index decides alone (the suffix is only cut off); the suffix marks the option only without one.
  const marked = typeof recommended === 'number' ? recommended === index : suffix || [].concat(recommended ?? []).includes(index);
  return { id: String(index), label: suffix ? text.replace(RECOMMENDED_SUFFIX, '') : text, recommended: marked };
};
/** Questions in any accepted shape → the documented shape. Up to 9 options (keys 1 to 9). */
export function normalizeQuestions(list) {
  return (list || []).map((question, n) => ({
    id: String(question.id ?? n),
    title: String(question.title ?? question.question ?? ''),
    options: (question.options || []).slice(0, 9).map((option, i) => typeof option === 'string'
      ? { id: String(i), label: option, description: '' }
      : { id: String(option.id ?? i), label: String(option.label ?? ''), description: String(option.description ?? ''), ...(option.recommended ? { recommended: true } : {}) }),
    selectionMode: question.selectionMode === 'multiple' || question.multi === true ? 'multiple' : 'single',
    allowCustom: question.allowCustom === true,
    allowSkip: question.allowSkip !== false,
  }));
}

/** A question without options or typed answer asks for approval before one action. */
export const isConfirmation = question => !question.options.length && !question.allowCustom;
export function isAnswered(question, answer) {
  if (!answer) return false;
  if (isConfirmation(question)) return true;
  return answer.selected.length > 0 || !!String(answer.custom || '').trim();
}

export const createState = ({ defaultValue = {}, defaultStep = 0 } = {}) => ({ step: defaultStep, value: { ...defaultValue }, sent: false, swapAt: 0 });

/** What Send hands over: the answered questions (typed answer trimmed) and the ids of the rest, in order. */
export function result(questions, value) {
  const answers = {}, skipped = [];
  for (const question of questions) {
    const answer = value[question.id];
    if (!isAnswered(question, answer)) { skipped.push(question.id); continue; }
    const custom = String(answer.custom || '').trim();
    answers[question.id] = custom ? { selected: [...answer.selected], custom } : { selected: [...answer.selected] };
  }
  return { answers, skipped };
}

/**
 * One user action → the next state plus what happened. Actions: {type:'pick', index} (a radio or a
 * checkbox), {type:'custom', text}, {type:'continue'}, {type:'skip'}, {type:'step', index}, {type:'dismiss'}.
 * Returns { state, skipped?: questionId, submit?: result, dismiss?: true, moved?: true }.
 */
export function reduce(questions, state, action) {
  const question = questions[state.step];
  if (!question || (state.sent && action.type !== 'step')) return { state };
  const value = { ...state.value }, last = state.step === questions.length - 1;
  const answer = value[question.id] || { selected: [] };
  const go = (next, extra = {}) => ({ state: { ...state, value, step: next, swapAt: next === state.step ? state.swapAt : Date.now() }, moved: next !== state.step, ...extra });
  const send = (extra = {}) => ({ state: { ...state, value, sent: true }, submit: result(questions, value), ...extra });
  switch (action.type) {
    case 'pick': {
      const option = question.options[action.index];
      if (!option) return { state };
      if (question.selectionMode === 'multiple') {
        const selected = answer.selected.includes(option.id) ? answer.selected.filter(id => id !== option.id) : [...answer.selected, option.id];
        value[question.id] = { ...answer, selected: question.options.map(item => item.id).filter(id => selected.includes(id)) };
      } else value[question.id] = { selected: [option.id] }; // picking a radio clears the typed answer
      return { state: { ...state, value } };
    }
    case 'custom': {
      const text = String(action.text ?? '');
      value[question.id] = question.selectionMode === 'multiple' ? { selected: answer.selected, custom: text } : { selected: [], custom: text }; // typing clears the radio
      return { state: { ...state, value } };
    }
    case 'continue': {
      if (isConfirmation(question)) value[question.id] = { selected: [] };
      else if (!isAnswered(question, value[question.id])) return { state };
      return last ? send() : go(state.step + 1);
    }
    case 'skip': {
      if (!question.allowSkip) return { state };
      delete value[question.id];
      return last ? send({ skipped: question.id }) : go(state.step + 1, { skipped: question.id });
    }
    case 'step': return go(Math.max(0, Math.min(questions.length - 1, action.index)));
    case 'dismiss': return { state, dismiss: true };
    default: return { state };
  }
}

const textOf = element => element?.matches?.('input, textarea, [contenteditable="true"]');
/** The documented keys → an action, or null. The caller calls preventDefault for a returned action. */
export function keyAction(event, questions, state) {
  if (composing(event) || event.defaultPrevented || state.sent && !event.target.closest?.('.approval-card__step')) return null;
  const question = questions[state.step], target = event.target;
  if (!question) return null;
  const ready = isConfirmation(question) || isAnswered(question, state.value[question.id]);
  if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) return ready ? { type: 'continue' } : null;
  if (target.closest?.('.approval-card__step')) {
    const moves = { ArrowLeft: state.step - 1, ArrowUp: state.step - 1, ArrowRight: state.step + 1, ArrowDown: state.step + 1, Home: 0, End: questions.length - 1 };
    return event.key in moves ? { type: 'step', index: moves[event.key] } : null;
  }
  if (event.key === 'Enter' && (textOf(target) && target.classList.contains('approval-card__custom-input') || target.closest?.('.approval-card__option-content'))) {
    return ready ? { type: 'continue' } : { type: 'none' }; // Enter never also clicks the focused option
  }
  if (textOf(target) || event.metaKey || event.ctrlKey || event.altKey) return null;
  if (/^[1-9]$/.test(event.key) && question.options[Number(event.key) - 1]) return { type: 'pick', index: Number(event.key) - 1 };
  return null;
}

const DEFAULT_LABELS = () => ({
  continue: t('Weiter', 'Continue'), send: t('Senden', 'Send'), skip: t('Überspringen', 'Skip'),
  confirm: t('Ja', 'Yes'), decline: t('Nein', 'No'), other: t('Etwas anderes …', 'Something else…'), own: t('Deine Antwort …', 'Your answer…'),
  otherLabel: t('Andere Antwort', 'Other answer'), dismiss: t('Schließen', 'Dismiss'), questions: t('Fragen', 'Questions'),
  skipped: count => t(`${count} übersprungen`, `${count} skipped`), skippedOne: t('Übersprungen', 'Skipped'), answers: t('Deine Antworten', 'Your answers'),
  step: (number, answered) => answered ? t(`Frage ${number}, beantwortet`, `Question ${number}, answered`) : t(`Frage ${number}, nicht beantwortet`, `Question ${number}, not answered`),
  stepCount: (current, total) => t(`Frage ${current} von ${total}`, `Question ${current} of ${total}`),
});

/** The dots shown at once: a window of maxVisible that follows the current question. */
function stepWindow(count, step, maxVisible) {
  if (count <= maxVisible) return [0, count];
  const start = Math.max(0, Math.min(count - maxVisible, step - Math.floor(maxVisible / 2)));
  return [start, start + maxVisible];
}

/** The answer to one question as plain text ('' when it has none): option labels, the typed answer, or yes. */
export function answerText(question, answer, labels = DEFAULT_LABELS()) {
  if (!isAnswered(question, answer)) return '';
  if (isConfirmation(question)) return labels.confirm;
  const picked = question.options.filter(option => answer.selected.includes(option.id)).map(option => option.label);
  const custom = String(answer.custom || '').trim();
  return [...picked, ...(custom ? [custom] : [])].join(', ');
}

/** A sent card of several questions: every question with its answer underneath each other, a skipped one says so. */
function summaryHtml(questions, state, options, labels) {
  const id = esc(options.id || `ac${Math.random().toString(36).slice(2, 8)}`), titleId = `${id}-title`;
  const rows = questions.map(question => {
    const text = answerText(question, state.value[question.id], labels);
    // A yes/no question without "Ja" was answered "Nein" (its skip button says so), not skipped.
    const fallback = isConfirmation(question) ? labels.decline : labels.skippedOne;
    const none = text ? '' : (options.noAnswer ? options.noAnswer(question) : '') || fallback;
    const skipped = !text && none !== labels.decline;
    return `<li class="approval-card__summary-item"><span class="approval-card__summary-question">${options.title ? options.title(question) : esc(question.title)}</span><span class="approval-card__summary-answer"${skipped ? ' data-skipped' : ''}>${esc(text || none)}</span></li>`;
  }).join('');
  return `<div class="approval-card${options.className ? ` ${esc(options.className)}` : ''}" role="group" aria-labelledby="${titleId}" data-approval-card="${id}" data-variant="${esc(options.variant || 'default')}" data-sent data-summary${options.attrs || ''}>`
    + `<div class="approval-card__header">${options.lead || ''}<div class="approval-card__title" id="${titleId}">${esc(labels.answers)}</div></div>`
    + `<div class="approval-card__content"><ol class="approval-card__summary">${rows}</ol></div>`
    + `<div class="approval-card__footer">${options.done || ''}</div></div>`;
}

/**
 * The card's markup. options: { id, variant: 'default'|'secondary'|'tertiary'|'transparent', dismissable,
 * maxVisible: 7, labels, title: question => html (default: escaped), lead: html before the title,
 * done: html shown instead of the actions once the set was sent, className, attrs (root), customAttrs: question => attrs,
 * noAnswer: question => text for a sent question without an answer (default "Übersprungen", "Nein" for a yes/no question) }.
 * A sent card of several questions shows all of them with their answers at once (summaryHtml), not one by one.
 */
export function approvalCardHtml(questionsIn, state, options = {}) {
  const questions = normalizeQuestions(questionsIn), labels = { ...DEFAULT_LABELS(), ...options.labels };
  const step = Math.max(0, Math.min(questions.length - 1, state.step)), question = questions[step];
  if (!question) return '';
  if (state.sent && questions.length > 1) return summaryHtml(questions, state, options, labels);
  const id = esc(options.id || `ac${Math.random().toString(36).slice(2, 8)}`), titleId = `${id}-title`;
  const single = questions.length === 1, last = step === questions.length - 1, sent = !!state.sent;
  const swapped = Date.now() - (state.swapAt || 0) < SWAP_MS ? ' data-swapped' : '';
  const answer = state.value[question.id], confirmation = isConfirmation(question), ready = confirmation || isAnswered(question, answer);
  const multiple = question.selectionMode === 'multiple', role = multiple ? 'checkbox' : 'radio';
  const title = options.title ? options.title(question) : esc(question.title);
  const dismiss = options.dismissable && !sent ? closeButton({ label: labels.dismiss, className: 'on-card approval-card__dismiss', attrs: 'data-ac="dismiss"' }) : '';
  const rows = question.options.map((option, index) => {
    const on = !!answer?.selected.includes(option.id);
    return `<div class="approval-card__option"${on ? ' data-selected' : ''}><button type="button" class="approval-card__option-content" role="${role}" aria-checked="${on}" data-ac="pick" data-index="${index}"${sent ? ' disabled' : ''}><span class="approval-card__option-control" aria-hidden="true"><span class="approval-card__option-key">${index < 26 ? String.fromCharCode(65 + index) : index + 1}</span>${svg('check', 12)}</span><span class="approval-card__option-line"><span class="approval-card__option-label">${esc(option.label)}</span>${option.recommended ? `<span class="approval-card__option-tag">${t('Empfohlen', 'Recommended')}</span>` : ''}</span>${option.description ? `<span class="approval-card__option-description">${esc(option.description)}</span>` : ''}</button></div>`;
  }).join('');
  const list = rows ? `<div class="approval-card__options" role="${multiple ? 'group' : 'radiogroup'}" aria-labelledby="${titleId}" data-mode="${multiple ? 'multiple' : 'single'}"><div class="approval-card__option-list">${rows}</div></div>` : '';
  const custom = question.allowCustom && (!sent || answer?.custom)
    ? `<input class="approval-card__custom-input" data-ac="custom" type="text" maxlength="10000" autocomplete="off" placeholder="${esc(rows ? labels.other : labels.own)}" aria-label="${esc(labels.otherLabel)}" value="${esc(answer?.custom || '')}"${sent ? ' disabled' : ''}${options.customAttrs ? options.customAttrs(question) : ''}>` : '';
  const steps = questions.length > 1 ? (() => {
    const [start, end] = stepWindow(questions.length, step, options.maxVisible || 7);
    return `<div class="approval-card__steps" role="tablist" aria-label="${esc(labels.questions)}">${questions.map((item, index) => {
      const answered = isAnswered(item, state.value[item.id]), hidden = index < start || index >= end;
      const edge = !hidden && ((index === start && start > 0) || (index === end - 1 && end < questions.length));
      return `<button type="button" role="tab" class="approval-card__step" data-ac="step" data-index="${index}" id="${id}-step-${index}" aria-controls="${id}-panel" aria-selected="${index === step}" tabindex="${index === step ? 0 : -1}" aria-label="${esc(labels.step(index + 1, answered))}"${index === step ? ` data-current${swapped}` : ''}${answered ? ' data-answered' : ''}${edge ? ' data-edge' : ''}${hidden ? ' data-hidden' : ''}></button>`;
    }).join('')}</div>`;
  })() : '';
  const count = questions.length > 1 ? `<div class="approval-card__step-count" aria-live="polite"><span aria-hidden="true"><span class="approval-card__step-count-current">${step + 1}</span>/${questions.length}</span><span class="approval-card__sr">${esc(labels.stepCount(step + 1, questions.length))}</span></div>` : '';
  const open = questions.filter((item, index) => index !== step && !isAnswered(item, state.value[item.id])).length;
  const skippedCount = single ? '' : `<div class="approval-card__skipped-count"${last ? ' data-last-step' : ''}${open ? '' : ' data-empty'}${swapped}>${esc(labels.skipped(open))}</div>`;
  const forward = confirmation ? labels.confirm : last ? labels.send : labels.continue, other = confirmation ? labels.confirm : last ? labels.continue : labels.send;
  const actions = sent ? (options.done || '') : `<div class="approval-card__actions">${question.allowSkip ? `<button type="button" class="btn quiet approval-card__skip" data-ac="skip">${esc(confirmation ? labels.decline : labels.skip)}</button>` : ''}<button type="button" class="btn primary approval-card__continue" data-ac="continue"${ready ? '' : ' disabled'}><span class="approval-card__continue-label" data-other="${esc(other)}"${swapped}>${esc(forward)}</span></button></div>`;
  const tab = steps ? ` role="tabpanel" aria-labelledby="${id}-step-${step}"` : '';
  return `<div class="approval-card${options.className ? ` ${esc(options.className)}` : ''}" role="group" aria-labelledby="${titleId}" data-approval-card="${id}" data-variant="${esc(options.variant || 'default')}" data-step="${step}"${sent ? ' data-sent' : ''}${options.attrs || ''}>`
    + `<div class="approval-card__header">${options.lead || ''}<div class="approval-card__title" id="${titleId}"${swapped}>${title}</div>${dismiss}</div>`
    + (list || custom ? `<div class="approval-card__content" id="${id}-panel"${tab}${swapped}>${list}${custom}</div>` : '')
    + `<div class="approval-card__footer">${steps}${count}${skippedCount}${actions}</div></div>`;
}

/** Updates a rendered card after a pick or typing, without re-rendering it (focus and caret stay). */
export function syncCard(root, questionsIn, state) {
  const questions = normalizeQuestions(questionsIn), question = questions[state.step];
  if (!root || !question) return;
  const answer = state.value[question.id];
  root.querySelectorAll('.approval-card__option-content').forEach(button => {
    const on = !!answer?.selected.includes(question.options[Number(button.dataset.index)]?.id);
    button.setAttribute('aria-checked', String(on)); button.parentElement.toggleAttribute('data-selected', on);
  });
  const input = root.querySelector('.approval-card__custom-input');
  if (input && document.activeElement !== input) input.value = answer?.custom || '';
  const go = root.querySelector('.approval-card__continue');
  if (go) go.disabled = !(isConfirmation(question) || isAnswered(question, answer));
  root.querySelectorAll('.approval-card__step').forEach(dot => dot.toggleAttribute('data-answered', isAnswered(questions[Number(dot.dataset.index)], state.value[questions[Number(dot.dataset.index)].id])));
}

/** After Continue or Skip: focus the next question's picked option, else its first one (never on first show). */
export function focusQuestion(root) {
  const target = root?.querySelector('.approval-card__option-content[aria-checked="true"]') || root?.querySelector('.approval-card__option-content, .approval-card__custom-input, .approval-card__continue');
  target?.focus({ preventScroll: true });
}

/** The action of a click inside a card, or null. */
export function clickAction(event) {
  const element = event.target.closest?.('[data-ac]');
  if (!element || element.disabled) return null;
  const type = element.dataset.ac;
  if (type === 'custom') return null; // typing is an input event
  return type === 'pick' || type === 'step' ? { type, index: Number(element.dataset.index) } : { type };
}

/**
 * A standalone card in `root` (the gallery). props: { questions, defaultValue, defaultStep, onChange,
 * onStepChange, onSubmit, onSkip, onDismiss, …approvalCardHtml options }. Returns { state (settable), reset }.
 */
export function mountApprovalCard(root, props) {
  const questions = normalizeQuestions(props.questions);
  let state = createState(props);
  const render = () => { root.innerHTML = approvalCardHtml(questions, state, { ...props, dismissable: !!props.onDismiss }); };
  const apply = action => {
    if (!action || action.type === 'none') return;
    const before = state, out = reduce(questions, state, action);
    state = out.state;
    if (out.skipped) props.onSkip?.(out.skipped);
    if (out.dismiss) props.onDismiss?.();
    if (state.value !== before.value) props.onChange?.(state.value);
    if (out.moved) props.onStepChange?.(state.step);
    if (out.submit) props.onSubmit?.(out.submit);
    if (out.moved || out.submit) { render(); if (action.type === 'step') root.querySelector('.approval-card__step[data-current]')?.focus(); else focusQuestion(root); }
    else syncCard(root, questions, state);
  };
  root.addEventListener('click', event => apply(clickAction(event)));
  root.addEventListener('input', event => { if (event.target.matches('.approval-card__custom-input')) apply({ type: 'custom', text: event.target.value }); });
  root.addEventListener('keydown', event => { const action = keyAction(event, questions, state); if (action) { event.preventDefault(); apply(action); } });
  render();
  return { get state() { return state; }, set state(next) { state = next; render(); }, reset() { state = createState(props); render(); } };
}
