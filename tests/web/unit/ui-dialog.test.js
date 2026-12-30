import { afterEach, describe, expect, it } from 'vitest';
import { confirmDialog, glideHeight, modal, setBusy } from '../../../crates/server/assets/core/ui.js';

// CUI-04 / round 2: ONE dialog building block (modal) behind every dialog of the app.
const press = (target, key, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
afterEach(() => { document.body.innerHTML = ''; });

describe('modal()', () => {
  it('an error line goes as soon as a field changes, and one that started hidden is hidden again (Nutzertest step 8)', () => {
    const { card } = modal({ title: 'Skill', form: true, body: '<input class="field" id="a"><p class="dialog-error" id="e1" role="alert"></p><p class="dialog-error" id="e2" role="alert" hidden></p>' });
    const e1 = card.querySelector('#e1'), e2 = card.querySelector('#e2'), input = card.querySelector('#a');
    e1.textContent = 'Gib dem Skill einen Namen.';
    e2.hidden = false; e2.textContent = 'Falsch.';
    input.value = 'W';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    expect(e1.textContent).toBe('');
    expect(e2.textContent).toBe('');
    expect(e2.hidden).toBe(true);
    expect(e1.hidden).toBe(false);
  });

  it('the title carries its full text as tooltip, so a clamped long title can still be read', () => {
    const title = 'Koordinator an T2-Paulchen 🍳 übertragen?';
    const { card } = modal({ title });
    expect(card.querySelector('h2').getAttribute('title')).toBe(title);
  });

  it('builds the standard dialog: layer, card, title, close button, text, buttons', () => {
    const opener = document.createElement('button'); document.body.append(opener); opener.focus();
    const { layer, card } = modal({ title: 'Titel', text: 'Ein ruhiger Satz.', foot: '<button type="button" class="btn primary" data-yes>OK</button>' });
    expect(layer.matches('.modal.open')).toBe(true);
    expect(card.matches('.dialog')).toBe(true);
    expect(card.getAttribute('role')).toBe('dialog');
    expect(card.getAttribute('aria-modal')).toBe('true');
    expect(card.querySelector('h2').textContent).toBe('Titel');
    expect(document.getElementById(card.getAttribute('aria-labelledby'))).toBe(card.querySelector('h2'));
    expect(document.getElementById(card.getAttribute('aria-describedby')).textContent).toBe('Ein ruhiger Satz.');
    expect(card.querySelector('.dialog-header .close.x')).not.toBeNull();
    expect(card.querySelector('.dialog-footer .btn.primary')).not.toBeNull();
  });

  it('escapes the title and the text, but trusts body and foot', () => {
    const { card } = modal({ title: '<img src=x onerror=alert(1)>', text: '<b>x</b>', body: '<div class="my-field"></div>' });
    expect(card.querySelector('h2 img')).toBeNull();
    expect(card.querySelector('p b')).toBeNull();
    expect(card.querySelector('.my-field')).not.toBeNull();
  });

  it('[data-close] closes with false, [data-yes] with true, and the promise resolves with it', async () => {
    const a = modal({ title: 'A', foot: '<button type="button" data-close id="no">Nein</button><button type="button" data-yes id="yes">Ja</button>' });
    a.card.querySelector('#yes').click();
    expect(await a.closed).toBe(true);
    expect(a.layer.isConnected).toBe(false);
    const b = modal({ title: 'B' });
    b.card.querySelector('.x').click();
    expect(await b.closed).toBe(false);
  });

  it('close(value) is idempotent and runs onClose once', async () => {
    const seen = [];
    const { close, closed } = modal({ title: 'C', onClose: value => seen.push(value) });
    close('einmal'); close('zweimal');
    expect(await closed).toBe('einmal');
    expect(seen).toEqual(['einmal']);
  });

  it('Escape closes and does not bubble to the page; closable:false ignores it', async () => {
    let bubbled = false;
    document.addEventListener('keydown', () => { bubbled = true; }, { once: true });
    const a = modal({ title: 'A' });
    press(a.card.querySelector('.x'), 'Escape');
    expect(await a.closed).toBe(false);
    expect(bubbled).toBe(false);
    const b = modal({ title: 'B', closable: false });
    expect(b.card.querySelector('.x')).toBeNull();
    press(b.card, 'Escape');
    expect(b.layer.isConnected).toBe(true);
  });

  it('a click on the dimmed area closes it; a form with typed input asks first (typed input is never lost)', async () => {
    const a = modal({ title: 'A' });
    a.layer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true })); // the second click of the opening double click
    expect(a.layer.isConnected).toBe(true);
    await new Promise(resolve => setTimeout(resolve, 520));
    a.layer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    expect(await a.closed).toBe(false);
    const b = modal({ title: 'B', form: true }); // untouched form: closes like any dialog
    expect(b.layer.tagName).toBe('FORM');
    await new Promise(resolve => setTimeout(resolve, 520));
    b.layer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    expect(await b.closed).toBe(false);
    const c = modal({ title: 'C', form: true, body: '<input id="typed">' }); // typed: asks, "Weiter bearbeiten" keeps it
    c.layer.querySelector('#typed').dispatchEvent(new Event('input', { bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 520));
    c.layer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    const ask = [...document.querySelectorAll('.modal.open')].at(-1);
    expect(ask.querySelector('h2').textContent).toBe('Eingaben verwerfen?');
    ask.querySelector('.dialog-footer [data-close]').click();
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(c.layer.isConnected).toBe(true);
    c.layer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    [...document.querySelectorAll('.modal.open')].at(-1).querySelector('[data-yes]').click();
    expect(await c.closed).toBe(false);
    const d = modal({ title: 'D', outsideCloses: false }); // a caller can still keep a dialog open
    await new Promise(resolve => setTimeout(resolve, 520));
    d.layer.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    expect(d.layer.isConnected).toBe(true);
    d.close();
  });

  it('Tab stays inside the card (forwards and backwards) and focus returns to the opener', async () => {
    const opener = document.createElement('button'); opener.textContent = 'öffnen'; document.body.append(opener); opener.focus();
    const { card, close, closed } = modal({ title: 'T', body: '<input class="field" id="a"><input class="field" id="b">', foot: '<button type="button" class="btn primary" id="ok">OK</button>' });
    expect(card.contains(document.activeElement)).toBe(true);
    for (let i = 0; i < 12; i++) { press(document.activeElement, 'Tab'); const next = document.activeElement; expect(card.contains(next) || next === document.body, `step ${i}`).toBe(true); }
    const last = [...card.querySelectorAll('button, input')].pop();
    last.focus(); const forward = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    last.dispatchEvent(forward);
    expect(forward.defaultPrevented).toBe(true);
    expect(card.contains(document.activeElement)).toBe(true);
    close(false); await closed;
    expect(document.activeElement).toBe(opener);
  });

  it('starts on the first field, else the primary button; `start` overrides', () => {
    const a = modal({ title: 'A', body: '<input id="f">', foot: '<button class="btn primary" id="p">P</button>' });
    expect(document.activeElement.id).toBe('f');
    a.close();
    const b = modal({ title: 'B', foot: '<button class="btn quiet">X</button><button class="btn primary" id="p2">P</button>' });
    expect(document.activeElement.id).toBe('p2');
    b.close();
    modal({ title: 'C', body: '<input id="f3"><input id="f4">', start: '#f4' });
    expect(document.activeElement.id).toBe('f4');
  });

  it('size and own classes go on the card, extra layer classes on the layer; label replaces the title as name', () => {
    const { layer, card } = modal({ title: 'S', className: 'medium own', layerClass: 'my-layer', label: 'Eigener Name', role: 'alertdialog' });
    expect(card.matches('.dialog.medium.own')).toBe(true);
    expect(layer.classList.contains('my-layer')).toBe(true);
    expect(card.getAttribute('aria-label')).toBe('Eigener Name');
    expect(card.hasAttribute('aria-labelledby')).toBe(false);
    expect(card.getAttribute('role')).toBe('alertdialog');
  });

  it('two dialogs on top of each other: Escape closes only the top one', async () => {
    const lower = modal({ title: 'unten' });
    const upper = modal({ title: 'oben' });
    press(upper.card.querySelector('.x'), 'Escape');
    expect(await upper.closed).toBe(false);
    expect(lower.layer.isConnected).toBe(true);
  });
});

