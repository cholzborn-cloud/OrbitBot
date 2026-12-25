import { afterEach, describe, expect, it } from 'vitest';
import { approvalCardHtml, createState, keyAction, mountApprovalCard, normalizeQuestions, optionOf, reduce, result } from '../../../crates/server/assets/core/approval-card.js';

afterEach(() => { document.body.innerHTML = ''; });

const QS = normalizeQuestions([
  { id: 'where', title: 'Wohin?', options: ['Ostsee', { label: 'Harz', description: 'Wandern' }] },
  { id: 'what', title: 'Was?', options: ['Wandern', 'Museum', 'Essen'], selectionMode: 'multiple', allowCustom: true },
  { id: 'tickets', title: 'Tickets suchen?' },
]);
const run = (state, ...actions) => actions.reduce((out, action) => reduce(QS, out.state, action), { state });

describe('THE question card (HeroUI Pro Approval Card anatomy)', () => {
  it('normalizes strings, objects, multi and the defaults', () => {
    expect(QS[0]).toMatchObject({ selectionMode: 'single', allowCustom: false, allowSkip: true, options: [{ id: '0', label: 'Ostsee', description: '' }, { id: '1', label: 'Harz', description: 'Wandern' }] });
    expect(normalizeQuestions([{ question: 'Alt?', options: Array.from({ length: 12 }, (_, i) => `O${i}`), multi: true }])[0]).toMatchObject({ title: 'Alt?', selectionMode: 'multiple' });
    expect(normalizeQuestions([{ title: 'x', options: Array.from({ length: 12 }, (_, i) => `O${i}`) }])[0].options).toHaveLength(9);
  });

  it('Continue waits for an answer; a confirmation always continues and answers with selected: []', () => {
    let out = run(createState(), { type: 'continue' });
    expect(out.state.step).toBe(0);
    out = run(out.state, { type: 'pick', index: 1 }, { type: 'continue' });
    expect(out.state.step).toBe(1);
    out = run(out.state, { type: 'pick', index: 0 }, { type: 'pick', index: 2 }, { type: 'pick', index: 0 }, { type: 'custom', text: '  Sauna ' }, { type: 'continue' });
    expect(out.state.value.what).toEqual({ selected: ['2'], custom: '  Sauna ' });
    out = reduce(QS, out.state, { type: 'continue' });
    expect(out.submit).toEqual({ answers: { where: { selected: ['1'] }, what: { selected: ['2'], custom: 'Sauna' }, tickets: { selected: [] } }, skipped: [] });
    expect(out.state.sent).toBe(true);
  });

  it('single mode: typing clears the radio and a radio clears the text', () => {
    const one = normalizeQuestions([{ id: 'a', title: 'A?', options: ['x', 'y'], allowCustom: true }]);
    let state = reduce(one, createState(), { type: 'pick', index: 0 }).state;
    state = reduce(one, state, { type: 'custom', text: 'z' }).state;
    expect(state.value.a).toEqual({ selected: [], custom: 'z' });
    state = reduce(one, state, { type: 'pick', index: 1 }).state;
    expect(state.value.a).toEqual({ selected: ['1'] });
  });

  it('Skip clears the answer, reports the id and sends on the last question; allowSkip:false hides it', () => {
    let out = run(createState(), { type: 'pick', index: 0 }, { type: 'skip' });
    expect(out.skipped).toBe('where');
    expect(out.state.value.where).toBeUndefined();
    out = run(out.state, { type: 'skip' }, { type: 'skip' });
    expect(out.submit).toEqual({ answers: {}, skipped: ['where', 'what', 'tickets'] });
    const strict = normalizeQuestions([{ id: 'p', title: 'P?', options: ['a', 'b'], allowSkip: false }]);
    expect(reduce(strict, createState(), { type: 'skip' }).state.step).toBe(0);
    expect(approvalCardHtml(strict, createState())).not.toContain('approval-card__skip');
  });

  it('result() keeps only answered questions, the rest in order', () => {
    expect(result(QS, { what: { selected: [], custom: '  ' }, tickets: { selected: [] } })).toEqual({ answers: { tickets: { selected: [] } }, skipped: ['where', 'what'] });
  });

  it('renders the documented parts, states and labels', () => {
    document.body.innerHTML = approvalCardHtml(QS, { ...createState(), step: 2, value: { where: { selected: ['0'] } } }, { id: 't', dismissable: true });
    const root = document.querySelector('.approval-card');
    for (const part of ['header', 'title', 'dismiss', 'footer', 'steps', 'step-count', 'skipped-count', 'actions', 'skip', 'continue']) expect(root.querySelector(`.approval-card__${part}`), part).not.toBeNull();
    expect(root.querySelector('.approval-card__content')).toBeNull(); // a confirmation has no options
    const steps = [...root.querySelectorAll('.approval-card__step')];
    expect(steps.map(step => [step.hasAttribute('data-current'), step.hasAttribute('data-answered')])).toEqual([[false, true], [false, false], [true, false]]);
    expect(root.querySelector('.approval-card__skipped-count').hasAttribute('data-last-step')).toBe(true);
    expect(root.querySelector('.approval-card__skipped-count').textContent).toBe('1 übersprungen');
    expect(root.querySelector('.approval-card__continue').textContent).toBe('Ja');
    expect(root.querySelector('.approval-card__step-count').textContent).toContain('3/3');
  });

  it('shows at most maxVisible dots, smaller at the window edges', () => {
    const many = normalizeQuestions(Array.from({ length: 10 }, (_, i) => ({ id: `q${i}`, title: `Q${i}`, options: ['a', 'b'] })));
    document.body.innerHTML = approvalCardHtml(many, { ...createState(), step: 5 });
    const steps = [...document.querySelectorAll('.approval-card__step')];
    expect(steps.filter(step => !step.hasAttribute('data-hidden'))).toHaveLength(7);
    expect(steps.filter(step => step.hasAttribute('data-edge'))).toHaveLength(2);
  });

  it('maps the documented keys: 1-9 pick, Enter and Cmd+Enter continue only when ready, arrows move between steps', () => {
    document.body.innerHTML = approvalCardHtml(QS, createState());
    const option = document.querySelector('.approval-card__option-content'), step = document.querySelector('.approval-card__step');
    const key = (target, key, extra = {}) => keyAction({ key, target, isComposing: false, defaultPrevented: false, metaKey: false, ctrlKey: false, altKey: false, ...extra }, QS, createState());
    expect(key(option, '2')).toEqual({ type: 'pick', index: 1 });
    expect(key(option, '7')).toBeNull();
    expect(key(option, 'Enter')).toEqual({ type: 'none' }); // not answered yet: Enter does nothing
    expect(key(option, 'Enter', { metaKey: true })).toBeNull();
    expect(key(step, 'ArrowRight')).toEqual({ type: 'step', index: 1 });
    expect(key(option, 'Enter', { isComposing: true })).toBeNull();
    expect(key(option, 'Enter', { keyCode: 229 })).toBeNull(); // WebKit: the input method has just taken this Enter
    const ready = keyAction({ key: 'Enter', target: option, metaKey: true }, QS, { ...createState(), value: { where: { selected: ['0'] } } });
    expect(ready).toEqual({ type: 'continue' });
  });

  it('a mounted card answers clicks and calls onSubmit with the documented result', () => {
    const root = document.createElement('div'); document.body.append(root);
    let sent = null, dismissed = false;
    mountApprovalCard(root, { questions: [{ id: 'a', title: 'A?', options: ['x', 'y'] }], onSubmit: value => { sent = value; }, onDismiss: () => { dismissed = true; } });
    root.querySelectorAll('.approval-card__option-content')[1].click();
    expect(root.querySelector('.approval-card__option-content[aria-checked="true"]').dataset.index).toBe('1');
    root.querySelector('.approval-card__continue').click();
    expect(sent).toEqual({ answers: { a: { selected: ['1'] } }, skipped: [] });
    expect(root.querySelector('.approval-card').hasAttribute('data-sent')).toBe(true);
    expect(root.querySelector('.approval-card__dismiss')).toBeNull();
    expect(dismissed).toBe(false);
  });
});

