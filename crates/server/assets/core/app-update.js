// A newer version of the Mac app (ADR 42): what the app knows about it, and the question before it restarts into it.
// The app looks, loads and checks by itself; this page only asks how far it is. In a browser, and in a Mac app from
// before 0.5.13, there is nothing to ask: `appUpdates()` stays null.
import { hasNative, nativeInvoke, toast } from './app.js';
import { curve, esc, glideHeight, modal, ms, reducedMotion, setBar } from './ui.js';
import { t } from './i18n.js';
import { mountAll } from './orbi.js';
import { notesList, RELEASE } from './whats-new.js';

const CALM_MS = 60_000, BUSY_MS = 1000;
let known = null; // { state, version, percent, notes, error }
let looking = false; // the user pressed "Nach Updates suchen"
let timer = 0;
const listeners = new Set();

export const appUpdates = () => known;
export const isLooking = () => looking;
export function onAppUpdates(listener) { listeners.add(listener); return () => listeners.delete(listener); }

function learn(next) {
  if (JSON.stringify(next) === JSON.stringify(known)) return;
  known = next;
  for (const listener of listeners) listener(known);
}

/** Learns what the app answered; true once when it had to put the version from before back. */
function learnStatus({ cameBack, ...state }) { learn(state); return !!cameBack; }

async function read() {
  clearTimeout(timer);
  let status = null;
  try { status = await nativeInvoke('app_update_status'); } catch { /* an older app does not know the command */ }
  if (status?.state) {
    if (learnStatus(status)) sayFailed(t('Du nutzt weiter die Version von vorher, es ist nichts verloren. Versuch es später nochmal.', 'You keep using the version from before, nothing is lost. Please try again later.'));
  } else if (!known) return; // else only the connection is gone for a moment: keep what is known and ask again
  clearTimeout(timer);
  timer = setTimeout(read, looking || ['downloading', 'preparing'].includes(status?.state) ? BUSY_MS : CALM_MS);
}

/** The app answers with a finished sentence; everything else (no such command, a crash) gets ours. */
const sentence = (error, fallback) => (typeof error === 'string' && /[.!?]$/.test(error) ? error : fallback);

export function startAppUpdates() {
  if (!hasNative()) return;
  read();
  window.addEventListener('orbit:check-updates', () => lookForUpdate(true)); // the menu of the Mac app
}

/** Looks now. `tell` answers in a window (the menu of the Mac app); in the settings the row says it. Returns whether the look worked. */
export async function lookForUpdate(tell = false) {
  if (looking) return false;
  looking = true;
  for (const listener of listeners) listener(known);
  read(); // a found version loads at once: show how far it is
  try {
    learnStatus(await nativeInvoke('app_update_check'));
    if (tell) {
      if (known?.state === 'error') toast(known.error, true);
      else if (known?.state === 'ready' || known?.state === 'move') openUpdate();
      else if (known?.state === 'none') modal({
        title: t('OrbitBot ist auf dem neuesten Stand', 'OrbitBot is up to date'), text: t(`Du nutzt Version ${RELEASE.version}.`, `You are using version ${RELEASE.version}.`),
        foot: '<button type="button" class="btn primary" data-close>OK</button>', start: '.dialog-footer [data-close]',
      });
    }
    return true;
  } catch (error) {
    toast(sentence(error, t('Die Suche nach Updates hat nicht geklappt. Versuch es nochmal.', 'Looking for updates did not work. Please try again.')), true);
    return false;
  } finally {
    looking = false;
    for (const listener of listeners) listener(known);
  }
}

/** The words of the button while a version is on its way or ready. */
export function updateLabel(update = known) {
  if (update?.state === 'downloading') return t(`Update wird heruntergeladen … ${update.percent} %`, `Downloading the update … ${update.percent} %`);
  if (update?.state === 'preparing') return t('Update wird vorbereitet …', 'Preparing the update …');
  if (update?.state === 'ready') return t('Zum Aktualisieren neu starten', 'Restart to update');
  if (update?.state === 'move') return t(`Version ${update.version} ist da`, `Version ${update.version} is here`);
  return '';
}

/* The card. One window for the whole update: it grows out of the blue button, carries the question, the progress, the
   restart and an error, and goes back into the button when it closes. */

let card = null; // { ctl, show, done } of the open card

