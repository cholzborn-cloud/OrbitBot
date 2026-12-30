// A newer version of the Mac app (ADR 42): what the app knows about it, and the question before it restarts into it.
// The app looks, loads and checks by itself; this page only asks how far it is. In a browser, and in a Mac app from
// before 0.5.13, there is nothing to ask: `appUpdates()` stays null.
import { hasNative, nativeInvoke, store, toast } from './app.js';
import { closeButton, curve, esc, modal, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { mountAll } from './orbi.js';
import { mainFigure, openWhatsNew, RELEASE } from './whats-new.js';

const CALM_MS = 60_000, BUSY_MS = 1000;
let known = null; // { state, version, percent, notes, error }
let looking = null; // the running look by hand
let timer = 0;
const listeners = new Set();

export const appUpdates = () => known;
export const isLooking = () => !!looking;
export function onAppUpdates(listener) { listeners.add(listener); return () => listeners.delete(listener); }

const notify = () => { for (const listener of listeners) listener(known); };

function learn(next) {
  if (JSON.stringify(next) === JSON.stringify(known)) return;
  known = next;
  notify();
}

/** Learns what the app answered; true once when it had to put the version from before back. */
function learnStatus({ cameBack, ...state }) { learn(state); return !!cameBack; }

async function read() {
  clearTimeout(timer);
  let status = null;
  try { status = await nativeInvoke('app_update_status'); } catch { /* an older app does not know the command */ }
  if (status?.state) {
    if (learnStatus(status)) sayFailed(t('Du nutzt weiter die Version von vorher, es ist nichts verloren. Versuch es später noch einmal.', 'You keep using the version from before, nothing is lost. Try again later.'));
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

/** One look at a time, whoever asks: resolves with '' or the sentence why nothing could be found out. */
function look() {
  looking ??= (async () => {
    await null; // `looking` is set before anyone is told
    notify();
    read(); // a found version loads at once: show how far it is
    try { learnStatus(await nativeInvoke('app_update_check')); return ''; }
    catch (error) { return sentence(error, t('Die Suche nach Updates hat nicht geklappt. Versuch es noch einmal.', 'Looking for updates did not work. Try again.')); }
    finally { looking = null; notify(); }
  })();
  return looking;
}

/** Looks now. `tell` answers in a window (the menu of the Mac app); in the settings the row says it. Returns whether the look worked. */
export async function lookForUpdate(tell = false) {
  const problem = await look();
  if (problem) toast(problem, true);
  else if (tell) {
    if (known?.state === 'error') toast(known.error, true);
    else if (known?.state === 'ready' || known?.state === 'move') openUpdate();
    else if (known?.state === 'none') modal({
      title: t('OrbitBot ist auf dem neuesten Stand', 'OrbitBot is up to date'), text: t(`Du nutzt Version ${RELEASE.version}.`, `You are using version ${RELEASE.version}.`),
      foot: '<button type="button" class="btn primary" data-close>OK</button>', start: '.dialog-footer [data-close]',
    });
  }
  return !problem;
}

/** The words of the button while a version is on its way or ready. */
export function updateLabel(update = known) {
  if (update?.state === 'downloading') return t(`Update wird heruntergeladen … ${update.percent} %`, `Downloading the update … ${update.percent} %`);
  if (update?.state === 'preparing') return t('Update wird vorbereitet …', 'Preparing the update …');
  if (update?.state === 'ready') return t('Zum Aktualisieren neu starten', 'Restart to update');
  if (update?.state === 'move') return t(`Version ${update.version} ist da`, `Version ${update.version} is here`);
  return '';
}

/* The card. One small window for the whole update: it grows out of the blue button and lies over the sidebar's foot. It
   shows how far the download is, then what is new and the question, says when the app restarts or what went wrong, and
   goes back into the button. Closing it never stops the download. */

let card = null; // { ctl, show, done } of the open card
const NEWS = 3; // so many points stand in the card; the window with all of them is one click away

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

/** Inside the sidebar's edges, over its foot; without a visible button, or beside a narrow sidebar, in that corner. */
function place(element, from) {
  const side = from && document.querySelector('.side')?.getBoundingClientRect();
  const wide = side?.width >= 296;
  const width = Math.min(innerWidth - 16, wide ? Math.min(380, side.width - 16) : 320);
  element.style.width = `${width}px`;
  element.style.left = `${Math.max(8, Math.min(innerWidth - width - 8, side ? side.left + 8 : 8))}px`;
  element.style.bottom = `${Math.max(8, from ? innerHeight - from.bottom - 4 : 16)}px`;
}

// The clip reaches 48 px past the card at the end, so that its shadow grows along with it.
function clips(element, from) {
  const to = element.getBoundingClientRect();
  const inset = [from.top - to.top, to.right - from.right, to.bottom - from.bottom, from.left - to.left].map(value => `${value}px`).join(' ');
  return [{ clipPath: `inset(${inset} round ${from.height / 2}px)` }, { clipPath: 'inset(-48px round 60px)' }];
}

const parts = element => [...element.querySelectorAll('.up-content > *')];

/** From one step to the next: the old words and buttons fade where they stood, the new ones come up into their place, and
 *  the card grows or shrinks at its upper edge. */
function handOver(element, before, after, height) {
  if (reducedMotion()) return;
  for (const [old, box] of before) {
    old.style.cssText = `position:absolute;left:${box.x}px;top:${box.y}px;width:${box.w}px;height:${box.h}px;margin:0;pointer-events:none;z-index:3`;
    old.setAttribute('aria-hidden', 'true');
    old.setAttribute('inert', '');
    for (const button of old.querySelectorAll('button')) for (const name of ['data-go', 'data-force', 'data-retry']) button.removeAttribute(name);
    // Before the content, so that the last of its kind in the card is always the one that counts.
    element.querySelector('.up-content').before(old);
    const gone = old.animate({ opacity: [1, 0] }, { duration: ms(100), easing: curve('orbit-ease'), fill: 'forwards' });
    gone.finished.then(() => old.remove(), () => old.remove());
  }
  // A moment later, so that two sentences are never read on top of each other.
  for (const part of after) part.animate([{ opacity: 0, translate: '0 4px' }, { opacity: 1, translate: '0 0' }], { duration: ms(150), delay: ms(80), easing: curve('orbit-ease-out'), fill: 'backwards' });
  const now = element.offsetHeight;
  if (Math.abs(now - height) > 1) element.animate({ height: [`${height}px`, `${now}px`] }, { duration: ms(240), easing: curve('orbit-ease-out') });
}

/** Only the button of a ready version is blue: from the grey ring the card grows white, and goes back the same way. */
const blueButton = element => element.dataset.state === 'ready';

function grow(element, from) {
  const options = { duration: ms(320), easing: curve('orbit-ease-out') };
  element.animate(clips(element, from), options);
  if (blueButton(element)) element.querySelector('.up-blue').animate({ opacity: [1, 0] }, { ...options, easing: 'ease-out' });
  for (const part of parts(element)) part.animate({ opacity: [0, 1] }, { duration: ms(200), delay: ms(140), easing: 'ease-out', fill: 'backwards' });
}

/** The way back into the button. */
function shrink(layer) {
  layer.style.display = 'block';
  layer.style.pointerEvents = 'none';
  const element = layer.firstElementChild, from = source(layer);
  // Reduced motion: it only fades, nothing grows or shrinks. A fixed length, the tempo is zero there.
  if (reducedMotion()) return layer.animate({ opacity: [1, 0] }, { duration: 120, fill: 'forwards' }).finished;
  if (!from) return layer.animate({ opacity: [1, 0] }, { duration: ms(160), fill: 'forwards' }).finished;
  const options = { duration: ms(260), easing: curve('orbit-ease-out'), fill: 'forwards' };
  for (const part of parts(element)) part.animate({ opacity: [1, 0] }, { ...options, duration: ms(100) });
  if (blueButton(element)) element.querySelector('.up-blue').animate({ opacity: [0, 1] }, options);
  return element.animate(clips(element, from).reverse(), options).finished;
}

/** Quitting stops what Orbis do on this Mac and the server running on it. */
const working = () => store.get().bots.filter(bot => bot.working && !bot.paused).length;

/** What the card says for what the app knows, null when there is nothing to say. `failed` is a sentence once something
 *  did not work. `share` is the real share of the download (0..1), null while its size is unknown, undefined while
 *  nothing runs. `notes`: what is new stands in it. */
function content(update, step, failed, searching) {
  const action = (words, attrs) => `<button type="button" class="btn primary up-go" ${attrs}>${esc(words)}</button>`;
  if (step === 'install') return { key: 'install', title: t('OrbitBot wird aktualisiert …', 'Updating OrbitBot …'), label: t('Startet neu', 'Restarting'), share: null, locked: true };
  if (searching) return { key: 'searching', title: t('Suche …', 'Looking …'), label: t('Suche …', 'Looking …'), share: null };
  if (failed != null) {
    return { key: 'failed', title: t('Das Update hat nicht geklappt', 'The update did not work'), label: t('Update gescheitert', 'Update failed'), detail: failed,
      action: action(t('Erneut versuchen', 'Try again'), 'data-retry') };
  }
  if (update?.state === 'move') {
    return { key: 'move', title: update.foreign ? t('Update nicht möglich', 'Update not possible') : t('OrbitBot verschieben', 'Move OrbitBot'),
      label: t(`OrbitBot ${update.version} ist da`, `OrbitBot ${update.version} is here`),
      detail: update.foreign ? t('Dein Konto darf OrbitBot hier nicht ersetzen. Nutze das Konto, das es installiert hat.', 'Your account may not replace OrbitBot here. Use the account that installed it.')
        : t('Zieh OrbitBot in den Ordner „Programme“ und öffne es dort.', 'Drag OrbitBot into the “Applications” folder and open it there.') };
  }
  if (update?.state === 'ready') {
    const restarts = t('Startet kurz neu', 'Restarts briefly'), busy = step === 'ask' ? working() : 0;
    if (busy) {
      const words = t(`${busy} ${busy === 1 ? 'Orbi arbeitet' : 'Orbis arbeiten'} noch`, `${busy} ${busy === 1 ? 'Orbi is' : 'Orbis are'} still working`);
      return { key: 'working', title: words, label: words, detail: restarts, notes: true, action: action(t('Trotzdem', 'Anyway'), 'data-force') };
    }
    return { key: 'ready', title: t('Update bereit', 'Update ready'), label: t(`OrbitBot ${update.version} ist da`, `OrbitBot ${update.version} is here`), detail: restarts, notes: true,
      action: action(t('Aktualisieren', 'Update'), 'data-go') };
  }
  if (update?.state === 'downloading') {
    return { key: 'downloading', title: t('Neue Version wird geladen', 'Loading the new version'), label: t('Wird geladen', 'Downloading'),
      share: Number.isFinite(update.percent) ? update.percent / 100 : null };
  }
  if (update?.state !== 'preparing') return null;
  return { key: 'preparing', title: t('Neue Version wird geladen', 'Loading the new version'), label: t('Wird vorbereitet', 'Getting ready'), share: null };
}

/** The restart: the blue of the button floods the card, and the Orbi hops from its corner into the middle. */
function restart(element, figure, start, pressed) {
  const box = element.getBoundingClientRect(), end = figure.getBoundingClientRect();
  const at = `${pressed.left + pressed.width / 2 - box.left}px ${pressed.top + pressed.height / 2 - box.top}px`;
  element.querySelector('.up-blue').animate({ clipPath: [`circle(0 at ${at})`, `circle(150% at ${at})`] }, { duration: ms(420), easing: curve('orbit-ease-out') });
  const x = start.left + start.width / 2 - end.left - end.width / 2, y = start.top + start.height / 2 - end.top - end.height / 2;
  figure.animate([{ translate: `${x}px ${y}px`, scale: '1' }, { translate: `${x * .3}px ${y * .5 - 12}px`, scale: '1.42 1.6', offset: .5 },
    { translate: '0 0', scale: '1.62 1.38', offset: .82 }, { translate: '0 0', scale: '1.5' }], { duration: ms(480), easing: curve('orbit-ease-out') });
}

const COMING = ['downloading', 'preparing', 'ready', 'move'];

/** The first points of what is new, and the way to all of them. The words come from outside: only as text. */
function newsHtml(notes) {
  const titles = (Array.isArray(notes) ? notes : []).map(([title]) => title).filter(Boolean);
  return titles.length ? `<ul>${titles.slice(0, NEWS).map(title => `<li>${esc(title)}</li>`).join('')}</ul><button type="button" class="up-news">${esc(t('Alles Neue ansehen', 'See everything new'))}${svg('chevr', 14)}</button>` : '';
}

/** Opens the card (or brings the open one up to date). Resolves once it is closed or an install did not work. */
export function openUpdate({ failed = null } = {}) {
  const update = known;
  if (failed == null && !COMING.includes(update?.state) && update?.state !== 'error') return Promise.resolve();
  if (card?.ctl.layer.isConnected) { card.show(failed); return card.done; }
  let step = '', error = failed ?? (update?.state === 'error' ? update.error : null), retrying = false, shown = '', stop = () => {}, settle;
  let phase = '', level = null; // what the card last showed, and how full it was
  // A failure told from outside is said only once: the app loading that version again by itself must not wipe it.
  let told = failed != null;
  const done = new Promise(resolve => { settle = resolve; });
  const from = source();
  const searching = () => (retrying || isLooking()) && !COMING.includes(known?.state);
  const first = content(update, step, error, searching());
  const ctl = modal({
    title: first.title, className: 'anchored update-card', layerClass: 'up-layer', role: 'alertdialog',
    body: `<span class="up-blue" aria-hidden="true"></span><div class="up-content">
      <div class="up-head"><span class="up-fig" aria-hidden="true">${mainFigure(40)}</span><span class="up-text"></span><span class="up-side"></span>
        ${closeButton({ className: 'up-x', attrs: 'data-close' })}</div>
      <span class="up-fill"><i></i></span><div class="up-list"></div><div class="up-foot"></div></div>`,
    start: '.up-go', leave: shrink,
    onClose: () => { card = null; stop(); settle(); },
  });
  const element = ctl.card, find = selector => element.querySelector(selector);
  find('.dialog-header > .x').remove(); // the card has its own X; Escape and a click beside it still close
  const heading = find('h2'), text = find('.up-text'), aside = find('.up-side'), fill = find('.up-fill'), list = find('.up-list'), foot = find('.up-foot');
  mountAll(element);
  function draw() {
    const next = content(known, step, error, searching());
    if (!next) { ctl.close(); return; }
    // Where the old words stand, measured before anything of the next step is drawn.
    const changed = phase && phase !== next.key && !reducedMotion();
    const around = element.getBoundingClientRect(), pieces = [text, aside, list, foot];
    const old = pieces.map(part => part.innerHTML);
    const before = changed ? pieces.map(part => {
      const box = part.getBoundingClientRect();
      return [part.cloneNode(true), { x: box.left - around.left, y: box.top - around.top, w: box.width, h: box.height }];
    }) : [];
    heading.textContent = next.title;
    find('.up-x').hidden = !!next.locked;
    ctl.lock(!!next.locked);
    element.dataset.state = next.key;
    // The fill is the progress bar, only while something runs.
    const running = next.share !== undefined;
    // It only moves on while something loads: ready and restarting keep it full, and it fades rather than running back.
    const unknown = next.share === null && ['downloading', 'searching'].includes(next.key);
    const full = next.share ?? (['preparing', 'ready', 'working', 'install'].includes(next.key) ? 1 : null);
    fill.classList.toggle('indeterminate', unknown);
    fill.classList.toggle('gone', ['ready', 'working', 'move', 'failed'].includes(next.key));
    if (full != null && full !== level) {
      // A first look and a new try start where they are, without a glide from somewhere else.
      const jump = level == null || full < level;
      fill.classList.toggle('jump', jump);
      fill.style.setProperty('--share', full);
      if (jump) { fill.getBoundingClientRect(); fill.classList.remove('jump'); }
      level = full;
    }
    for (const [name, value] of [['role', 'progressbar'], ['aria-label', next.label], ['aria-valuemin', '0'], ['aria-valuemax', '100']]) {
      if (running) fill.setAttribute(name, value); else fill.removeAttribute(name);
    }
    if (next.share != null) fill.setAttribute('aria-valuenow', Math.round(next.share * 100)); else fill.removeAttribute('aria-valuenow');
    const view = [next.key, next.title, next.detail].join('\n');
    if (shown === view) { // only the progress moved
      if (next.share != null) aside.textContent = percent(next.share);
      return;
    }
    shown = view;
    const first = !phase;
    phase = next.key;
    text.innerHTML = `<b>${esc(next.label)}</b>${next.detail ? `<small>${esc(next.detail)}</small>` : ''}`;
    aside.innerHTML = next.share != null ? esc(percent(next.share)) : '';
    list.innerHTML = next.notes ? newsHtml(known?.notes) : '';
    foot.innerHTML = next.action || '';
    // The restart fills the card as it stands; every other step has its own height.
    element.style.height = next.key === 'install' ? `${around.height}px` : '';
    if (changed) {
      const moved = pieces.map((part, i) => part.innerHTML !== old[i]); // what stays the same stands still
      handOver(element, before.filter(([part], i) => moved[i] && part.childNodes.length), pieces.filter((_, i) => moved[i]), around.height);
    }
    // Whoever reads in the window over the card stays there: the next Enter would otherwise restart the app. A click into
    // that window's text leaves the keyboard on the page itself, so which window lies on top counts as well.
    if (!first && [...document.querySelectorAll('.modal.open')].at(-1) !== ctl.layer) return;
    const at = document.activeElement;
    if (!first && at && at !== document.body && !element.contains(at)) return;
    // Not on "Anyway": a second Enter or click must not restart over working Orbis.
    ((next.key !== 'working' && foot.querySelector('button')) || (next.locked ? element : find('.up-x')))?.focus?.({ preventScroll: true });
  }
  const percent = share => t(`${Math.round(share * 100)} %`, `${Math.round(share * 100)}%`);
  async function install() {
    step = 'install';
    error = null;
    const figure = find('.up-fig'), start = figure.getBoundingClientRect(), pressed = foot.getBoundingClientRect();
    draw();
    if (!reducedMotion()) restart(element, figure, start, pressed);
    try { await nativeInvoke('app_update_install'); } // the app quits: this page does not hear the end
    catch (problem) {
      step = '';
      error = sentence(problem, t('Es wurde nichts geändert. Versuch es später noch einmal.', 'Nothing was changed. Try again later.'));
      draw();
      read();
      settle();
    }
  }
  /** Restarts, but says first who is still at work. */
  function go() {
    error = null;
    told = false;
    if (step !== 'ask' && working()) { step = 'ask'; draw(); return; }
    install();
  }
  function retry() {
    retrying = true;
    error = null;
    told = false;
    draw();
    look().then(problem => {
      retrying = false;
      if (!element.isConnected) return;
      error = problem || (known?.state === 'error' ? known.error : null);
      draw();
    });
  }
  // Nor may that second press hand it the keyboard, for the Enter that might follow.
  element.addEventListener('mousedown', event => { if (event.detail > 1 && event.target.closest('[data-force]')) event.preventDefault(); });
  element.addEventListener('click', event => {
    if (event.target.closest('[data-go]')) go();
    // "Anyway" stands where "Update" was: the second click of a double click must not answer it.
    else if (event.target.closest('[data-force]')) { if (event.detail < 2) install(); }
    else if (event.target.closest('.up-news')) openWhatsNew({ version: known.version, notes: known.notes });
    else if (event.target.closest('[data-retry]')) {
      // A version that lies ready is installed again, else the app looks and loads anew.
      if (known?.state === 'ready') go(); else retry();
    }
  });
  const stopUpdates = onAppUpdates(state => {
    if (step === 'install') return;
    if (isLooking()) told = false; // the user looks by hand (the menu of the Mac app): that answer counts
    // While the app looks, it still reports the old failure; a version on its way ends it.
    if (COMING.includes(state?.state)) { if (!told) error = null; }
    else if (retrying) return;
    else if (!isLooking()) {
      if (state?.state === 'error') { error = state.error; told = false; }
      else if (shown.startsWith('searching')) error = null;
    }
    if (state?.state !== 'ready') step = '';
    draw();
  });
  const stopStore = store.subscribe(() => {
    if (step !== 'ask') return;
    if (!working()) step = '';
    draw();
  });
  stop = () => { stopUpdates(); stopStore(); };
  draw();
  place(element, from);
  if (reducedMotion()) element.parentElement.animate({ opacity: [0, 1] }, { duration: 160 });
  else if (from) grow(element, from);
  card = { ctl, done, show: sentence_ => { if (sentence_ != null) { error = sentence_; told = true; draw(); } } };
  return done;
}

const sayFailed = text => openUpdate({ failed: text });