describe('confirmDialog()', () => {
  it('a danger dialog starts on "Abbrechen" (a stray Enter cancels) and uses an alertdialog', async () => {
    const promise = confirmDialog({ title: 'Löschen?', text: 'Weg ist weg.', confirm: 'Löschen', danger: true });
    const dialog = document.querySelector('.dialog');
    expect(dialog.getAttribute('role')).toBe('alertdialog');
    expect(document.activeElement.textContent).toBe('Abbrechen');
    expect(dialog.querySelector('.btn.danger').textContent).toBe('Löschen');
    document.querySelector('[data-close].btn').click();
    expect(await promise).toBe(false);
  });

  it('a normal question starts on the confirm button and resolves true', async () => {
    const promise = confirmDialog({ title: 'Sicher?', confirm: 'Ja' });
    expect(document.activeElement.matches('.btn.primary')).toBe(true);
    document.activeElement.click();
    expect(await promise).toBe(true);
  });

  it('body and klasse are passed through; onOpen sees the layer', async () => {
    let seen;
    const promise = confirmDialog({ title: 'B', body: '<p class="extra">x</p>', className: 'medium', onOpen: layer => { seen = layer; } });
    expect(document.querySelector('.dialog.medium .extra')).not.toBeNull();
    expect(seen.classList.contains('modal')).toBe(true);
    document.querySelector('[data-close].btn').click();
    await promise;
  });
});