/** The button in the sidebar, when it can be seen: the card grows out of it and goes back into it. */
function source(own = null) {
  const button = document.querySelector('#sbUpdate');
  const box = button?.getBoundingClientRect();
  if (!box?.width || box.right <= 0 || box.left >= innerWidth || box.bottom <= 0 || getComputedStyle(button).visibility === 'hidden') return null;
  // Behind another window of the app (the settings) it is no place to start from.
  const x = box.left + box.width / 2, y = box.top + box.height / 2;
  const top = document.elementsFromPoint(x, y).find(element => !own?.contains(element));
  return button.contains(top) ? box : null;
}

/** The card stands over its button and covers it: left of its right end, its foot at the button's foot. Without a
 *  visible button (the settings window) it stands in the corner where the button lives. */
function place(element, from) {
  const width = element.offsetWidth, right = from ? from.right + 8 : 8 + width;
  element.style.left = `${Math.max(8, Math.min(innerWidth - width - 8, right - width))}px`;
  element.style.bottom = `${Math.max(8, from ? innerHeight - from.bottom - 8 : 16)}px`;
}

/** From the button's circle, blue, to the whole card. */
function frames(element, from) {
  const to = element.getBoundingClientRect();
  const inset = [from.top - to.top, to.right - from.right, to.bottom - from.bottom, from.left - to.left].map(value => `${Math.max(0, value)}px`).join(' ');
  const blue = getComputedStyle(element).getPropertyValue('--accent-app').trim() || 'currentColor';
  return [
    { clipPath: `inset(${inset} round ${from.width / 2}px)`, backgroundColor: blue },
    { clipPath: 'inset(0px 0px 0px 0px round 24px)', backgroundColor: getComputedStyle(element).backgroundColor },
  ];
}

function grow(element, from) {
  element.animate(frames(element, from), { duration: ms(420), easing: curve('orbit-ease-out') });
  for (const child of element.children) child.animate({ opacity: [0, 1] }, { duration: ms(220), delay: ms(120), easing: 'ease-out', fill: 'backwards' });
}

/** The way back into the button; without a visible button the card just fades. */
function shrink(layer) {
  layer.style.display = 'block';
  layer.style.pointerEvents = 'none';
  const element = layer.firstElementChild, from = source(layer);
  // Reduced motion: the card only fades, nothing grows or shrinks. A fixed length, the tempo is zero there.
  if (reducedMotion()) return layer.animate({ opacity: [1, 0] }, { duration: 120, fill: 'forwards' }).finished;
  const options = { duration: ms(260), easing: curve('orbit-ease-out'), fill: 'forwards' };
  if (!from) return layer.animate({ opacity: [1, 0] }, options).finished;
  for (const child of element.children) child.animate({ opacity: [1, 0] }, { ...options, duration: ms(100) });
  return element.animate(frames(element, from).reverse(), options).finished;
}

// The Orbi that comes along: busy while it loads and restarts, happy once it is there.
const head = (text, state) => `<div class="up-head"><span class="orbi" data-orbi="nova" data-size="72" data-state="${state}"></span><p>${esc(text)}</p></div>`;
const bar = (label, share) => `<div class="up-progress"><div class="loading-bar${share == null ? ' indeterminate' : ''}" role="progressbar" aria-label="${esc(label)}" aria-valuemin="0" aria-valuemax="100"><i></i></div><p>${esc(label)}</p></div>`;
const button = (words, kind, attrs) => `<button type="button" class="btn ${kind}" ${attrs}>${esc(words)}</button>`;