describe('recommended option', () => {
  it('marks the option by index and strips an old label suffix', () => {
    expect(optionOf('Ja', 0, 0)).toMatchObject({ label: 'Ja', recommended: true });
    expect(optionOf('Nein', 1, 0)).toMatchObject({ label: 'Nein', recommended: false });
    expect(optionOf('Ja (Empfehlung)', 1, null)).toMatchObject({ label: 'Ja', recommended: true });
    expect(optionOf('Yes (Recommended)', 0)).toMatchObject({ label: 'Yes', recommended: true });
  });
  it('lets a set index decide alone, the suffix is only cut off', () => {
    expect(optionOf('Rot', 0, 0)).toMatchObject({ label: 'Rot', recommended: true });
    expect(optionOf('Blau (Empfehlung)', 1, 0)).toMatchObject({ label: 'Blau', recommended: false });
  });
  it('renders the quiet Empfohlen mark only on that option', () => {
    const html = approvalCardHtml(normalizeQuestions([{ id: 'q', title: 'Wohin?', options: [optionOf('A', 0, 1), optionOf('B', 1, 1)] }]), { ...createState() }, { id: 'x' });
    expect(html.match(/approval-card__option-tag/g)).toHaveLength(1);
    expect(html.indexOf('approval-card__option-tag')).toBeGreaterThan(html.indexOf('>B<'));
  });
});

describe('a sent card of several questions', () => {
  it('shows every question with its answer', () => {
    const value = { where: { selected: ['1'] }, what: { selected: ['0', '2'], custom: 'Baden' } };
    document.body.innerHTML = approvalCardHtml(QS, { ...createState(), sent: true, value }, { id: 's', done: '<span class="chat-result">Beantwortet</span>' });
    const items = [...document.querySelectorAll('.approval-card__summary-item')];
    expect(items.map(item => item.querySelector('.approval-card__summary-question').textContent)).toEqual(['Wohin?', 'Was?', 'Tickets suchen?']);
    expect(items.map(item => item.querySelector('.approval-card__summary-answer').textContent)).toEqual(['Harz', 'Wandern, Essen, Baden', 'Nein']);
    expect(document.querySelector('.approval-card__step')).toBeNull(); // nothing hidden behind dots
    expect(document.querySelector('.chat-result').textContent).toBe('Beantwortet');
  });

  it('names a question without answer as the caller says', () => {
    document.body.innerHTML = approvalCardHtml(QS, { ...createState(), sent: true, value: { where: { selected: ['0'] }, tickets: { selected: [] } } }, { id: 's', noAnswer: () => 'Im Chat beantwortet' });
    expect([...document.querySelectorAll('.approval-card__summary-answer')].map(item => item.textContent)).toEqual(['Ostsee', 'Im Chat beantwortet', 'Ja']);
  });

  it('shows a skipped question as skipped and a yes/no question without yes as no', () => {
    document.body.innerHTML = approvalCardHtml(QS, { ...createState(), sent: true, value: { where: { selected: ['0'] } } }, { id: 's' });
    const answers = [...document.querySelectorAll('.approval-card__summary-answer')];
    expect(answers.map(item => item.textContent)).toEqual(['Ostsee', 'Übersprungen', 'Nein']);
    expect(answers.map(item => item.hasAttribute('data-skipped'))).toEqual([false, true, false]);
  });
});