describe('modal(): where focus starts (D1/D2)', () => {
  it('skips a hidden form field (the sign-in dialog) and lands on the main button, so Escape closes it', () => {
    const { layer } = modal({ title: 'Anmelden', body: '<form hidden><input id="hidden-one"></form>', foot: '<button type="button" class="btn quiet" data-close>Abbrechen</button><button type="button" class="btn primary" data-yes>Weiter</button>' });
    expect(document.activeElement.textContent).toBe('Weiter');
    press(document.activeElement, 'Escape');
    expect(layer.isConnected).toBe(false);
  });

  it('prefers the first usable field over the buttons and skips a disabled one', () => {
    modal({ title: 'T', body: '<input id="a" disabled><input id="b">', foot: '<button type="button" class="btn primary" data-yes>OK</button>' });
    expect(document.activeElement.id).toBe('b');
  });

  it('a dialog without a field or a footer focuses the card itself, never the close "×"', () => {
    const { card, layer } = modal({ title: 'Computer', body: '<div>Bild</div>' });
    expect(document.activeElement).toBe(card);
    press(card, 'Escape');
    expect(layer.isConnected).toBe(false);
  });

  it('keeps its top edge when its content changes: only the bottom edge moves, and it is centred again for a new window size', async () => {
    const style = document.createElement('style');
    style.textContent = '.modal { position: fixed; inset: 0; display: grid; place-items: center; padding: 18px; } .dialog { display: flex; flex-direction: column; width: 300px; max-height: 96dvh; overflow-y: auto; }';
    document.head.append(style);
    const frames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    try {
      const { card, close } = modal({ title: 'Neuer Eintrag', body: '<div id="box" style="height: 100px"></div>' });
      await frames();
      const top = card.offsetTop, box = card.querySelector('#box');
      glideHeight(card, () => { box.style.height = '220px'; }); // a switch between kinds
      expect(card.offsetTop).toBe(top);
      await frames();
      expect(card.offsetTop).toBe(top);
      box.style.height = '60px'; // any other change, e.g. an error line that goes
      await frames();
      expect(card.offsetTop).toBe(top);
      close();
    } finally { style.remove(); }
  });

  it('at the bottom of the window a pinned dialog scrolls a little instead of moving its top; much more moves it up just as far as needed', async () => {
    const style = document.createElement('style');
    style.textContent = '.modal { position: fixed; inset: 0; display: grid; place-items: center; padding: 18px; } .dialog { display: flex; flex-direction: column; width: 300px; max-height: 96dvh; overflow-y: auto; }';
    document.head.append(style);
    const frames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    try {
      const { layer, card, close } = modal({ title: 'Neuer Eintrag', body: '<div id="box" style="height: 100px; flex: none"></div>' });
      await frames();
      const box = card.querySelector('#box'), top = card.offsetTop;
      const space = layer.clientHeight - 36, bottom = () => card.offsetTop + card.offsetHeight;
      const settle = async () => { await card._heightGlide?.finished.catch(() => {}); await frames(); }; // the bottom edge glides
      // 60 px more than fits below the top: the top stays, the card ends at the window's bottom margin and scrolls.
      glideHeight(card, () => { box.style.height = `${space - (top - 18) - card.offsetHeight + 100 + 60}px`; });
      await settle();
      expect(card.offsetTop).toBe(top);
      expect(Math.abs(bottom() - (layer.clientHeight - 18))).toBeLessThan(2);
      expect(card.scrollHeight).toBeGreaterThan(card.clientHeight);
      // Far more: it moves up just as far as needed (or to the top margin) instead of hiding most of it.
      glideHeight(card, () => { box.style.height = `${space}px`; });
      await settle();
      expect(card.offsetTop).toBeLessThan(top);
      // Back to small: the top it had returns, nothing scrolls.
      glideHeight(card, () => { box.style.height = '100px'; });
      await settle();
      expect(card.offsetTop).toBe(top);
      expect(card.scrollHeight).toBeLessThanOrEqual(card.clientHeight + 1);
      close();
    } finally { style.remove(); }
  });

  it('stays centred while content fills in by itself (a loading state), and keeps its top once the person acts in it', async () => {
    const style = document.createElement('style');
    style.textContent = '.modal { position: fixed; inset: 0; display: grid; place-items: center; padding: 18px; } .dialog { display: flex; flex-direction: column; width: 300px; max-height: 96dvh; overflow-y: auto; }';
    document.head.append(style);
    const frames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    try {
      const { layer, card, close } = modal({ title: 'Gedächtnis', body: '<div id="box" style="height: 40px"></div>' });
      await frames();
      const box = card.querySelector('#box'), centre = () => Math.abs((card.offsetTop + card.offsetHeight / 2) - layer.clientHeight / 2);
      box.style.height = '260px'; // the loaded content replaces the small loading state
      await frames();
      expect(centre()).toBeLessThan(2);
      card.dispatchEvent(new Event('pointerdown', { bubbles: true }));
      const top = card.offsetTop;
      box.style.height = '120px'; // the person changed something: only the bottom edge moves
      await frames();
      expect(card.offsetTop).toBe(top);
      close();
    } finally { style.remove(); }
  });
});

