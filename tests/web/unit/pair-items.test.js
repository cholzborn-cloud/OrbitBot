import { describe, expect, it, vi } from 'vitest';
import { dayBefore, onNewDay } from '../../../crates/server/assets/core/plan-time.js';
import { pairHtml, pairRows, timeLabel } from '../../../crates/server/assets/pair-items.js';

const NAMES = { toni: 'Toni', fin: 'Finanzen' };
const ctx = {
  nameOf: id => NAMES[id], botOf: id => (NAMES[id] ? { id, name: NAMES[id] } : null), orb: bot => `<i class="orbi" data-orb="${bot.id}"></i>`,
  colorOf: bot => (bot.id === 'toni' ? 'pink' : 'blau'), locale: 'de-DE', now: new Date(2026, 11, 16, 12, 0),
};
const at = (h, m) => new Date(2026, 11, 16, h, m).getTime();
const hand = (id, extra = {}) => ({ id, fromBot: 'toni', toBot: 'fin', brief: 'Wie viel Geld ist übrig?', reply: 'Es sind **412 Euro**.', state: 'replied', reason: null, createdAt: at(7, 28), finishedAt: at(7, 29), notes: [], approval: null, ...extra });
const html = markup => { const box = document.createElement('div'); box.innerHTML = markup; return box; };

describe('pairRows', () => {
  it('puts the brief of the asker and the answer of the asked Orbi in time order, across both directions', () => {
    const rows = pairRows([hand(2, { fromBot: 'fin', toBot: 'toni', brief: 'Zweite Frage', reply: 'Zweite Antwort', createdAt: at(9, 0), finishedAt: at(9, 1) }), hand(1)]);
    expect(rows.map(row => `${row.from}:${row.text}`)).toEqual(['toni:Wie viel Geld ist übrig?', 'fin:Es sind **412 Euro**.', 'fin:Zweite Frage', 'toni:Zweite Antwort']);
  });

  it('adds corrections as further bubbles of the asker, between brief and answer by their time', () => {
    const rows = pairRows([hand(1, { notes: [{ text: 'Nur dieses Jahr.', at: at(7, 28) + 1000, delivered: true }], finishedAt: at(7, 31) })]);
    expect(rows.map(row => `${row.from}:${row.text}`)).toEqual(['toni:Wie viel Geld ist übrig?', 'toni:Nur dieses Jahr.', 'fin:Es sind **412 Euro**.']);
  });

  it('turns a job without an answer into a status row, not a bubble', () => {
    const rows = pairRows([hand(1, { reply: null, state: 'working', finishedAt: null })]);
    expect(rows.map(row => row.status || 'bubble')).toEqual(['bubble', 'working']);
  });
});

describe('pairHtml', () => {
  it('stacks consecutive messages of one sender under one name with one orb, and renders Markdown', () => {
    const box = html(pairHtml([hand(1, { notes: [{ text: 'Nur dieses Jahr.', at: at(7, 28) + 1000, delivered: true }] })], ctx));
    const runs = [...box.querySelectorAll('.pair-run')];
    expect(runs.map(run => run.dataset.sender)).toEqual(['toni', 'fin']);
    expect(runs[0].querySelectorAll('.pair-name')).toHaveLength(1);
    expect(runs[0].querySelectorAll('.chat-bubble')).toHaveLength(2);
    expect(runs[0].querySelector('.pair-name').dataset.color).toBe('pink');
    expect(runs[0].dataset.color).toBe('pink'); // the whole run: its links take the sender's colour too
    expect(runs[0].querySelectorAll('.pair-avatar .orbi')).toHaveLength(1);
    expect(runs[1].querySelector('strong').textContent).toBe('412 Euro');
  });

  it('labels the time like the chat and starts a new label after a long pause or a new day', () => {
    const box = html(pairHtml([hand(1), hand(2, { createdAt: at(7, 40), finishedAt: at(7, 41) }), hand(3, { createdAt: at(11, 0), finishedAt: at(11, 1) })], ctx));
    expect([...box.querySelectorAll('.pair-time')].map(el => el.textContent)).toEqual(['Heute 7:28', 'Heute 11:00']);
    expect(timeLabel(at(7, 28) - 86400000, 'de-DE', ctx.now)).toMatch(/^Gestern /);
  });

  it('escapes names and never shows ids, frames or file lists', () => {
    const box = html(pairHtml([hand(1, { brief: '<script>bad()</script>', reply: '<img src=x onerror=alert(1)>' })], { ...ctx, nameOf: () => '<b>x</b>' }));
    expect(box.querySelector('script, img')).toBeNull();
    expect(box.querySelector('.pair-name').textContent).toBe('<b>x</b>');
    expect(box.innerHTML).not.toContain('data-handoff-id="1"><b>');
  });

  it('keeps the approval link under an answer whose card is still open', () => {
    const blocked = html(pairHtml([hand(1, { reply: 'Status: blockiert', approval: 17 })], ctx));
    expect(blocked.textContent).toContain('Status: blockiert');
    expect(blocked.querySelector('a.pair-approval').getAttribute('href')).toBe('#bot=fin');
  });

  it('says quietly that a job waits, works or ended, and keeps the approval link', () => {
    const waiting = html(pairHtml([hand(1, { reply: null, state: 'working', finishedAt: null, approval: 17 })], ctx));
    expect(waiting.querySelector('.pair-status').textContent).toContain('Finanzen wartet auf deine Freigabe.');
    expect(waiting.querySelector('a.pair-approval').getAttribute('href')).toBe('#bot=fin');
    const working = html(pairHtml([hand(1, { reply: null, state: 'working', finishedAt: null })], ctx));
    expect(working.querySelector('.pair-status').textContent).toBe('Finanzen arbeitet daran …');
    expect(working.querySelector('a')).toBeNull();
    const failed = html(pairHtml([hand(1, { reply: null, state: 'failed', reason: 'Finanzen ist fehlgeschlagen.' })], ctx));
    expect(failed.querySelector('.pair-status').textContent).toBe('Finanzen ist fehlgeschlagen.');
  });

  it('is empty without handoffs', () => {
    expect(pairHtml([], ctx)).toBe('');
  });
});