/** What the card says for what the app knows. `failed` is a sentence once an install did not work. */
function content(update, step, failed) {
  const later = button(t('Nicht jetzt', 'Not now'), 'quiet', 'data-close');
  if (failed != null) {
    return { key: 'failed', title: t('Das Update hat nicht geklappt', 'The update did not work'), body: head(failed, 'waiting'),
      foot: `${update?.state === 'ready' ? button(t('Nochmal versuchen', 'Try again'), 'quiet', 'data-retry') : ''}${button('OK', 'primary', 'data-close')}` };
  }
  if (step === 'install') {
    return { key: 'install', title: t('OrbitBot wird aktualisiert …', 'Updating OrbitBot …'), locked: true,
      body: `${head(t('Die App schließt sich gleich und öffnet sich von selbst wieder.', 'The app closes in a moment and opens again by itself.'), 'working')}${bar(t('Neustart …', 'Restarting …'), null)}`, foot: '' };
  }
  if (update?.state === 'move') {
    return { key: 'move', title: update.foreign ? t('Update nicht möglich', 'Update not possible') : t('OrbitBot verschieben', 'Move OrbitBot'),
      body: `${head(update.foreign ? t(`Version ${update.version} ist da. Dein Konto darf OrbitBot auf diesem Mac nicht ersetzen. Melde dich mit dem Konto an, das es installiert hat, oder lade die neue Version von GitHub.`, `Version ${update.version} is here. Your account may not replace OrbitBot on this Mac. Sign in with the account that installed it, or download the new version from GitHub.`) : t(`Version ${update.version} ist da. Beende OrbitBot, zieh es in den Ordner „Programme“ und öffne es dort. Dann kann es sich aktualisieren.`, `Version ${update.version} is here. Quit OrbitBot, drag it into the “Applications” folder and open it there. Then it can update itself.`), 'waiting')}`,
      foot: button('OK', 'primary', 'data-close') };
  }
  if (update?.state === 'ready') {
    return { key: 'ready', title: t('Update bereit', 'Update ready'),
      body: `${head(t(`OrbitBot startet kurz neu und bringt App und Server auf Version ${update.version}. Deine Orbis und Chats sind danach genau da, wo du sie gelassen hast.`, `OrbitBot restarts briefly and brings the app and the server to version ${update.version}. Your Orbis and chats are then exactly where you left them.`), 'blick')}${update.notes?.length ? notesList(update.notes) : ''}`,
      foot: `${later}${button(t('Aktualisieren', 'Update'), 'primary', 'data-go')}` };
  }
  // downloading or preparing
  const share = update?.state === 'downloading' ? update.percent / 100 : null;
  return { key: update?.state === 'preparing' ? 'preparing' : 'downloading', title: t('Neue Version wird geladen', 'Loading the new version'), share,
    body: `${head(t('Du kannst die Karte schließen, das Laden läuft weiter.', 'You can close this card, the download goes on.'), 'working')}${bar(updateLabel(update), share)}`,
    foot: '' }; // closing is the X and Escape
}

const COMING = ['downloading', 'preparing', 'ready', 'move'];

/** Opens the card (or brings the open one up to date). Resolves once it is closed or an install did not work. */
export function openUpdate({ failed = null } = {}) {
  const update = known;
  if (failed == null && !COMING.includes(update?.state)) return Promise.resolve();
  if (card?.ctl.layer.isConnected) { card.show(failed); return card.done; }
  let step = '', error = failed, shown = '', stop = () => {}, settle;
  const done = new Promise(resolve => { settle = resolve; });
  const from = source();
  const first = content(update, step, error);
  const ctl = modal({
    title: first.title, className: 'anchored update-card', layerClass: 'up-layer', role: 'alertdialog', closable: true,
    body: '<div class="up-content"></div>', foot: '<span></span>', leave: shrink,
    onClose: () => { card = null; stop(); settle(); },
  });
  const element = ctl.card, body = element.querySelector('.up-content'), foot = element.querySelector('.dialog-footer');
  const heading = element.querySelector('h2');
  function draw(next = content(known, step, error)) {
    heading.textContent = next.title;
    heading.title = next.title;
    ctl.lock(!!next.locked);
    foot.hidden = !next.foot;
    const same = shown === next.key;
    if (same && next.share != null) { // only the progress moved
      setBar(body.querySelector('.loading-bar'), next.share);
      body.querySelector('.up-progress p').textContent = updateLabel(known);
      return;
    }
    const change = () => {
      body.innerHTML = next.body;
      mountAll(body);
      foot.innerHTML = next.foot;
      if (next.share != null) setBar(body.querySelector('.loading-bar'), next.share);
    };
    if (shown) glideHeight(element, change); else change();
    shown = next.key;
    (foot.querySelector('.btn.primary') || foot.querySelector('.btn') || element).focus?.({ preventScroll: true });
  }
  async function install() {
    step = 'install';
    error = null;
    draw();
    try { await nativeInvoke('app_update_install'); } // the app quits: this page does not hear the end
    catch (problem) {
      step = '';
      error = sentence(problem, t('Es wurde nichts geändert. Versuch es später nochmal.', 'Nothing was changed. Please try again later.'));
      draw();
      read();
      settle();
    }
  }
  foot.addEventListener('click', event => {
    if (event.target.closest('[data-go], [data-retry]')) install();
  });
  stop = onAppUpdates(state => {
    if (step === 'install') return;
    if (error == null && state?.state === 'error' && state.error) error = state.error;
    if (error != null || COMING.includes(state?.state)) draw();
  });
  draw(first);
  place(element, from);
  if (reducedMotion()) element.parentElement.animate({ opacity: [0, 1] }, { duration: 160 });
  else if (from) grow(element, from);
  card = { ctl, done, show: sentence_ => { if (sentence_ != null) { error = sentence_; draw(); } } };
  return done;
}

const sayFailed = text => openUpdate({ failed: text });
