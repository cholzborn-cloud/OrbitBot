// Nutzertest step 8: the "Höchstens N Zeichen" note of core/ui.js. An email field has no selection API (selectionStart is
// null), so the cut is checked after the input; the note never takes the place of the field's own hint or error line.
import { afterEach, describe, expect, it } from 'vitest';
import { fieldLine } from '../../../crates/server/assets/core/ui.js';

afterEach(() => document.body.replaceChildren());

const fld = (type, max) => {
  document.body.innerHTML = `<label class="fld"><span>Feld</span><input class="field" type="${type}" maxlength="${max}"><small>Hinweis</small></label>`;
  return document.querySelector('.fld');
};
/** What a browser does for a paste: beforeinput with the text, then the value cut at maxlength, then input. */
const paste = (input, text) => {
  input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertFromPaste', data: text, bubbles: true, cancelable: true }));
  input.value = (input.value + text).slice(0, input.maxLength);
  input.dispatchEvent(new InputEvent('input', { inputType: 'insertFromPaste', data: text, bubbles: true }));
};

describe('limit note', () => {
  it('says so when an email field cut a pasted address', () => {
    const label = fld('email', 12), input = label.querySelector('input');
    expect(input.selectionStart).toBeNull();
    paste(input, 'ein.langer.name@example.com');
    expect(input.value).toHaveLength(12);
    expect(label.querySelector('small.fld-limit')?.textContent).toBe('Höchstens 12 Zeichen, der Rest wurde nicht übernommen.');
    input.value = 'a@b.de';
    input.dispatchEvent(new InputEvent('input', { inputType: 'deleteContentBackward', bubbles: true }));
    expect(label.querySelector('small.fld-limit')).toBeNull();
  });

  it('says so under the own answer of a question card, which stands in no .fld', () => {
    for (const name of ['approval-card__custom-input', 'batch-card__custom']) {
      document.body.innerHTML = `<div><input class="${name}" type="text" maxlength="5"></div>`;
      paste(document.querySelector('input'), 'viel zu lang');
      expect(document.querySelector('small.fld-limit')?.textContent).toBe('Höchstens 5 Zeichen, der Rest wurde nicht übernommen.');
    }
  });

  it('stays away when the pasted address fits', () => {
    const label = fld('email', 12), input = label.querySelector('input');
    paste(input, 'a@b.de');
    expect(label.querySelector('small.fld-limit')).toBeNull();
  });

  // Safari and the Mac app (WebKit): a key on a full field reaches beforeinput with no text, the whole key only in textInput.
  it('says so when a key on a full field is dropped in WebKit (textInput carries it, beforeinput has no text)', () => {
    const label = fld('text', 5), input = label.querySelector('input');
    input.focus();
    input.value = 'abcde';
    input.setSelectionRange(5, 5);
    const textInput = document.createEvent('TextEvent');
    textInput.initTextEvent('textInput', true, true, window, 'z');
    input.dispatchEvent(textInput);
    expect(label.querySelector('small.fld-limit')?.textContent).toBe('Höchstens 5 Zeichen, der Rest wurde nicht übernommen.');
    label.querySelector('small.fld-limit').remove();
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertText', data: '', bubbles: true, cancelable: true }));
    expect(label.querySelector('small.fld-limit')).not.toBeNull();
  });

  it('stays away when a key on a field that is not full fits', () => {
    const label = fld('text', 5), input = label.querySelector('input');
    input.focus();
    input.value = 'abcd';
    input.setSelectionRange(4, 4);
    const textInput = document.createEvent('TextEvent');
    textInput.initTextEvent('textInput', true, true, window, 'e');
    input.dispatchEvent(textInput);
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertText', data: 'e', bubbles: true, cancelable: true }));
    expect(label.querySelector('small.fld-limit')).toBeNull();
  });

  // WebKit drops an emoji (two code units) whole when only one slot is left: beforeinput has no text and no textInput comes.
  it('says so when WebKit drops text whole on a field that is not full (an emoji with one slot left)', () => {
    const label = fld('text', 5), input = label.querySelector('input');
    input.focus();
    input.value = 'abcd';
    input.setSelectionRange(4, 4);
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertText', data: '', bubbles: true, cancelable: true }));
    input.dispatchEvent(new InputEvent('input', { inputType: 'insertText', data: '', bubbles: true })); // WebKit sends this right after
    expect(label.querySelector('small.fld-limit')?.textContent).toBe('Höchstens 5 Zeichen, der Rest wurde nicht übernommen.');
  });

  it('stays away when a deletion or a line break comes as an insert without text', () => {
    const label = fld('text', 5), input = label.querySelector('input');
    input.focus();
    input.value = 'abcd';
    input.setSelectionRange(4, 4);
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertLineBreak', data: null, bubbles: true, cancelable: true }));
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertText', data: null, bubbles: true, cancelable: true }));
    expect(label.querySelector('small.fld-limit')).toBeNull();
  });

  // Chromium fires no input event when a key on a full email field inserts nothing, so the check after the input never ran.
  it('says so when a key on a full email field is dropped', () => {
    const label = fld('email', 10), input = label.querySelector('input');
    input.value = 'a@b.cdefgh';
    input.dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertText', data: 'i', bubbles: true, cancelable: true }));
    expect(label.querySelector('small.fld-limit')?.textContent).toBe('Höchstens 10 Zeichen, der Rest wurde nicht übernommen.');
  });

  it('never is the line that fieldLine gives a caller', () => {
    const label = fld('text', 5), input = label.querySelector('input');
    input.focus();
    paste(input, 'zu lang');
    expect(label.querySelector('small.fld-limit')).not.toBeNull();
    expect(fieldLine(label).textContent).toBe('Hinweis');
  });
});