describe('the keyboard in a dialog', () => {
  const tab = shiftKey => { press(document.activeElement, 'Tab', { shiftKey }); return document.activeElement.id; };

  it('Tab steps over an inert part, also an invisible one, in both directions', () => {
    const { card } = modal({ title: 'T', body: '<button id="a">A</button><span inert style="opacity:0"><button id="b">B</button></span><button id="c">C</button>' });
    card.querySelector('#a').focus();
    expect(tab(false)).toBe('c');
    expect(tab(true)).toBe('a');
  });

  it('Tab goes on past a target that refuses the focus', () => {
    const { card } = modal({ title: 'T', body: '<button id="a">A</button><button id="b" style="visibility:hidden">B</button><button id="c">C</button>' });
    card.querySelector('#a').focus();
    expect(tab(false)).toBe('c');
    expect(tab(true)).toBe('a');
  });

  it('a closed <details> is reached on its summary, its content only once it is open', () => {
    const { card } = modal({ title: 'T', closable: false, body: '<input id="a"><details><summary id="s">Mehr</summary><button id="b">B</button></details>', foot: '<button type="button" id="c">C</button>' });
    card.querySelector('#a').focus();
    expect([tab(false), tab(false), tab(false)]).toEqual(['s', 'c', 'a']);
    expect([tab(true), tab(true)]).toEqual(['c', 's']);
    card.querySelector('details').open = true;
    expect([tab(false), tab(false)]).toEqual(['b', 'c']);
    expect([tab(true), tab(true)]).toEqual(['b', 's']);
  });

  it('a button that waits lends its focus to the card and takes it back, unless the person went on', () => {
    const { card } = modal({ title: 'T', body: '<input id="a">', foot: '<button type="button" class="btn" id="save">Save</button>' });
    const save = card.querySelector('#save'), input = card.querySelector('#a');
    save.focus();
    setBusy(save);
    expect(document.activeElement).toBe(card);
    setBusy(save, false);
    expect(document.activeElement).toBe(save);
    setBusy(save);
    input.focus();
    setBusy(save, false);
    expect(document.activeElement).toBe(input);
  });

  it('the settings hold the focus of their waiting button, too', () => {
    document.body.innerHTML = '<div role="dialog" aria-modal="true" id="window"><button type="button" class="btn" id="save">Save</button></div>';
    const save = document.querySelector('#save');
    save.focus();
    setBusy(save);
    expect(document.activeElement.id).toBe('window');
    setBusy(save, false);
    expect(document.activeElement).toBe(save);
  });

  it('a question that works on its answer keeps the focus on the card', async () => {
    let finish;
    const answer = confirmDialog({ title: 'T', run: () => new Promise(resolve => { finish = resolve; }) });
    const card = document.querySelector('.modal.open .dialog');
    card.querySelector('[data-yes]').click();
    expect(document.activeElement).toBe(card);
    await Promise.resolve();
    finish();
    await expect(answer).resolves.toBe(true);
  });
});
