import { afterEach, describe, expect, it, vi } from 'vitest';
import { userEvent } from 'vitest/browser';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/motion.css';
import '../../../crates/server/assets/core/batch-card.css';
import { allowButton, batchCardHtml, batchSubmission, createBatchState, mountBatchCard } from '../../../crates/server/assets/core/batch-card.js';

afterEach(() => { document.body.innerHTML = ''; delete document.documentElement.dataset.motion; });

const item = (n, reason, extra = {}) => ({ n, reason, text: `Aktion ${n}`, detail: `befehl ${n}`, why: `Grund ${n}`, rule: false, overwrite: false, status: 'pending', ...extra });
const card = (over = {}) => ({ approvalId: 7, status: 'pending', items: [item(1, 'loeschen'), item(2, 'nachricht'), item(3, 'veroeffentlichen')], questions: [], ...over });
const questions = [
  { question: 'Titel?', options: ['A', 'B'], allowCustom: true, allowSkip: false },
  { question: 'Welche?', options: ['X', 'Y', 'Z'], multi: true, allowCustom: false, allowSkip: true },
  { question: 'Leeren?', options: [], allowCustom: false, allowSkip: true },
];
function mount(data, onDecide = vi.fn()) {
  const host = document.body.appendChild(document.createElement('div'));
  return { host, onDecide, mounted: mountBatchCard(host, { card: data, name: 'Toni', onDecide }) };
}
const $ = selector => document.querySelector(selector);
const ticks = () => [...document.querySelectorAll('[data-bc="item"]')];
const allow = () => $('[data-bc="allow"]');

