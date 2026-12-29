// In-app sign-in for the programs (Claude Code, Codex, Cursor): the server runs the login,
// this dialog shows the link, the device code or a field for the code from the browser.
// Built from the shared 400 px dialog (Figma 03_13a).
import { api, hasNative, onThisMac } from './core/app.js';
import { harnessName } from './core/models.js';
import { esc, copyText, germanError, loadingRing, loadingBar, setBar, modal } from './core/ui.js';
import { brandLogo, svg } from './core/icons.js';
import { t, serverText } from './core/i18n.js';

// The Mac app hands every outside link to the default browser (main.rs on_navigation), even
// without a click, so the sign-in page can open by itself there.


/** The program's logo in a rounded tile (20–24 px mark). */
export const logoTile = (id, size = 24) => `<span class="lg-logo" aria-hidden="true">${brandLogo(id, size) || esc(harnessName(id).charAt(0))}</span>`;

/** How long the server may be out of reach before a dialog gives up. A new Wi-Fi, a tunnel that connects again or a Mac that
 *  wakes up takes longer than a few reads, and the job goes on without the dialog. */
const LOST_LIMIT = 60000;

// Poll only after the previous read has settled. A closed dialog ignores even an in-flight reply.
function watchJob(id, interval, render, fail) {
  let stopped = false, timer, lostAt = 0; // lostAt: the first failed read since the last good one
  const poll = async () => {
    try {
      const state = await api(`logins/${encodeURIComponent(id)}`, 'GET', undefined, true, 10_000);
      if (stopped) return;
      if (!['running', 'done', 'failed'].includes(state?.status)) throw new Error('Invalid job status');
      render(state);
      if (stopped || state.status !== 'running') return;
      lostAt = 0;
    } catch (error) {
      if (stopped) return;
      lostAt ||= Date.now();
      if ((error?.status >= 400 && error.status < 500 && error.status !== 429) || Date.now() - lostAt > LOST_LIMIT) {
        fail(t('Der Status konnte nicht abgerufen werden. Öffne das Fenster erneut, um es noch einmal zu versuchen.', 'Could not read the status. Reopen the window to try again.'));
        return;
      }
    }
    timer = setTimeout(poll, interval);
  };
  poll();
  return () => { stopped = true; clearTimeout(timer); };
}

const byId = list => Object.fromEntries(list.map(entry => [entry.id, entry]));

/** Sign-in state of all programs, or null when it could not be read: that is not "nothing installed". Never throws. */
export async function loadAuth() {
  try { return byId((await api('harnesses/auth', 'GET', undefined, true)).harnesses); }
  catch { return null; }
}

/** The server's last checked sign-in state at once (the live check of the programs takes seconds), or null before its first
 *  check; never throws. Show it while `loadAuth()` runs, never instead of it. */
export async function loadKnownAuth() {
  try {
    const known = await api('harnesses/auth?known=1', 'GET', undefined, true);
    return known.cached ? byId(known.harnesses) : null;
  } catch { return null; }
}

/**
 * Installs or updates all programs on the server (Docker: rebuilds the Orbi image with the latest
 * versions). Shows the progress in a dialog; resolves true when it worked.
 */
