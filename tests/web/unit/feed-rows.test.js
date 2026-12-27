import { afterEach, beforeEach, describe, expect, test } from 'vitest';
import { answerOf, drawRows, redrawRow, sameRequest } from '../../../crates/server/assets/core/feed-rows.js';

// The chat keeps the elements of every row whose HTML did not change (core/feed-rows.js).

const entry = (id, text = `Text ${id}`, age = null) => `<article class="chat-entry${age == null ? '' : ' chat-entry-in'}"${age == null ? '' : ` data-entry-age="${age}"`} data-message-id="${id}">${text}</article>`;
const run = (...items) => ({ shell: 'chat-run from-bot', items });
const card = id => `<div class="chat-card" data-message-id="${id}"><button>Ja</button></div>`;

let column;
beforeEach(() => { column = document.createElement('div'); document.body.append(column); });
afterEach(() => column.remove());
const row = id => column.querySelector(`[data-message-id="${id}"]`);
const ids = () => [...column.querySelectorAll('[data-message-id]')].map(el => el.dataset.messageId).join(' ');

describe('the rows of the chat', () => {
  test('the same rows again build and move nothing', async () => {
    const parts = () => ['<p>Heute</p>', run(entry(1), entry(2)), card(3)];
    drawRows(column, parts());
    const html = column.innerHTML, seen = [];
    const observer = new MutationObserver(list => seen.push(...list));
    observer.observe(column, { childList: true, subtree: true });
    expect(drawRows(column, parts())).toEqual({ added: [], removed: [] });
    await Promise.resolve();
    expect(seen).toHaveLength(0);
    expect(column.innerHTML).toBe(html);
    observer.disconnect();
  });

  test('a new bubble comes into the run, a changed one is the only one built anew', () => {
    drawRows(column, [run(entry(1), entry(2)), card(3)]);
    const kept = [row(1), row(1).parentNode, row(3)], old = row(2);
    const { added, removed } = drawRows(column, [run(entry(1), entry(2, 'Neu'), entry(4)), card(3)]);
    expect([row(1), row(1).parentNode, row(3)]).toEqual(kept);
    expect(added).toEqual([row(2), row(4)]);
    expect(removed).toEqual([old]);
    expect(ids()).toBe('1 2 4 3');
  });

  test('older rows come in above, rows go anywhere, and the order is right', () => {
    drawRows(column, [run(entry(5)), card(6), run(entry(7))]);
    const kept = [row(5), row(7)];
    drawRows(column, [run(entry(3), entry(4)), card(2), run(entry(5)), run(entry(7), entry(8))]);
    expect(ids()).toBe('3 4 2 5 7 8');
    expect([row(5), row(7)]).toEqual(kept);
    drawRows(column, [run(entry(7), entry(8)), run(entry(5))]);
    expect(ids()).toBe('7 8 5');
  });

  test('a run that a card splits in two shows every bubble once', () => {
    drawRows(column, [run(entry(1), entry(2), entry(3))]);
    drawRows(column, [run(entry(1)), card(9), run(entry(2), entry(3))]);
    expect(ids()).toBe('1 9 2 3');
    drawRows(column, [run(entry(1), entry(2), entry(3))]);
    expect(ids()).toBe('1 2 3');
  });

  test('two rows that look the same are two rows', () => {
    drawRows(column, ['<hr>', '<hr>', card(1)]);
    drawRows(column, ['<hr>', card(1), '<hr>']);
    expect([...column.children].map(el => el.tagName).join(' ')).toBe('HR DIV HR');
  });

  test('getting older is no change, and the entry does not play again', () => {
    drawRows(column, [run(entry(1, 'Hallo', 0))]);
    const kept = row(1);
    expect(kept.classList.contains('chat-entry-in')).toBe(true);
    drawRows(column, [run(entry(1, 'Hallo', 180))]);
    expect(row(1)).toBe(kept);
    drawRows(column, [run(entry(1, 'Hallo'))]);
    expect(row(1)).toBe(kept);
    expect(kept.className).toBe('chat-entry');
  });

  test('a row changed by hand is built anew, once', () => {
    const parts = () => [run(entry(1), entry(2)), card(3)];
    drawRows(column, parts());
    const button = column.querySelector('button'), kept = row(1);
    button.disabled = true;
    redrawRow(button);
    redrawRow(row(2));
    const old = row(2);
    drawRows(column, parts());
    expect(column.querySelector('button').disabled).toBe(false);
    expect(row(2)).not.toBe(old);
    expect(row(1)).toBe(kept);
    const again = [row(2), row(3)];
    drawRows(column, parts());
    expect([row(2), row(3)]).toEqual(again);
  });

  test('another chat, or a column something else wrote into, starts over', () => {
    drawRows(column, [card(1)]);
    const old = row(1);
    drawRows(column, [card(1)], true);
    expect(row(1)).not.toBe(old);
    column.innerHTML = '<p>Der Server antwortet nicht.</p>';
    drawRows(column, [card(1)]);
    expect(column.innerHTML).toBe(card(1));
  });

  test('the mark "same request" comes and goes without building a row anew', () => {
    const orbiCard = '<div class="chat-run from-bot" data-card-run><form><input></form></div>';
    drawRows(column, [run(entry(1)), orbiCard]);
    const [first, second] = column.children, field = second.querySelector('input');
    field.value = 'getippt';
    expect(drawRows(column, [{ ...run(entry(1)), same: true }, sameRequest(orbiCard, true)])).toEqual({ added: [], removed: [] });
    expect([...column.children]).toEqual([first, second]);
    expect([first, second].map(el => el.hasAttribute('data-same-request'))).toEqual([true, true]);
    expect(field.value).toBe('getippt');
    // A bubble that joins the run, and the mark that goes again.
    drawRows(column, [run(entry(1), entry(2)), orbiCard]);
    expect([...column.children]).toEqual([first, second]);
    expect([first, second].some(el => el.hasAttribute('data-same-request'))).toBe(false);
    // Built with it from the start.
    drawRows(column, [{ ...run(entry(7)), same: true }, sameRequest(orbiCard, true)], true);
    expect(column.querySelectorAll('[data-same-request]')).toHaveLength(2);
  });

  test('only a run or card of the Orbi can carry the mark, and only the same Orbi and request match', () => {
    for (const html of ['', '<div class="chat-system">x</div>', '<div class="chat-run from-user">x</div>']) expect(sameRequest(html, true)).toBe(html);
    expect(sameRequest('<div class="chat-run from-bot">x</div>', false)).toBe('<div class="chat-run from-bot">x</div>');
    const message = (id, requestId) => ({ id, requestId });
    expect(answerOf(message(5, 3), 'bot')).toBe(answerOf(message(9, 3), 'bot'));
    expect(answerOf(message(5, 3), 'a')).not.toBe(answerOf(message(6, 3), 'b'));
    expect(answerOf(message(5, null), 'bot')).not.toBe(answerOf(message(6, null), 'bot'));
    expect(answerOf(message(5, null), 'bot')).not.toBe(answerOf(message(6, 5), 'bot')); // a message id is no request number
  });
});