describe('the batch approval card', () => {
  it('ticks everything, names the button after what is left and turns red only for a loss', async () => {
    mount(card());
    expect($('.approval-card__title').textContent).toBe('Toni braucht dein Okay für 3 Dinge');
    expect(ticks().map(box => box.checked)).toEqual([true, true, true]);
    expect([allow().textContent, allow().className]).toEqual(['Alle 3 erlauben', 'btn danger']);
    await userEvent.click(ticks()[0]);
    expect([allow().textContent, allow().className]).toEqual(['2 von 3 erlauben', 'btn primary']);
    expect(ticks()[0].closest('li').hasAttribute('data-off')).toBe(true);
    await userEvent.click(ticks()[1]);
    await userEvent.click(ticks()[2]);
    expect(allow().textContent).toBe('Nichts erlauben');
    expect(allowButton(card({ items: [item(1, 'dauerhaft', { overwrite: true })] }), createBatchState())).toEqual({ label: 'Erlauben', danger: true, disabled: false });
  });

  it('names every kind of step the server asks for', () => {
    const reasons = ['loeschen', 'nachricht', 'veroeffentlichen', 'geheimnis', 'system', 'dauerhaft', 'kalender', 'privat'];
    mount(card({ items: reasons.map((reason, index) => item(index + 1, reason)) }));
    expect(document.body.textContent).toContain('Private Daten lesen');
    expect(document.body.textContent).not.toMatch(/Freigabe/);
  });

  it('sends the ticked positions, or a plain deny', async () => {
    const { onDecide } = mount(card(), vi.fn(() => new Promise(() => {})));
    await userEvent.click(ticks()[1]);
    await userEvent.click(allow());
    expect(onDecide).toHaveBeenCalledExactlyOnceWith({ decision: 'allow', items: [1, 3] });
    // Locked while the click is on its way: no second decision.
    expect([allow().disabled, $('[data-bc="deny"]').disabled, ticks()[0].disabled]).toEqual([true, true, true]);
    expect(batchSubmission(card(), createBatchState(), 'deny')).toEqual({ decision: 'deny' });
    expect(batchSubmission(card({ status: 'closed' }), createBatchState(), 'allow')).toBeNull();
  });

  it('opens again when sending fails and shows the card another window decided', async () => {
    const { mounted } = mount(card(), vi.fn(() => Promise.reject(new Error('409'))));
    await userEvent.click(ticks()[0]);
    await userEvent.click(allow());
    await vi.waitFor(() => expect(allow().disabled).toBe(false));
    expect(ticks()[0].checked).toBe(false); // the ticks survive
    mounted.update(card({ status: 'denied', items: [item(1, 'loeschen', { status: 'denied' })] }));
    expect($('[data-bc="allow"]')).toBeNull();
    expect($('.batch-card__result').textContent).toBe('Abgelehnt');
  });

  it('waits for a required question and answers each one', async () => {
    const { onDecide } = mount(card({ questions }));
    expect([allow().textContent, allow().disabled]).toEqual(['Noch 1 Frage offen', true]);
    await userEvent.fill($('[data-bc="custom"]'), 'Mein Titel');
    expect(allow().disabled).toBe(false);
    await userEvent.click($('[data-question="0"][data-option="1"]'));
    expect($('[data-bc="custom"]').value).toBe(''); // a pick replaces the typed answer
    await userEvent.click($('[data-question="1"][data-option="2"]'));
    await userEvent.click($('[data-question="1"][data-option="0"]'));
    await userEvent.click(allow());
    expect(onDecide).toHaveBeenCalledWith({ decision: 'allow', items: [1, 2, 3], answers: [{ question: 0, option: 1 }, { question: 1, options: [0, 2] }, { question: 2, skip: true }] });
  });

  it('answers a yes/no question with confirm or skip', () => {
    const data = card({ questions: [questions[2]] }), state = createBatchState();
    state.answers[0] = { selected: [0], custom: '' };
    expect(batchSubmission(data, state, 'allow').answers).toEqual([{ question: 0, confirm: true }]);
    state.answers[0] = { selected: [1], custom: '' };
    expect(batchSubmission(data, state, 'allow').answers).toEqual([{ question: 0, skip: true }]);
  });

  it('works by keyboard, and Enter never decides', async () => {
    const { onDecide } = mount(card());
    ticks()[0].focus();
    await userEvent.keyboard(' ');
    expect(ticks()[0].checked).toBe(false);
    await userEvent.keyboard('{Enter}');
    for (const button of [allow(), $('[data-bc="deny"]')]) {
      button.focus();
      await userEvent.keyboard('{Enter}');
    }
    expect(onDecide).not.toHaveBeenCalled();
    allow().focus();
    await userEvent.keyboard(' ');
    expect(onDecide).toHaveBeenCalledExactlyOnceWith({ decision: 'allow', items: [2, 3] });
  });

  it('names every control for a screen reader', () => {
    mount(card({ questions }));
    const root = $('.batch-card');
    expect(document.getElementById(root.getAttribute('aria-labelledby')).textContent).toContain('Toni');
    for (const box of ticks()) {
      expect(document.getElementById(box.getAttribute('aria-labelledby')).textContent).toMatch(/^Aktion \d$/);
      expect(document.getElementById(box.getAttribute('aria-describedby')).textContent).toMatch(/^Grund \d$/);
    }
    expect($('.batch-card__item').textContent).toContain('Endgültig löschen: '); // the mark in words
    for (const group of document.querySelectorAll('[role="group"][aria-labelledby], [role="radiogroup"]')) expect(document.getElementById(group.getAttribute('aria-labelledby'))).not.toBeNull();
  });

  it('shows every end state and what was answered', () => {
    const show = data => { document.body.innerHTML = batchCardHtml(data, createBatchState(), { name: 'Toni' }); return document.body.textContent; };
    const items = [item(1, 'loeschen', { status: 'used' }), item(2, 'nachricht', { status: 'ended' }), item(3, 'system', { status: 'denied' })];
    const text = show(card({ status: 'allowed', items, questions: [{ ...questions[0], picked: 1 }, { ...questions[1], skipped: true }, { ...questions[2], confirmed: true }] }));
    for (const part of ['Toni hat gefragt', '2 von 3 erlaubt', 'Erledigt', 'Nicht mehr gültig', 'Abgelehnt', 'Titel?B', 'Welche?Übersprungen', 'Leeren?Ja']) expect(text).toContain(part);
    expect(document.querySelector('[data-bc="item"], .btn')).toBeNull();
    expect(show(card({ status: 'closed' }))).toContain('Geschlossen');
    expect(show(card({ status: 'expired' }))).toContain('Abgelaufen');
    expect(show(card({ status: 'closed' }))).not.toContain('Erlaubt');
  });

  it('says a detail that repeats the text once', () => {
    const said = { de: 'Toni bittet um Erlaubnis: „Beitrag veröffentlichen“', en: 'x' };
    document.body.innerHTML = batchCardHtml(card({ items: [item(1, 'veroeffentlichen', { sentence: said, text: 'Beitrag veröffentlichen', detail: 'Beitrag veröffentlichen' })] }), createBatchState(), { name: 'Toni' });
    expect(document.querySelector('.batch-card__code').textContent).toBe('Beitrag veröffentlichen');
  });

  it('escapes what the Orbi and the server wrote, and keeps opened details across a re-render', async () => {
    const data = card({ items: [item(1, 'system', { text: 'Löscht ~/a/<img src=x>', detail: '</pre><script>x()</script>', why: '"<b>' })] });
    const { mounted } = mount(data);
    expect($('.batch-card img, .batch-card script, .batch-card b')).toBeNull();
    expect($('.batch-card__text').textContent).toBe('Löscht ~/a/<img src=x>');
    await userEvent.click($('summary'));
    await vi.waitFor(() => expect(mounted.state.open.has(1)).toBe(true));
    mounted.update(data);
    expect($('details').open).toBe(true);
  });

  it('has no motion left with reduced motion on', () => {
    document.documentElement.dataset.motion = 'reduce';
    mount(card({ questions }));
    for (const el of [ticks()[0], $('.batch-card__choice-label'), $('.batch-card__text')]) {
      for (const pseudo of [null, '::before']) expect(getComputedStyle(el, pseudo).transitionDuration.split(', ').every(value => value === '0s')).toBe(true);
    }
  });

  it('says "no longer valid" when everything allowed has ended', () => {
    const items = [item(1, 'loeschen', { status: 'ended' }), item(2, 'nachricht', { status: 'denied' })];
    document.body.innerHTML = batchCardHtml(card({ status: 'allowed', items }), createBatchState(), { name: 'Toni' });
    expect($('.batch-card__result').textContent).toBe('Nicht mehr gültig');
  });

  it('names folder and account as fields of their own', () => {
    const extra = { folder: '/w/<b>', account: 'gmail · Privat' };
    mount(card({ items: [item(1, 'loeschen', extra)] }));
    const box = ticks()[0];
    const described = box.getAttribute('aria-describedby').split(' ').map(id => document.getElementById(id).textContent).join(' ');
    expect(described).toContain('Ordner: /w/<b>');
    expect(described).toContain('Konto: gmail · Privat');
    expect($('.batch-card b')).toBeNull();
    expect($('.batch-card__code').textContent).toBe('befehl 1');
    document.body.innerHTML = batchCardHtml(card({ status: 'allowed', items: [item(1, 'loeschen', { ...extra, status: 'used' })] }), createBatchState(), {});
    expect($('.batch-card__line').textContent).toContain('Ordner: /w/<b>');
  });

  it('unfolds what deletes, publishes or sends, keeps it shut once shut, and folds it when decided', async () => {
    const items = [item(1, 'loeschen'), item(2, 'nachricht'), item(3, 'veroeffentlichen'), item(4, 'dauerhaft', { overwrite: true }), item(5, 'system')];
    const { mounted } = mount(card({ items }));
    const open = () => [...document.querySelectorAll('details')].map(details => details.open);
    expect(open()).toEqual([true, true, true, true, false]);
    await userEvent.click(document.querySelectorAll('summary')[0]);
    await vi.waitFor(() => expect(mounted.state.shut.has(1)).toBe(true));
    mounted.update(card({ items }));
    expect(open()).toEqual([false, true, true, true, false]);
    mounted.update(card({ status: 'allowed', items: items.map(one => ({ ...one, status: 'allowed' })) }));
    expect(open()).toEqual([false, false, false, false, false]);
  });

  it('unfolds a shortened line', () => {
    mount(card({ items: [item(1, 'system', { text: 'Führt mit Administratorrechten aus: apt-get …' }), item(2, 'system')] }));
    expect([...document.querySelectorAll('details')].map(details => details.open)).toEqual([true, false]);
  });
});

describe('a batch item with the server sentence', () => {
  it('is titled by it and still names the deleted files; the command is under Details', () => {
    const said = { de: 'Toni möchte auf deinem Mac etwas endgültig löschen', en: 'Toni wants to delete something on your Mac for good' };
    const detail = 'Teilaktionen:\nEndgültig löschen: [["~/alt.txt"]]';
    document.body.innerHTML = batchCardHtml(card({ items: [item(1, 'loeschen', { sentence: said, text: 'Löscht endgültig: rm ~/alt.txt', detail })] }), createBatchState(), { name: 'Toni' });
    const title = document.querySelector('.batch-card__text').textContent;
    expect(title).toContain('Toni möchte auf deinem Mac etwas endgültig löschen');
    expect(document.querySelector('.batch-card__texts').textContent).toContain('alt.txt');
    expect(document.querySelector('.batch-card__code').textContent).toContain('rm ~/alt.txt');
  });
});