export function openInstall() {
  return new Promise(resolve => {
    let stop, closed = false, result = false;
    const { layer } = modal({
      title: t('Programme installieren', 'Install programs'), className: 'lg-dialog',
      body: `<div class="lg-logos">${(onThisMac() ? ['claude', 'codex'] : ['claude', 'codex', 'cursor', 'antigravity']).map(id => logoTile(id)).join('')}</div>
      <p class="lg-text">${t('Die fehlenden Programme werden installiert.', 'The missing programs are being installed.')} ${t('Das dauert einige Minuten.', 'This takes a few minutes.')}</p>
      <div class="lg-progress">${loadingBar()}<span class="lg-row">${t('Wird vorbereitet …', 'Getting ready …')}</span></div>
      <p class="lg-next">${svg('check', 14)}<span>${onThisMac() ? t('Du kannst dieses Fenster schließen und weitermachen. Die Installation läuft weiter, solange OrbitBot offen ist.', 'You can close this window and carry on. The installation keeps running while OrbitBot is open.') : t('Du kannst dieses Fenster schließen und weitermachen. Die Installation läuft auf dem Server weiter.', 'You can close this window and carry on. The installation keeps running on the server.')}</span></p>
      <p class="dialog-error" role="alert" hidden></p>
      <details class="chat-details lg-why" hidden><summary>${t('Details', 'Details')}${svg('chevd', 14)}</summary><p></p></details>`,
      foot: `<button type="button" class="btn primary" data-close>${t('Im Hintergrund weiter', 'Continue in the background')}</button>`,
      onClose: () => { closed = true; stop?.(); resolve(result); },
    });
    const $ = selector => layer.querySelector(selector);
    const end = (ok, message) => {
      if (closed) return;
      result = ok;
      $('.lg-progress').hidden = true;
      $('.lg-next').hidden = true;
      $('.lg-text').textContent = ok ? t('Alle Programme sind installiert. Melde dich jetzt bei den Programmen an, die du nutzen willst.', 'All programs are installed. Now sign in to the programs you want to use.') : '';
      if (!ok) { $('.dialog-error').hidden = false; $('.dialog-error').textContent = message; }
      const done = $('.dialog-footer [data-close]');
      done.textContent = t('Fertig', 'Done');
      done.focus();
    };
    const render = state => {
      if (state.status === 'done') return end(true);
      if (state.status === 'failed') {
        const general = t('Die Installation hat nicht geklappt. Versuch es noch einmal.', 'The installation did not work. Try again.');
        // Straight on the Mac the server says it in the user's language already (programs.rs `Failure::shown`); elsewhere it is raw output.
        return end(false, onThisMac() ? state.error || general : germanError(state.error || '', general));
      }
      $('.lg-row').textContent = typeof state.progress === 'number' ? t(`${Math.round(state.progress * 100)} % geladen`, `${Math.round(state.progress * 100)}% downloaded`) : t('Wird geladen …', 'Downloading …');
      setBar($('.loading-bar'), state.progress);
    };
    api('harnesses/install', 'POST', {}, true)
      .then(() => { if (!closed) stop = watchJob('install', 2000, render, message => end(false, message)); })
      .catch(error => end(false, germanError(error, t('Die Installation hat nicht geklappt.', 'The installation did not work.'))));
  });
}

/** How long the sign-in may take to show its link or code before the dialog says it takes too long. */
const PREPARE_LIMIT = 20000;
/** How long a sent code may be checked. Claude Code itself gives up on its service after 30 s and says so
 *  (measured with 2.1.352): the field must not come back before that, the code may still be fine. */
const CODE_LIMIT = 40000;

/** What Claude Code says at once about a text that is no whole code (2.1.352); it then waits for the right one. '' for
 *  anything else, also while it checks a code. */
function codeProblem(tail = '') {
  if (tail.includes('Finishing')) return '';
  if (tail.includes('look like the full code')) return t('Das ist nicht der ganze Code. Kopiere ihn noch einmal komplett, mit dem # in der Mitte.', 'That is not the whole code. Copy all of it again, with the # in the middle.');
  if (tail.includes('web address, not the code')) return t('Das ist eine Internetadresse, nicht der Code. Kopiere den Code, den die letzte Seite im Browser zeigt.', 'That is a web address, not the code. Copy the code that the last page in the browser shows.');
  return '';
}

/** Opens the sign-in dialog. Resolves true once the program is signed in. With `onKey` a failed
 *  sign-in also offers the program's own API key. */