describe('files and corrections on their way', () => {
  it('puts the files the asked Orbi showed as the chat\'s file cards under its answer, also without answer text', () => {
    const file = { id: 'f1', name: 'monat.csv', mediaType: 'text/csv', size: 120 };
    const fileHtml = f => `<a class="chat-doc" data-preview="${f.id}">${f.name}</a>`;
    const box = html(pairHtml([hand(1, { files: [file] }), hand(2, { reply: '', state: 'quiet', files: [file], createdAt: at(8, 0), finishedAt: at(8, 1) })], { ...ctx, fileHtml }));
    expect(box.querySelectorAll('.pair-files .chat-doc')).toHaveLength(2);
    expect(box.querySelector('[data-pair-row="r2"] .chat-bubble')).toBeNull(); // a quiet answer with a file: only the card
    expect(box.querySelector('[data-pair-row="s2"]')).toBeNull();
  });

  it('keeps the status line of a job without an answer under the files it showed so far', () => {
    const file = { id: 'f1', name: 'entwurf.csv', mediaType: 'text/csv', size: 40 };
    const fileHtml = f => `<a class="chat-doc" data-preview="${f.id}">${f.name}</a>`;
    const open = { reply: null, state: 'working', finishedAt: null, files: [file] };
    // The brief, the files shown so far, then the line that says where the job stands.
    expect(pairRows([hand(1, open)]).map(row => row.status || (row.files?.length ? 'files' : 'bubble'))).toEqual(['bubble', 'files', 'working']);
    const working = html(pairHtml([hand(1, open)], { ...ctx, fileHtml }));
    expect(working.querySelector('[data-pair-row="r1"] .chat-doc').textContent).toBe('entwurf.csv');
    expect(working.querySelector('.pair-status').textContent).toBe('Finanzen arbeitet daran …');
    const waiting = html(pairHtml([hand(1, { ...open, approval: 17 })], { ...ctx, fileHtml }));
    expect(waiting.querySelectorAll('.pair-files .chat-doc')).toHaveLength(1);
    expect(waiting.querySelector('a.pair-approval').getAttribute('href')).toBe('#bot=fin');
    const failed = html(pairHtml([hand(1, { reply: null, state: 'failed', reason: 'Finanzen ist fehlgeschlagen.', files: [file] })], { ...ctx, fileHtml }));
    expect(failed.querySelectorAll('.pair-files .chat-doc')).toHaveLength(1);
    expect(failed.querySelector('.pair-status').textContent).toBe('Finanzen ist fehlgeschlagen.');
  });

  it('says quietly that a correction has not reached the asked Orbi yet, only while it still works', () => {
    const note = { text: 'Bitte in Euro.', at: at(7, 29), delivered: false };
    const waiting = html(pairHtml([hand(1, { reply: null, state: 'working', finishedAt: null, notes: [note] })], ctx));
    expect(waiting.querySelector('.pair-pending').textContent).toBe('Kommt beim nächsten Schritt an');
    const done = html(pairHtml([hand(1, { notes: [note] })], ctx));
    expect(done.querySelector('.pair-pending')).toBeNull();
  });
});

describe('dayBefore', () => {
  // Clocks went forward on Sunday, 28 March 2027 (Europe/Berlin): 24 hours before Monday 0:30 is Saturday.
  it('is the calendar day before, also right after a clock change', () => {
    expect(dayBefore(new Date(2027, 2, 29, 0, 30)).toDateString()).toBe(new Date(2027, 2, 28).toDateString());
    expect(dayBefore(new Date(2027, 0, 1, 12)).toDateString()).toBe(new Date(2026, 11, 31).toDateString());
    expect(timeLabel(new Date(2027, 2, 28, 12).getTime(), 'de-DE', new Date(2027, 2, 29, 0, 30))).toMatch(/^Gestern/);
  });
});

describe('a page that stays open over midnight', () => {
  it('is told once for each new day', () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date(2026, 11, 31, 23, 59));
      let told = 0;
      onNewDay(() => told++);
      document.dispatchEvent(new Event('visibilitychange'));
      expect(told).toBe(0); // the same day: nothing is redrawn
      vi.advanceTimersByTime(2 * 60000);
      expect(told).toBe(1);
      vi.setSystemTime(new Date(2027, 0, 3, 8)); // the computer slept: no timer ran
      document.dispatchEvent(new Event('visibilitychange'));
      expect(told).toBe(2);
    } finally { vi.useRealTimers(); }
  });
});
