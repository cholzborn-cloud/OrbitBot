// A newer version of the Mac app (ADR 42): what the app knows about it, and the question before it restarts into it.
// The app looks, loads and checks by itself; this page only asks how far it is. In a browser, and in a Mac app from
// before 0.5.13, there is nothing to ask: `appUpdates()` stays null.
import { hasNative, nativeInvoke, toast } from './app.js';
import { confirmDialog, esc, modal } from './ui.js';
import { t } from './i18n.js';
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

const sayFailed = text => modal({
  title: t('Das Update hat nicht geklappt', 'The update did not work'), text,
  foot: '<button type="button" class="btn primary" data-close>OK</button>', start: '.dialog-footer [data-close]', role: 'alertdialog',
});

export async function openUpdate() {
  const update = known;
  if (update?.state === 'move') {
    await confirmDialog({
      title: update.foreign ? t('Update nicht möglich', 'Update not possible') : t('OrbitBot verschieben', 'Move OrbitBot'),
      text: update.foreign ? t(`Version ${update.version} ist da. Dein Konto darf OrbitBot auf diesem Mac nicht ersetzen. Melde dich mit dem Konto an, das es installiert hat, oder lade die neue Version von GitHub.`, `Version ${update.version} is here. Your account may not replace OrbitBot on this Mac. Sign in with the account that installed it, or download the new version from GitHub.`) : t(`Version ${update.version} ist da. Beende OrbitBot, zieh es in den Ordner „Programme“ und öffne es dort. Dann kann es sich aktualisieren.`, `Version ${update.version} is here. Quit OrbitBot, drag it into the “Applications” folder and open it there. Then it can update itself.`),
      confirm: 'OK', cancel: t('Schließen', 'Close'),
    });
    return;
  }
  if (update?.state !== 'ready') return;
  const yes = await confirmDialog({
    title: t('Update bereit', 'Update ready'), className: 'medium wn',
    body: `<p>${esc(t(`OrbitBot startet kurz neu und bringt App und Server auf Version ${update.version}. Deine Orbis und Chats sind danach genau da, wo du sie gelassen hast.`, `OrbitBot restarts briefly and brings the app and the server to version ${update.version}. Your Orbis and chats are then exactly where you left them.`))}</p>${update.notes?.length ? notesList(update.notes) : ''}`,
    confirm: t('Aktualisieren', 'Update'), cancel: t('Nicht jetzt', 'Not now'),
  });
  if (!yes) return;
  const wait = modal({ title: t('OrbitBot wird aktualisiert …', 'Updating OrbitBot …'), text: t('Die App schließt sich gleich und öffnet sich von selbst wieder.', 'The app closes in a moment and opens again by itself.'), closable: false });
  try { await nativeInvoke('app_update_install'); } // the app quits: this page does not hear the end
  catch (error) {
    wait.close();
    sayFailed(sentence(error, t('Es wurde nichts geändert. Versuch es später nochmal.', 'Nothing was changed. Please try again later.')));
    read();
  }
}