export function openLogin(harness, { onKey } = {}) {
  const name = harnessName(harness);
  return new Promise(resolve => {
    let retry = false, useKey = false;
    let session = null, stop, opened = false, tried = false, sent = false, rejected = false, done = false, terminal = false;
    let startedAt = 0, slow = false; // when the server started the sign-in; slow: the 'takes too long' line is shown
    const { layer, close } = modal({
      title: t(`${name} anmelden`, `Sign in to ${name}`), className: 'lg-dialog lg-signin', outsideCloses: false, // the click that comes back from the browser must not end the sign-in
      body: `<div class="lg-stage" data-stage="preparing"><span class="lg-halo" aria-hidden="true"></span>${logoTile(harness, 34)}<span class="lg-badge" aria-hidden="true">${svg('check', 16)}</span></div>
      <ol class="lg-steps" aria-hidden="true">${[t('Öffnen', 'Open'), t('Anmelden', 'Sign in'), t('Fertig', 'Done')].map((label, index) => `<li${index ? '' : ' aria-current="step"'}><i></i>${label}</li>`).join('')}</ol>
      <div class="lg-waiting">${loadingRing(18)}<div class="lg-column"><p class="lg-text">${t('Anmeldung wird vorbereitet …', 'Getting the sign-in ready …')}</p><p class="lg-wait" hidden aria-hidden="true">${t('Wartet auf dich im Browser …', 'Waiting for you in the browser …')}</p></div></div>
      <div class="lg-code" hidden><span></span><button type="button" class="btn small lg-copy" data-copy aria-label="${t('Kopieren', 'Copy')}"><span class="lg-k1" aria-hidden="true">${t('Kopieren', 'Copy')}</span><span class="lg-k2" aria-hidden="true">${svg('check', 14)}${t('Kopiert', 'Copied')}</span></button></div>
      <span class="sr-only" data-copy-status role="status"></span><p class="dialog-error" data-copy-error role="alert" hidden></p>
      <form class="lg-input" hidden><input class="field" autocomplete="off" spellcheck="false" placeholder="${t('Code aus dem Browser einfügen', 'Paste the code from the browser')}" aria-label="${t('Code aus dem Browser', 'Code from the browser')}"><button class="btn primary" type="submit">${t('Weiter', 'Next')}</button></form>
      <p class="dialog-error" role="alert" hidden></p>
      <details class="chat-details lg-why" hidden><summary>${t('Details', 'Details')}${svg('chevd', 14)}</summary><p></p></details>`,
      foot: `<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button type="button" class="btn quiet" data-own-key hidden>${t('Eigenen Schlüssel nutzen', 'Use your own key')}</button><button type="button" class="btn primary" data-retry hidden>${t('Erneut versuchen', 'Try again')}</button><button type="button" class="btn primary" data-link disabled>${t('Im Browser öffnen', 'Open in browser')}</button>`,
      onClose: ok => {
        done = true;
        stop?.();
        clearTimeout(codeTimer);
        clearTimeout(copyTimer);
        if (!ok && session) api(`logins/${session}`, 'DELETE', undefined, true).catch(() => {});
        if (retry) resolve(openLogin(harness, { onKey })); else { resolve(ok); if (useKey) onKey(); }
      },
    });
    const $ = selector => layer.querySelector(selector);
    let openedAt = 0, codeTimer = 0, copyTimer = 0, typedAt = 0; // typedAt: when the program had the whole code
    const openUrl = url => {
      if (Date.now() - openedAt < 1500) return; // a double click opens one window
      openedAt = Date.now();
      opened = true;
      if (hasNative()) location.assign(url);
      else { const win = window.open(url, '_blank'); if (win) win.opener = null; opened = !!win; } // 'noopener' would always return null
    };
    const finish = ok => { if (!done) close(ok); };
    // The keyboard is always at the next step, once per step: never on "Abbrechen", where an Enter would end the sign-in,
    // and in the field when the user comes back with the code. Whoever moved on to another button stays there.
    const card = layer.firstElementChild;
    card.tabIndex = -1;
    card.focus({ preventScroll: true });
    let step = '';
    const focusStep = next => {
      const at = document.activeElement, link = $('[data-link]');
      if (step === next || !next) return;
      step = next;
      if (at === card || at === link || !layer.contains(at)) (next === 'code' ? $('.lg-input input') : link).focus({ preventScroll: true });
    };
    const errorLine = $('.dialog-error:not([data-copy-error])');
    const fail = message => { errorLine.hidden = false; errorLine.textContent = message; };
    /** The picture above the text: which of the three steps this is, and how it went. */
    const setStage = stage => {
      $('.lg-stage').dataset.stage = stage;
      const at = stage === 'done' ? 2 : stage === 'preparing' || stage === 'open' ? 0 : 1;
      layer.querySelectorAll('.lg-steps li').forEach((item, index) => {
        item.classList.toggle('done', stage === 'done' || index < at);
        if (index === at) item.setAttribute('aria-current', 'step'); else item.removeAttribute('aria-current');
      });
    };
    $('[data-retry]').onclick = () => { retry = true; close(false); };
    $('[data-own-key]').onclick = () => { useKey = true; close(false); };
    const finishPolling = () => {
      terminal = true;
      clearTimeout(codeTimer);
      $('.lg-input').hidden = $('.lg-wait').hidden = $('.lg-code').hidden = true;
      $('.lg-waiting .loading-ring').hidden = true;
      $('[data-link]').disabled = true;
      errorLine.hidden = true;
    };
    const render = state => {
      // A moment later: right after Enter the program still shows what it said about the code before.
      const problem = sent && typedAt && state.status === 'running' && Date.now() - typedAt > 600 && codeProblem(state.tail);
      if (problem) { clearTimeout(codeTimer); askAgain(problem); }
      const link = $('[data-link]');
      link.disabled = !state.url;
      link.textContent = opened ? t('Erneut öffnen', 'Open again') : t('Im Browser öffnen', 'Open in browser');
      link.classList.toggle('primary', !(opened && (state.needsCode || sent)));
      link.onclick = () => { if (state.url) { openUrl(state.url); render(state); } };
      // The Mac app opens the sign-in page by itself; a browser waits for the click (pop-up blockers, no second tab).
      if (hasNative() && state.url && !tried && state.status === 'running') { tried = true; openUrl(state.url); return render(state); }
      // The ring turns only while something happens by itself, not while the field waits for the user.
      $('.lg-waiting .loading-ring').hidden = state.status !== 'running' || (state.needsCode && !sent && !!state.url);
      // Once the browser window is open, show that Orbit is waiting; not while a sent code is being checked.
      $('.lg-wait').hidden = !(opened && state.status === 'running' && !sent);
      // A sign-in that never gets ready (no link, no code) must not look like it is still loading for ever.
      const ready = !!(state.url || state.code || state.needsCode);
      if (ready && slow) { slow = false; errorLine.hidden = true; }
      else if (!ready && state.status === 'running' && !slow && startedAt && Date.now() - startedAt > PREPARE_LIMIT) {
        slow = true;
        fail(onKey ? t('Das dauert zu lange. Brich ab und versuch es noch einmal, oder nutze einen eigenen Schlüssel.', 'This is taking too long. Cancel and try again, or use your own key.')
          : t('Das dauert zu lange. Brich ab und versuch es noch einmal.', 'This is taking too long. Cancel and try again.'));
      }
      setStage(state.status === 'done' ? 'done' : state.status === 'failed' ? 'failed'
        : sent ? 'checking' : !state.url && !state.code && !state.needsCode ? 'preparing' : opened ? 'waiting' : 'open');
      if (state.status === 'done' || state.status === 'failed') $('[data-copy-error]').hidden = true;
      if (state.status === 'done') {
        finishPolling();
        $('.lg-text').textContent = t(`${name} ist angemeldet. Alle Orbis mit ${name} nutzen jetzt diese Anmeldung.`, `${name} is signed in. All Orbis using ${name} now use this sign-in.`);
        setTimeout(() => finish(true), 1200);
        return;
      }
      if (state.status === 'failed') {
        finishPolling();
        $('.lg-text').textContent = t('Die Anmeldung hat nicht geklappt.', 'The sign-in did not work.');
        $('.lg-input').hidden = true;
        offerRetry();
        const general = onKey ? t('Versuch es noch einmal oder nutze einen eigenen Schlüssel.', 'Try again or use your own key.') : t('Versuch es noch einmal.', 'Try again.');
        // The server's own sentences say it all (expired, started again elsewhere, not finished, code refused).
        const ours = /^(Die Anmeldung|Der Code) /.test(state.error || '');
        const known = ours ? serverText(state.error) : germanError(state.error || '', general);
        fail(known);
        // The program's own words, when nothing plainer is known: one tap deeper, they are rarely plain.
        const why = !ours && known === general ? String(state.error || '').trim().slice(0, 200) : '';
        $('.lg-why').hidden = !why;
        $('.lg-why > p').textContent = why;
        return;
      }
      if (state.code) {
        $('.lg-code').hidden = false;
        $('.lg-code > span').textContent = state.code;
        $('.lg-text').textContent = opened
          ? t('Gib im Browserfenster diesen Code ein. OrbitBot wartet hier, bis du fertig bist.', 'Enter this code in the browser window. OrbitBot waits here until you are done.')
          : t('Klicke auf „Im Browser öffnen“ und gib dort diesen Code ein. Danach geht es hier von allein weiter.', 'Click “Open in browser” and enter this code there. After that, it carries on here by itself.');
      } else if (sent) {
        $('.lg-text').textContent = t('Code wird geprüft …', 'Checking the code …');
      } else if (state.needsCode) {
        $('.lg-input').hidden = false;
        // After a code that was not confirmed, this line stays until the next code is sent.
        $('.lg-text').textContent = rejected ? t('Der Code wurde nicht bestätigt.', 'The code was not confirmed.') : opened
          ? t('Melde dich im Browser an. Kopiere dann den Code, den der Browser zeigt, und füge ihn hier ein.', 'Sign in in the browser. Then copy the code the browser shows and paste it here.')
          : t('Klicke auf „Im Browser öffnen“ und melde dich an. Der Browser zeigt dir danach einen Code für dieses Feld.', 'Click “Open in browser” and sign in. The browser then shows you a code for this field.');
      } else if (state.url) {
        $('.lg-text').textContent = opened
          ? t('Melde dich im Browserfenster an. OrbitBot wartet hier, bis du fertig bist.', 'Sign in in the browser window. OrbitBot waits here until you are done.')
          : t('Klicke auf „Im Browser öffnen“ und melde dich an. Danach geht es hier von allein weiter.', 'Click “Open in browser” and sign in. After that, it carries on here by itself.');
      }
      focusStep(sent || !state.url ? '' : opened && state.needsCode ? 'code' : 'link');
    };
    // Shows the field again after a code that was not confirmed.
    const askAgain = message => {
      sent = false; rejected = true;
      setStage('waiting');
      $('.lg-input').hidden = false;
      $('.lg-waiting .loading-ring').hidden = true; // nothing is being checked any more
      $('.lg-text').textContent = t('Der Code wurde nicht bestätigt.', 'The code was not confirmed.');
      fail(message);
      $('.lg-input input').focus({ preventScroll: true });
    };
    const offerRetry = () => { $('[data-link]').hidden = true; $('[data-own-key]').hidden = !onKey; $('[data-retry]').hidden = false; $('[data-retry]').focus(); };
    const stopWithError = message => {
      if (done) return;
      finishPolling();
      setStage('failed');
      offerRetry();
      $('.lg-text').textContent = '';
      fail(message);
    };
    $('[data-copy]').onclick = async () => {
      const button = $('[data-copy]');
      const copied = await copyText($('.lg-code > span').textContent);
      if (done || $('.lg-code').hidden) return;
      clearTimeout(copyTimer);
      button.classList.toggle('copied', copied);
      button.setAttribute('aria-label', copied ? t('Kopiert', 'Copied') : t('Kopieren', 'Copy'));
      $('[data-copy-status]').textContent = copied ? t('Code kopiert.', 'Code copied.') : '';
      $('[data-copy-error]').hidden = copied;
      $('[data-copy-error]').textContent = copied ? '' : t('Kopieren fehlgeschlagen. Markiere den Code und kopiere ihn selbst.', 'Copy failed. Select the code and copy it manually.');
      copyTimer = setTimeout(() => {
        button.classList.remove('copied');
        button.setAttribute('aria-label', t('Kopieren', 'Copy'));
        $('[data-copy-status]').textContent = '';
      }, 2000);
    };
    $('.lg-input').addEventListener('submit', async event => {
      event.preventDefault();
      if (sent) return; // a second Enter would type the code twice
      const input = $('.lg-input input');
      if (!input.value.trim()) { fail(t('Füge zuerst den Code aus dem Browser ein.', 'First paste the code from the browser.')); input.focus(); return; }
      errorLine.hidden = true;
      const code = input.value.trim();
      // At once: the server takes a moment to type the code, and the window must not look stuck.
      setStage('checking');
      typedAt = 0; sent = true; rejected = false; // the program still asks for the code until it checked it: keep the field hidden
      $('.lg-input').hidden = $('.lg-wait').hidden = true;
      $('.lg-waiting .loading-ring').hidden = false;
      $('.lg-text').textContent = t('Code wird geprüft …', 'Checking the code …');
      try {
        await api(`logins/${session}/input`, 'POST', { text: code }, true);
        if (done || terminal) return;
        input.value = '';
        typedAt = Date.now();
        // A wrong code can leave the program waiting silently: offer the field again after a while.
        clearTimeout(codeTimer);
        codeTimer = setTimeout(() => {
          if (done || !sent) return;
          askAgain(t('Das dauert länger als gedacht. Prüfe den Code und füge ihn noch einmal ein, oder brich ab und versuch es noch einmal.', 'This is taking longer than expected. Check the code and paste it again, or cancel and start over.'));
        }, CODE_LIMIT);
      } catch (error) {
        if (done || terminal) return;
        askAgain(germanError(error));
      }
    });
    api(`harnesses/${encodeURIComponent(harness)}/login`, 'POST', {}, true)
      .then(result => {
        session = result.id;
        startedAt = Date.now();
        if (done) { api(`logins/${session}`, 'DELETE', undefined, true).catch(() => {}); return; } // cancelled before the answer
        stop = watchJob(session, 1500, render, stopWithError);
      })
      .catch(error => stopWithError(germanError(error, t('Die Anmeldung hat nicht geklappt.', 'The sign-in did not work.'))));
  });
}
