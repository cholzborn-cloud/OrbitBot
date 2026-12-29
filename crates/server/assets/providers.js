// Settings → Programme and Settings → Plugins (ADR 15; split on the maintainer's word 01.12.2026):
//   Programme            — own page: sign in, sign out, install, own key
//   Plugins → Plugins    — the Composio key in visible steps, then the plugin store (plugins.js)
//   Plugins → Verbunden  — connected accounts and own MCP servers (GET/POST/DELETE /api/mcp); "+" adds a server
// Setup (onboarding.js) uses the same building blocks: mountPrograms and mountComposio.
import { api, can, hasNative, nativeInvoke, onServerEvent, onThisMac, putSavedBot, saveSettings, store, toast, showFailure } from './core/app.js';
import { confirmDialog, dropdownHtml, errorBand, esc, germanError, loadingBar, loadingLine, loadingRing, loadingText, modal, pillTabs, setBar, setBusy, statusText } from './core/ui.js';
import { brandLogo, svg } from './core/icons.js';
import { lang, t } from './core/i18n.js';
import { HARNESS_ORDER, harnessName, modelName } from './core/models.js';
import { loadProgramModels } from './core/model-picker.js';
import { loadAuth, loadKnownAuth, openInstall, openLogin } from './login.js';
import { mountPluginStore, openDetail, showPluginList } from './plugins.js';

/** Who issues a key, where to get one, and how a real key starts (a quick check against typos).
 *  Not Antigravity: it uses a Gemini key only with `modelProvider` in its own settings, which OrbitBot does not write. A key
 *  saved by an older version can still be removed. */
const PROVIDER = {
  claude: { maker: 'Anthropic', url: 'https://console.anthropic.com/settings/keys', prefix: 'sk-ant-' },
  codex: { maker: 'OpenAI', url: 'https://platform.openai.com/api-keys', prefix: 'sk-' },
  cursor: { maker: 'Cursor', url: 'https://cursor.com/dashboard?tab=integrations', prefix: '' },
};
const TABS = [['plugins', 'Plugins'], ['connected', t('Verbunden', 'Connected')]];
/** The Mac's own apps (Calendar, Reminders …) exist only in the Mac app: a browser has no such page. */
const tabsHere = () => hasNative() ? [...TABS, ['mac', 'Mac']] : TABS;
const COMPOSIO_URL = 'https://dashboard.composio.dev';

const usable = entry => entry?.state === 'ok' || entry?.via === 'key';
/** Signed in, but Google holds the account back until it is verified there (auth.rs google_verify). */
const held = entry => entry?.state === 'login' && entry.reason === 'verify';
const users = id => (store.get().bots || []).filter(bot => bot.harness === id).map(bot => bot.name);
/** How the program signed in, from `account.method` (auth.rs account_details). */
const METHOD = {
  claude: t('Claude-Konto', 'Claude account'), token: t('Dauerhafter Zugang des Claude-Kontos', 'Long-lived token of the Claude account'),
  chatgpt: t('ChatGPT-Konto', 'ChatGPT account'), apikey: t('API-Schlüssel', 'API key'), google: t('Google-Konto', 'Google account'), sso: t('Firmen-Anmeldung (SSO)', 'Company sign-in (SSO)'),
};
const joinNames = names => names.length > 1 ? `${names.slice(0, -1).join(', ')}${t(' und ', ' and ')}${names.at(-1)}` : names[0] || '';
const logo = id => `<span class="st-logo" aria-hidden="true">${brandLogo(id, 24) || esc(harnessName(id).charAt(0))}</span>`;

// auth.rs: Antigravity returns a code, Codex and Cursor can display a device code. Claude Code: ways().
function loginSteps(id) {
  const account = { codex: 'ChatGPT', cursor: 'Cursor', antigravity: 'Google' }[id] || harnessName(id);
  const finish = id === 'antigravity'
    ? t('Kopiere den Code aus dem Browser und füge ihn in OrbitBot ein.', 'Copy the code from your browser and paste it into OrbitBot.')
    : t('Wenn OrbitBot einen Code zeigt, gib ihn im Browser ein. Danach geht es hier automatisch weiter.', 'If OrbitBot shows a code, enter it in your browser. OrbitBot will continue automatically.');
  return `<ol class="pv-login-steps"><li>${esc(t(`Starte die Anmeldung und melde dich im Browser mit deinem ${account}-Konto an.`, `Start sign-in and use your ${account} account in your browser.`))}</li><li>${finish}</li></ol>`;
}

// Claude Code: account and API key are equal choices, so neither is the main button.
function ways(id) {
  const way = (attr, title, text) => `<button type="button" class="pv-way" ${attr}="${esc(id)}"><b>${title}${svg('chevr', 14)}</b><small>${text}</small></button>`;
  return `<div class="pv-ways">${way('data-login', t('Konto', 'Account'), t('Melde dich im Browser mit deinem Claude-Konto an.', 'Sign in with your Claude account in your browser.'))}${way('data-key-edit', t('API-Schlüssel', 'API key'), t('Füge einen Schlüssel aus der Anthropic Console ein.', 'Paste a key from the Anthropic Console.'))}</div>`;
}

function disclosure(name, label, panel, expanded, call = false) {
  return `<button type="button" class="btn small pv-toggle${call ? ' pv-cta' : ''}" aria-label="${esc(`${label} · ${name}`)}" aria-controls="${esc(panel)}" aria-expanded="${expanded}">${label}${svg('chevd', 14)}</button>`;
}

const CHECKING = t('Wird geprüft …', 'Checking …');
/** Plain status of one program. */
export function programStatus(entry) {
  if (!entry) return CHECKING;
  if (entry.keyInvalid) return t('Dein Schlüssel wurde abgelehnt', 'Your key was rejected');
  if (held(entry)) return t('Google-Konto bestätigen', 'Verify your Google account');
  if (entry.via === 'key') return t('Nutzt deinen eigenen Schlüssel', 'Uses your own key');
  if (entry.state === 'ok') return t('Angemeldet', 'Signed in');
  if (entry.state === 'login') return entry.reason === 'expired' ? t('Anmeldung abgelaufen', 'Sign-in expired') : t('Nicht angemeldet', 'Not signed in');
  if (entry.installing) return entry.progress > 0 ? t(`Wird geladen … ${Math.floor(entry.progress * 100)} %`, `Loading … ${Math.floor(entry.progress * 100)}%`) : t('Wird geladen …', 'Loading …');
  if (entry.state === 'missing') return t('Nicht installiert', 'Not installed');
  if (entry.reason === 'no_answer') return t('Gerade nicht prüfbar', 'Can’t be checked right now');
  return CHECKING;
}

// ---------------------------------------------------------------- the first Orbi after a deferred sign-in

// Setup that ends without a sign-in ("Später anmelden", "Jetzt anmelden" on the last page) leaves the first Orbi on a
// program that cannot work, and its greeting waits for that program's login. The user may sign in to another one.
// So the setup leaves the Orbi's id here, and the first program that works afterwards (this page, also after a reload)
// becomes the Orbi's program; the server then runs the held greeting (runner.rs greet_after_switch).
const FIRST_SIGN_IN = 'orbit.firstSignIn.v1';
export function bindFirstSignIn(botId) {
  try { if (botId) localStorage.setItem(FIRST_SIGN_IN, botId); else localStorage.removeItem(FIRST_SIGN_IN); } catch { /* without storage the Orbi keeps its program */ }
}
/** Moves the waiting first Orbi to `preferred` (the program just signed in), else to the first one that works. Answers the
 *  line to show under that program, or ''. Nothing changes while no program works. */
async function moveFirstOrbi(auth, ready, preferred) {
  let id = null;
  try { id = localStorage.getItem(FIRST_SIGN_IN); } catch { return ''; }
  if (!id) return '';
  const bot = (await api('bots', 'GET', undefined, true).catch(() => null))?.find(entry => entry.id === id);
  if (!bot || usable(auth[bot.harness])) { bindFirstSignIn(null); return ''; } // gone, or its own program works now
  const target = usable(auth[preferred]) ? preferred : ready[0];
  if (!target) return '';
  const saved = await api(`bots/${encodeURIComponent(bot.id)}`, 'PATCH', { harness: target, version: bot.version }, true).catch(() => null);
  if (!saved?.id) return ''; // tried again on the next refresh
  putSavedBot(saved);
  bindFirstSignIn(null);
  return t(`${saved.name} arbeitet jetzt mit ${harnessName(target)}.`, `${saved.name} now works with ${harnessName(target)}.`);
}

// ---------------------------------------------------------------- Programme

/**
 * One open program at a time. `compact` (setup) omits the names of the Orbis.
 */
export function mountPrograms(container, { compact = false, onChange } = {}) {
  // drafts: a typed, unsaved key per program, so it survives closing the field for another action (until saved or Abbrechen).
  // notice: one quiet line under a program after an action that changes nothing visible (a new key looks like the old one).
  // models: what the open program offers, loaded once per program when its panel opens.
  // checks: counts the live checks, so only the newest answer counts (one from before a sign-out says "Angemeldet").
  // just: the program of the last sign-in or key until a check that counts handled it; running: the newest check.
  // unchecked: the last live check did not get through; the rows keep what was known before.
  const S = { auth: null, unchecked: false, expanded: null, editing: false, keyError: '', drafts: {}, notice: null, busy: false, error: '', models: {}, checks: 0, just: null, running: null };
  const root = document.createElement('div');
  root.className = 'pv-programs';
  container.append(root);

  const ids = () => {
    const available = store.get().serverState?.harnesses || [];
    // Straight on the Mac OrbitBot itself fetches the programs, for now these two.
    return [...new Set([...(onThisMac() ? ['claude', 'codex'] : HARNESS_ORDER), ...available])].filter(id => id !== 'fake' || available.includes(id));
  };
  const entryOf = id => S.auth?.[id] || (S.auth ? { id, state: 'missing' } : null);

  function keyForm(id) {
    const info = PROVIDER[id] || { maker: harnessName(id), url: '' };
    const error = S.keyError;
    return `<form class="st-key pv-key" data-key-form="${esc(id)}" novalidate>
      <label class="pv-key-label" for="pvKey-${esc(id)}">${t(`API-Schlüssel von ${esc(info.maker)}`, `API key from ${esc(info.maker)}`)}</label>
      <div><input class="field small${error ? ' error' : ''}" id="pvKey-${esc(id)}" type="password" autocomplete="off" spellcheck="false" maxlength="4096" placeholder="${t('Schlüssel einfügen', 'Paste key')}" aria-invalid="${!!error}" aria-describedby="${error ? `pvKeyError-${esc(id)} ` : ''}pvKeyHint-${esc(id)}"><button type="submit" class="btn primary small">${t('Speichern', 'Save')}</button><button type="button" class="btn quiet small" data-key-cancel="${esc(id)}">${t('Abbrechen', 'Cancel')}</button></div>
      ${error ? `<small id="pvKeyError-${esc(id)}" class="pv-error" role="alert">${esc(error)}</small>` : ''}
      <small id="pvKeyHint-${esc(id)}">${t(`Statt einer Anmeldung zahlst du dann direkt bei ${esc(info.maker)}. ${info.url ? `<a href="${esc(info.url)}" target="_blank" rel="noopener noreferrer">Schlüssel bei ${esc(info.maker)} holen</a>.` : ''} Er wird verschlüsselt gespeichert.`, `Instead of signing in, you then pay ${esc(info.maker)} directly. ${info.url ? `<a href="${esc(info.url)}" target="_blank" rel="noopener noreferrer">Get a key from ${esc(info.maker)}</a>.` : ''} It is stored encrypted.`)}</small>
    </form>`;
  }

  const missing = () => S.auth ? ids().filter(id => entryOf(id)?.state === 'missing' && !entryOf(id).installing) : [];
  const ssh = () => store.get().serverState?.computer === 'ssh';

  /** The facts of a working program: account, plan, how it signed in, models. Only what the server knows. */
  function facts(id, entry) {
    const account = entry.account || {};
    const rows = [];
    if (account.email) rows.push([t('Konto', 'Account'), esc(account.email)]);
    if (account.plan) rows.push([t('Abo', 'Plan'), esc(account.plan)]);
    if (account.organization && !account.organization.includes(account.email || '\u0000')) rows.push([t('Organisation', 'Organisation'), esc(account.organization)]);
    if (entry.via === 'key' && account.method !== 'token') rows.push([t('Anmeldung', 'Sign-in'), `${t('Eigener API-Schlüssel', 'Own API key')}${entry.keyMasked ? ` <code>${esc(entry.keyMasked)}</code>` : ''}`]);
    else if (METHOD[account.method]) rows.push([t('Anmeldung', 'Sign-in'), esc(METHOD[account.method])]);
    // A Claude sign-in has a fixed end; using it does not move it.
    const until = new Date(entry.expiresAt || NaN);
    if (!Number.isNaN(until.getTime())) rows.push([t('Gültig bis', 'Valid until'), esc(until.toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' }))]);
    if (usable(entry)) {
      const known = S.models[id];
      const names = (known?.models || []).map(modelName).filter(Boolean);
      const more = names.length > 4 ? t(` und ${names.length - 4} weitere`, ` and ${names.length - 4} more`) : '';
      const text = !known ? t('Wird geladen …', 'Loading …') : names.length ? `${names.slice(0, 4).join(', ')}${more}` : t('Gerade nicht abrufbar', 'Not available right now');
      rows.push([t('Modelle', 'Models'), `<span data-models="${esc(id)}">${known ? esc(text) : loadingText(text)}</span>`]);
    }
    return rows.length ? `<dl class="pv-facts">${rows.map(([label, value]) => `<div><dt>${label}</dt><dd>${value}</dd></div>`).join('')}</dl>` : '';
  }

  /** Loads the models of an opened program once; only its line changes when they arrive. */
  function loadModels(id) {
    if (S.models[id]) return;
    S.models[id] = null;
    loadProgramModels(id, {}).then(result => {
      S.models[id] = result?.error ? { models: [] } : result || { models: [] };
      if (S.expanded === id && root.querySelector(`[data-models="${CSS.escape(id)}"]`)) render();
    }).catch(() => { S.models[id] = { models: [] }; });
  }

  function programPanel(id, entry) {
    if (entry.state === 'missing') {
      if (ssh()) return `<p>${t(`Installiere ${esc(harnessName(id))} auf deinem eigenen Computer. Öffne danach die Programme erneut.`, `Install ${esc(harnessName(id))} on your computer, then reopen Programs.`)}</p>`;
      const names = esc(joinNames(missing().map(harnessName)));
      return `<p>${onThisMac() ? t(`OrbitBot installiert ${names} auf diesem Mac.`, `OrbitBot installs ${names} on this Mac.`) : t(`OrbitBot installiert ${names} auf deinem Server.`, `OrbitBot installs ${names} on your server.`)}</p><button type="button" class="btn primary small" data-install ${S.busy ? 'disabled' : ''}>${t(`Fehlende Programme installieren (${missing().length})`, `Install missing programs (${missing().length})`)}</button>`;
    }
    const remove = `<button type="button" class="btn small danger" data-key-delete="${esc(id)}">${t('Schlüssel entfernen', 'Remove key')}</button>`;
    if (S.editing) return keyForm(id) + (entry.keyInvalid ? remove : '');
    if (id === 'claude' && entry.canLogin && !entry.keySet && !usable(entry)) return ways(id);
    const signOut = `<button type="button" class="btn small danger" data-logout="${esc(id)}">${t('Abmelden', 'Sign out')}</button>`;
    if (held(entry)) {
      // A new sign-in changes nothing here: Google wants the account verified (or another account).
      const verify = entry.verifyUrl ? `<a class="btn small primary" href="${esc(entry.verifyUrl)}" target="_blank" rel="noopener noreferrer">${t('Bei Google bestätigen', 'Verify at Google')}${svg('external', 14)}</a>` : '';
      return `${facts(id, entry)}<p>${t('Die Anmeldung hat geklappt, aber Google gibt dieses Konto für Antigravity erst frei, wenn du es bei Google bestätigst. Danach hier „Erneut prüfen“. Oder melde dich ab und mit einem anderen Google-Konto an.', 'Sign-in worked, but Google only allows this account to use Antigravity once you verify it at Google. Then choose “Check again” here. Or sign out and use another Google account.')}</p>
        <div class="pv-actions">${verify}<button type="button" class="btn small" data-recheck="${esc(id)}">${t('Erneut prüfen', 'Check again')}</button>${signOut}</div>`;
    }
    const actions = [];
    let help = '';
    if (usable(entry)) {
      // A long-lived token: of an older version (vault.rs) or of a sign-in straight on the Mac (auth.rs).
      if (entry.via === 'token' && entry.canLogin) actions.push(`<button type="button" class="btn small" data-login="${esc(id)}">${t('Neu anmelden', 'Sign in again')}</button>`);
      if (entry.via === 'token' || (entry.canLogin && entry.via !== 'key')) actions.push(signOut);
      else if (!entry.keySet && !entry.account) help = `<p>${t('Deine Orbis können dieses Programm nutzen.', 'Your Orbis can use this program.')}</p>`;
    } else if (entry.canLogin && !entry.keyInvalid) {
      help = loginSteps(id);
      actions.push(`<button type="button" class="btn small primary" data-login="${esc(id)}">${t('Anmeldung starten', 'Start sign-in')}</button>`);
    } else if (!entry.keyInvalid) {
      help = `<p>${t('Melde dich auf deinem eigenen Computer im Terminal an. Öffne danach die Programme erneut.', 'Sign in using the terminal on your computer, then reopen Programs.')}</p>`;
    }
    if (entry.keySet) {
      if (PROVIDER[id]) actions.push(`<button type="button" class="btn small" data-key-edit="${esc(id)}">${t('Schlüssel ändern', 'Change key')}</button>`);
      actions.push(remove);
    } else if (!usable(entry) && PROVIDER[id]) {
      actions.push(`<button type="button" class="st-link" data-key-edit="${esc(id)}">${t('API-Schlüssel verwenden', 'Use API key')}</button>`);
    }
    return (usable(entry) ? facts(id, entry) : '') + help + (actions.length ? `<div class="pv-actions">${actions.join('')}</div>` : '');
  }

  /** The one row whose button is blue: the sign-in that broke, else the first sign-in while no program works. While a
   *  panel is open, its own button is the step. */
  function nextStep() {
    if (S.expanded) return null;
    const open = ids().filter(id => entryOf(id).state !== 'missing' && !usable(entryOf(id)));
    return ids().find(id => entryOf(id).keyInvalid || entryOf(id).reason === 'expired')
      ?? (ids().some(id => usable(entryOf(id))) ? null : open.find(id => entryOf(id).state === 'login') ?? null);
  }

  function programRow(id) {
    const entry = entryOf(id), name = harnessName(id), expanded = S.expanded === id && !entry.installing;
    const kind = entry.keyInvalid ? 'danger' : usable(entry) ? 'ok' : entry.reason === 'expired' || held(entry) ? 'needs' : 'off';
    let action = t('Details', 'Details');
    if (entry.state === 'missing') action = ssh() ? t('Anleitung', 'Instructions') : t('Installieren', 'Install');
    else if (entry.keyInvalid) action = !PROVIDER[id] || expanded && !S.editing ? t('Verwalten', 'Manage') : t('Schlüssel ändern', 'Change key');
    else if (usable(entry)) action = entry.keySet || entry.canLogin ? t('Verwalten', 'Manage') : action;
    else if (held(entry)) action = t('Bestätigen', 'Verify');
    else if (entry.canLogin) action = entry.reason === 'expired' ? t('Neu anmelden', 'Sign in again') : t('Anmelden', 'Sign in');
    else action = t('Einrichten', 'Set up');
    const panel = `pvPanel-${compact ? 'setup-' : ''}${id}`;
    const calls = id === nextStep();
    return `<div class="st-program pv-program" data-program-row="${esc(id)}" data-state="${kind}">
      <div class="st-row">${logo(id)}<span class="st-text"><b>${esc(name)}</b>${statusText(programStatus(entry) === CHECKING ? 'wait' : kind, programStatus(entry))}${S.notice?.id === id ? `<small class="pv-note" role="status">${esc(S.notice.text)}${S.notice.link ? ` <a href="${esc(S.notice.link)}" target="_blank" rel="noopener noreferrer">${t('Bei Claude widerrufen', 'Revoke at Claude')}</a>` : ''}</small>` : ''}</span><span class="st-end">${entry.installing ? loadingBar() : disclosure(name, action, panel, expanded, calls)}</span></div>
      <div class="pv-panel" id="${esc(panel)}" ${expanded ? '' : 'hidden'}>${expanded ? programPanel(id, entry) : ''}</div>
    </div>`;
  }

  /** The daily update of the programs that waits for room on the server's disk. */
  function updateNote() {
    const waits = store.get().serverState?.updateWaits;
    if (!waits) return '';
    const known = waits.freeGb != null;
    return `<p class="pv-error" role="status" data-update-waits>${t(`Das Update der Programme wartet: ${known ? `Auf dem Server sind nur ${esc(waits.freeGb)} GB frei, es braucht ${esc(waits.needGb)} GB.` : `Auf dem Server ist nicht genug Platz, es braucht ${esc(waits.needGb)} GB.`} Deine Orbis arbeiten mit den bisherigen Programmen weiter. Lösche große Dateien oder gib dem Server mehr Speicher, dann holt OrbitBot das Update von selbst nach.`,
      `The update of the programs is waiting: ${known ? `the server has only ${esc(waits.freeGb)} GB free and it needs ${esc(waits.needGb)} GB.` : `the server has not enough room, it needs ${esc(waits.needGb)} GB.`} Your Orbis go on with the programs they have. Delete large files or give the server more storage, then OrbitBot runs the update by itself.`)}</p>`;
  }

  function render() {
    const focused = document.activeElement?.closest('[data-program-row]');
    const previous = root.contains(focused) ? focused.dataset.programRow : null;
    const typing = previous && document.activeElement.matches('[data-key-form] input'); // a repaint must not take the key field away
    root.innerHTML = `${updateNote()}${S.error ? errorBand(S.error) : ''}
      ${S.unchecked ? errorBand(t('Die Programme ließen sich gerade nicht prüfen.', 'The programs could not be checked just now.'), 'check-again') : ''}
      <div class="card st-programs"${S.unchecked && !S.auth ? ' hidden' : ''}>${S.auth ? ids().map(programRow).join('') : loadingLine(t('Programme werden geprüft …', 'Checking programs …'))}</div>`;
    // A pasted key stays in its field over a repaint and after the field was closed for another action.
    root.querySelectorAll('[data-key-form]').forEach(form => { if (S.drafts[form.dataset.keyForm]) form.querySelector('input').value = S.drafts[form.dataset.keyForm]; });
    ids().forEach(showProgress);
    if (previous) root.querySelector(`[data-program-row="${CSS.escape(previous)}"] ${typing ? '[data-key-form] input' : '.pv-toggle'}`)?.focus({ preventScroll: true });
  }

  /** The share of a program that is being loaded, without a repaint of the other rows. */
  function showProgress(id) {
    const entry = entryOf(id), row = root.querySelector(`[data-program-row="${CSS.escape(id)}"]`);
    if (!entry?.installing || !row) return;
    setBar(row.querySelector('.loading-bar'), entry.progress);
    row.querySelector('.loading-bar').setAttribute('aria-label', harnessName(id));
    row.querySelector('.st-text .status').outerHTML = statusText('off', programStatus(entry));
  }

  /** The server also loads programs on its own. While one is missing, its quick answer (no program is asked) says when a
   *  download starts, how far it is and when it ends; then a live check follows, and the row offers the sign-in. */
  async function watchInstall() {
    if (!root.isConnected) return;
    const waiting = !document.hidden && !S.busy && S.auth && !ssh() ? ids().filter(id => entryOf(id).state === 'missing') : [];
    if (waiting.length) {
      const check = S.checks, known = await loadKnownAuth();
      if (known && check === S.checks && root.isConnected) {
        const now = id => !!known[id]?.installing;
        if (waiting.some(id => entryOf(id).installing && !now(id))) {
          try { store.set({ serverState: await api('state', 'GET', undefined, true) }); } catch { /* keeps the old list */ }
          await refresh();
        } else {
          const started = waiting.some(id => now(id) && !entryOf(id).installing);
          for (const id of waiting) S.auth[id] = { ...entryOf(id), installing: now(id), progress: known[id]?.progress };
          if (started) render(); else waiting.forEach(showProgress);
        }
      }
    }
    setTimeout(watchInstall, 2000);
  }

  /** `just`: the program the user just signed in to or gave a key, the one a waiting first Orbi moves to. Resolves once the
   *  newest check has been applied, so a caller that reads S.auth afterwards (the sign-in toast, "Erneut prüfen") judges the
   *  current state, also when a newer check replaced its own. */
  async function refresh(just) {
    if (just) S.just = just; // kept until a check that counts has handled it
    let run = apply(++S.checks);
    S.running = run;
    await run;
    while (S.running !== run) { run = S.running; await run; }
  }

  async function apply(check) {
    const auth = await loadAuth();
    // A newer check started meanwhile (the user signed out or in): this answer is old, and nothing may act on it.
    if (check !== S.checks) return;
    S.unchecked = !auth;
    if (!auth) { render(); return; } // the rows keep the last known state, and nothing acts on a failed check
    const just = S.just;
    S.auth = auth;
    render();
    // New Orbis must not start on a program that cannot work while another one does.
    const ready = ids().filter(id => usable(S.auth[id]));
    if (ready.length && !usable(S.auth[store.get().serverState?.defaultHarness])) await preferWorking(usable(S.auth[just]) ? just : ready[0]);
    const moved = ready.length ? await moveFirstOrbi(S.auth, ready, just) : '';
    if (moved) {
      const id = usable(S.auth[just]) ? just : ready[0];
      S.notice = { id, text: S.notice?.id === id ? `${S.notice.text} ${moved}` : moved }; // "Gespeichert." stays in front
      render();
    }
    if (S.just === just) S.just = null;
    onChange?.(S.auth);
  }

  /** After a sign-in: if new Orbis would use a program that cannot work, switch them to this one. */
  async function preferWorking(id) {
    const current = store.get().serverState?.defaultHarness;
    if (current === id || usable(S.auth?.[current])) return;
    try {
      await saveSettings({ defaultHarness: id }, true);
      store.set({ serverState: await api('state', 'GET', undefined, true) });
    } catch { /* the choice stays as it was; nothing is lost */ }
  }

  root.addEventListener('click', async event => {
    const target = event.target;
    S.error = '';
    if (target.closest('button')) S.notice = null; // the next action replaces the last confirmation
    const toggle = target.closest('.pv-toggle');
    if (toggle) {
      if (S.busy) return;
      const id = toggle.closest('[data-program-row]').dataset.programRow;
      S.expanded = S.expanded === id ? null : id;
      S.editing = !!S.expanded && !!entryOf(id).keyInvalid && !!PROVIDER[id];
      S.keyError = '';
      if (S.expanded && usable(entryOf(id))) loadModels(id);
      render();
      root.querySelector(`[data-program-row="${CSS.escape(id)}"] .pv-toggle`)?.focus();
      return;
    }
    const login = target.closest('[data-login]')?.dataset.login;
    if (login) {
      if (S.loginOpen) return; // a double click opens one sign-in, not two
      S.loginOpen = true;
      const onKey = PROVIDER[login] ? () => { S.expanded = login; S.editing = true; S.keyError = ''; render(); root.querySelector('[data-key-form] input')?.focus(); } : undefined;
      const ok = await openLogin(login, { onKey }).finally(() => { S.loginOpen = false; });
      await refresh(login);
      // Only a program that works now counts: Google can hold a signed-in account back (held()).
      if (ok && usable(S.auth?.[login])) toast(t(`${harnessName(login)} ist angemeldet`, `${harnessName(login)} is signed in`));
      return;
    }
    const recheck = target.closest('[data-recheck]')?.dataset.recheck;
    if (recheck) {
      if (S.busy) return;
      S.busy = true;
      setBusy(target.closest('[data-recheck]'));
      await refresh(recheck).finally(() => { S.busy = false; });
      if (usable(S.auth?.[recheck])) { loadModels(recheck); S.notice = { id: recheck, text: t(`${harnessName(recheck)} ist bereit.`, `${harnessName(recheck)} is ready.`) }; }
      else if (!S.unchecked) S.notice = { id: recheck, text: t('Google hält das Konto noch zurück.', 'Google is still holding the account back.') };
      render();
      root.querySelector(`[data-program-row="${CSS.escape(recheck)}"] .pv-toggle`)?.focus();
      return;
    }
    if (target.closest('[data-action="check-again"]')) { S.unchecked = false; render(); await refresh(); return; }
    const logout = target.closest('[data-logout]')?.dataset.logout;
    if (logout) {
      const who = users(logout);
      const name = harnessName(logout);
      let link; // `revokeUrl`: OrbitBot has deleted the login, but the provider keeps accepting it until the user ends it there (auth.rs `logout`).
      const run = async () => { link = (await api(`harnesses/${encodeURIComponent(logout)}/login`, 'DELETE', undefined, true))?.revokeUrl; };
      try {
        if (!await confirmDialog({ run, title: t(`${name} abmelden?`, `Sign out of ${name}?`), text: `${who.length ? t(`${joinNames(who)} ${who.length > 1 ? 'arbeiten' : 'arbeitet'} erst wieder, wenn du dich neu anmeldest.`, `${joinNames(who)} will only work again once you sign in again.`) : t('Orbis mit diesem Programm arbeiten erst wieder, wenn du dich neu anmeldest.', 'Orbis using this program will only work again once you sign in again.')} ${t('Chats und Orbis bleiben.', 'Chats and Orbis stay.')}`, confirm: t('Abmelden', 'Sign out'), danger: true })) return;
        S.notice = { id: logout, link, text: `${t(`${name} ist abgemeldet.`, `Signed out of ${name}.`)}${link ? ` ${t('Der Zugang ist hier gelöscht, gilt bei Claude aber noch bis zu ein Jahr.', 'The access is deleted here, but Claude still accepts it for up to a year.')}` : ''}` };
      }
      catch (error) { S.error = germanError(error); }
      await refresh();
      return;
    }
    const edit = target.closest('[data-key-edit]')?.dataset.keyEdit;
    if (edit) { S.editing = true; S.keyError = ''; render(); root.querySelector('input')?.focus(); return; }
    const cancel = target.closest('[data-key-cancel]')?.dataset.keyCancel;
    if (cancel) { S.editing = false; S.keyError = ''; delete S.drafts[cancel]; render(); root.querySelector('[data-key-edit]')?.focus(); return; }
    const remove = target.closest('[data-key-delete]')?.dataset.keyDelete;
    if (remove) {
      try {
        if (!await confirmDialog({ run: () => api(`harnesses/${encodeURIComponent(remove)}/key`, 'DELETE', undefined, true), title: t('Schlüssel entfernen?', 'Remove key?'), text: t(`${harnessName(remove)} nutzt den Schlüssel danach nicht mehr. Du kannst jederzeit einen neuen eintragen.`, `${harnessName(remove)} no longer uses the key afterwards. You can enter a new one at any time.`), confirm: t('Entfernen', 'Remove'), danger: true })) return;
        S.editing = false; S.keyError = ''; delete S.drafts[remove];
        S.notice = { id: remove, text: t('Schlüssel entfernt.', 'Key removed.') };
      }
      catch (error) { S.error = germanError(error); }
      await refresh();
      return;
    }
    if (target.closest('[data-install]')) {
      S.busy = true; render();
      if (missing().length && await openInstall()) toast(t('Programme sind installiert', 'Programs are installed'));
      S.busy = false;
      try { store.set({ serverState: await api('state', 'GET', undefined, true) }); } catch { /* keeps the old list */ }
      await refresh();
    }
  });

  root.addEventListener('input', event => {
    const form = event.target.closest('[data-key-form]');
    if (form) S.drafts[form.dataset.keyForm] = event.target.value;
  });

  root.addEventListener('submit', async event => {
    event.preventDefault();
    const form = event.target.closest('[data-key-form]');
    if (!form) return;
    const id = form.dataset.keyForm, input = form.querySelector('input'), key = input.value.trim();
    const info = PROVIDER[id] || {};
    const fail = text => { S.keyError = text; render(); root.querySelector('input')?.focus(); };
    if (!key) return fail(t('Füge zuerst den Schlüssel ein.', 'Paste the key first.'));
    if (info.prefix && !key.startsWith(info.prefix)) return fail(t(`Das sieht nicht wie ein Schlüssel von ${info.maker} aus. Er beginnt mit „${info.prefix}“.`, `That does not look like a key from ${info.maker}. It starts with “${info.prefix}”.`));
    if (key.length < 20 || /\s/.test(key)) return fail(t(`Das sieht nicht wie ein Schlüssel von ${info.maker || harnessName(id)} aus: Er ist länger und hat keine Leerzeichen. Kopiere ihn noch einmal ganz.`, `That does not look like a key from ${info.maker || harnessName(id)}: it is longer and has no spaces. Copy it in full once more.`));
    if (S.busy) return;
    S.busy = true;
    root.querySelectorAll('button, input').forEach(control => { control.disabled = true; });
    setBusy(form.querySelector('[type="submit"]'));
    try { await api(`harnesses/${encodeURIComponent(id)}/key`, 'PUT', { key }, true); }
    catch (error) {
      fail(germanError(error));
      return;
    } finally { S.busy = false; }
    S.editing = false; S.keyError = '';
    delete S.drafts[id];
    S.notice = { id, text: t('Gespeichert. Ob der Schlüssel stimmt, zeigt der erste Auftrag.', 'Saved. The first task will show whether the key works.') };
    await refresh(id);
    root.querySelector(`[data-program-row="${CSS.escape(id)}"] .pv-toggle`)?.focus();
  });

  render();
  // The last checked state shows at once; the live check below replaces it a few seconds later. Not in the setup: its
  // button follows onChange, which only a live answer may call (it moves Orbis), so rows and button would disagree.
  if (!compact) loadKnownAuth().then(known => { if (known && !S.auth) { S.auth = known; render(); } });
  refresh();
  setTimeout(watchInstall, 2000);
  return { refresh, auth: () => S.auth };
}

// ---------------------------------------------------------------- Composio

/**
 * The Composio key in visible steps. `inline: false` (setup) leaves out the save button: the
 * caller's own "Weiter" calls `submit()`, which saves a filled-in key and skips an empty one. `onPaste` presses that
 * button for a pasted key, so it shows the check.
 */
export function mountComposio(container, { inline = true, onSaved, onPaste } = {}) {
  const root = document.createElement('form');
  root.className = inline ? 'pv-composio' : 'card pv-composio';
  root.noValidate = true;
  root.innerHTML = `<div class="pv-composio-header"><span class="pl-logo">${brandLogo('composio', 24)}</span><span class="st-text"><b>${t('Apps wie Gmail, Kalender oder Notion verbinden', 'Connect apps like Gmail, Calendar or Notion')}</b><small>${t('Deine Orbis bedienen Apps über den kostenlosen Dienst Composio. Dafür braucht OrbitBot einmal einen Schlüssel von dort.', 'Your Orbis use apps through the free service Composio. For that OrbitBot needs a key from there once.')}</small></span></div>
    <div class="pv-apps" aria-label="${t('Zum Beispiel', 'For example')}">${['gmail', 'googlecalendar', 'googledrive', 'notion', 'slack', 'github'].map(app => `<span class="pl-logo" title="${esc({ gmail: 'Gmail', googlecalendar: t('Kalender', 'Calendar'), googledrive: 'Drive', notion: 'Notion', slack: 'Slack', github: 'GitHub' }[app])}">${brandLogo(app, 20)}</span>`).join('')}<small>${t('und über 500 weitere', 'and over 500 more')}</small></div>
    <ol class="pv-steps">
      <li><span class="pv-step-text"><b>${t('Konto anlegen', 'Create an account')}</b><small>${t('Das Konto ist kostenlos.', 'The account is free.')}</small></span><a class="btn small" href="${COMPOSIO_URL}" target="_blank" rel="noopener noreferrer">${t('Composio öffnen', 'Open Composio')}${svg('external', 14)}</a></li>
      <li><span class="pv-step-text"><b>${t('Schlüssel erstellen', 'Create a key')}</b><span class="pv-crumbs"><span>API Keys</span><i aria-hidden="true">›</i><span>${t('neuen Schlüssel erstellen', 'create a new key')}</span></span><small>${t('„API Keys“ steht links im Menü. Bei den Rechten überall „Read &amp; Write“ wählen. Die Seite ist auf Englisch.', '“API Keys” is in the menu on the left. For the permissions, choose “Read &amp; Write” everywhere.')}</small></span></li>
      <li><span class="pv-step-text"><b>${t('Schlüssel einfügen', 'Paste the key')}</b><small>${t('Kopiere ihn bei Composio und füge ihn hier ein.', 'Copy it at Composio and paste it here.')}</small></span>
        <div class="pv-key-row"><input class="field small" type="password" name="key" autocomplete="off" spellcheck="false" maxlength="4096" placeholder="${t('Schlüssel von Composio', 'Key from Composio')}" aria-label="${t('Schlüssel von Composio', 'Key from Composio')}" aria-describedby="pvComposioError"><button type="button" class="btn small quiet" data-reveal aria-pressed="false">${t('Zeigen', 'Show')}</button>${inline ? `<button type="submit" class="btn primary small">${t('Speichern', 'Save')}</button>` : ''}</div>
        <small class="pv-error" id="pvComposioError" role="alert" hidden></small></li>
    </ol>`;
  container.append(root);
  const input = root.querySelector('input'), error = root.querySelector('#pvComposioError'), save = root.querySelector('[type="submit"]');
  const showError = text => { error.hidden = !text; error.textContent = text; input.classList.toggle('error', !!text); input.setAttribute('aria-invalid', String(!!text)); };
  // In a narrow window the line stands below the edge: the focus brings only the field into view.
  const refuse = text => { showError(text); input.focus(); error.scrollIntoView({ block: 'nearest' }); return false; };
  input.addEventListener('input', () => showError(''));
  root.querySelector('[data-reveal]').addEventListener('click', event => {
    const shown = input.type === 'password';
    input.type = shown ? 'text' : 'password';
    event.currentTarget.textContent = shown ? t('Verbergen', 'Hide') : t('Zeigen', 'Show');
    event.currentTarget.setAttribute('aria-pressed', String(shown));
  });
  let busy = false;
  /** Saves the key; true when saved (or nothing to save and `allowEmpty`). */
  async function submit(allowEmpty = false) {
    const key = input.value.trim();
    if (!key) { if (allowEmpty) return true; return refuse(t('Füge zuerst den Schlüssel ein.', 'Paste the key first.')); }
    if (busy) return false;
    busy = true; if (save) { save.disabled = true; save.setAttribute('aria-busy', 'true'); save.innerHTML = loadingText(t('Wird geprüft …', 'Checking …')); }
    showError('');
    try {
      const setup = await api('setup/composio', 'PUT', { key }, true);
      toast(t('Composio ist eingerichtet', 'Composio is set up'));
      onSaved?.(setup);
      return true;
    } catch (failure) { return refuse(germanError(failure, t('Composio hat diesen Schlüssel abgelehnt. Kopiere ihn unter „API Keys“ noch einmal ganz.', 'Composio rejected this key. Copy it again in full from “API Keys”.'))); }
    finally { busy = false; if (save?.isConnected) { save.disabled = false; save.removeAttribute('aria-busy'); save.textContent = t('Speichern', 'Save'); } }
  }
  root.addEventListener('submit', event => { event.preventDefault(); submit(); });
  // A pasted key is checked and saved at once: nobody has to find the button, and a wrong copy shows right away.
  input.addEventListener('paste', () => setTimeout(() => { if (input.value.trim()) (onPaste || submit)(); }));
  return { submit, showError, focus: () => input.focus(), root };
}

function mountComposioSettings(container, refreshStore) {
  container.innerHTML = `<p class="st-load" role="status">${loadingRing()}${t('Wird geladen …', 'Loading …')}</p>`;
  let reveal = false;
  // The row's one control: the disclosure while there is something to set up, else "Abmelden".
  const control = () => container.querySelector('.pv-toggle, [data-composio-remove]');
  const focus = () => {
    const button = control();
    if (!button?.isConnected) return;
    button.focus({ preventScroll: true });
    container.scrollIntoView({ block: 'nearest' });
  };
  const changed = setup => {
    show(setup);
    focus();
    refreshStore(setup.configured);
  };
  const show = setup => {
    container.classList.remove('pv-failed');
    const invalid = setup.configured && setup.valid === false;
    const working = setup.configured && !invalid;
    const status = invalid ? t('Schlüssel abgelehnt', 'Key rejected') : working ? t('Composio ist eingerichtet', 'Composio is set up') : t('Composio ist noch nicht eingerichtet', 'Composio is not set up yet');
    // Working: nothing to manage behind a menu, so the row offers the sign-out itself.
    const end = working
      ? `<button type="button" class="btn small danger" data-composio-remove>${t('Abmelden', 'Sign out')}</button>`
      : disclosure('Composio', invalid ? t('Schlüssel ändern', 'Change key') : t('Einrichten', 'Set up'), 'pvComposioPanel', false);
    container.innerHTML = `<div class="card pv-service${working ? ' pv-composio-ok' : ''}">
      <div class="st-row"><span class="pl-logo" aria-hidden="true">${brandLogo('composio', 24)}</span><span class="st-text"><b>Composio</b>${statusText(invalid ? 'danger' : working ? 'ok' : 'off', status)}</span>
      ${end}</div>
      ${working ? '' : '<div id="pvComposioPanel" hidden></div>'}</div>`;
    if (working) {
      container.querySelector('[data-composio-remove]').addEventListener('click', async () => {
        let setup;
        try {
          if (!await confirmDialog({ run: async () => { setup = await api('setup/composio', 'DELETE', undefined, true); }, title: t('Composio abmelden?', 'Sign out of Composio?'), text: t('Deine Orbis erreichen die verbundenen Apps dann nicht mehr, bis du einen neuen Schlüssel einträgst. Die Verbindungen bei Composio bleiben.', 'Your Orbis can then no longer reach the connected apps until you enter a new key. The connections at Composio stay.'), confirm: t('Abmelden', 'Sign out'), danger: true })) return;
          changed(setup); toast(t('Composio ist abgemeldet', 'Signed out of Composio'));
        } catch (error) { toast(germanError(error), true); }
      });
      if (reveal) { reveal = false; requestAnimationFrame(focus); }
      return;
    }
    const button = container.querySelector('.pv-toggle'), panel = container.querySelector('#pvComposioPanel');
    if (!setup.configured) button.setAttribute('aria-label', t('Composio einrichten', 'Set up Composio'));
    const toggle = open => {
      button.setAttribute('aria-expanded', String(open));
      panel.hidden = !open;
      if (open && !panel.querySelector('form')) {
        const block = mountComposio(panel, { onSaved: changed });
        panel.prepend(block.root); // above "Schlüssel entfernen"
        if (invalid) block.showError(t('Composio hat den gespeicherten Schlüssel abgelehnt. Trag einen neuen ein.', 'Composio rejected the saved key. Enter a new one.'));
      }
    };
    button.addEventListener('click', () => toggle(panel.hidden));
    if (invalid) {
      const actions = document.createElement('div');
      actions.className = 'pv-actions';
      actions.innerHTML = `<button type="button" class="btn small danger" data-composio-remove>${t('Schlüssel entfernen', 'Remove key')}</button>`;
      actions.querySelector('button').addEventListener('click', async () => {
        let setup;
        try {
          if (!await confirmDialog({ run: async () => { setup = await api('setup/composio', 'DELETE', undefined, true); }, title: t('Composio-Schlüssel entfernen?', 'Remove Composio key?'), text: t('Deine Orbis erreichen die verbundenen Apps dann nicht mehr, bis du einen neuen Schlüssel einträgst. Die Verbindungen bei Composio bleiben.', 'Your Orbis can then no longer reach the connected apps until you enter a new key. The connections at Composio stay.'), confirm: t('Entfernen', 'Remove'), danger: true })) return;
          changed(setup); toast(t('Composio-Schlüssel entfernt', 'Composio key removed'));
        } catch (error) { toast(germanError(error), true); }
      });
      panel.append(actions);
    }
    toggle(reveal || invalid);
    if (reveal) { reveal = false; requestAnimationFrame(focus); }
  };
  const load = async () => {
    try { show(await api('setup/composio?check=1', 'GET', undefined, true)); }
    catch {
      try { show(await api('setup/composio', 'GET', undefined, true)); }
      catch (error) {
        container.classList.add('pv-failed'); // hidden while the plugin list below says the same (providers.css)
        container.innerHTML = `<div class="st-error" role="alert"><span>${esc(germanError(error))}</span><button class="btn small" type="button">${t('Erneut versuchen', 'Try again')}</button></div>`;
        container.querySelector('button').addEventListener('click', load);
      }
    }
  };
  load();
  return () => {
    const button = control();
    if (!button) { reveal = true; return; } // still loading: open (or focus) once it is shown
    if (button.getAttribute('aria-expanded') === 'false') button.click();
    requestAnimationFrame(focus);
  };
}

// ---------------------------------------------------------------- Mac

const MAC_TEXT = {
  granted: t('Deine Orbis dürfen es nutzen.', 'Your Orbis may use it.'),
  ask: t('Noch nicht verbunden.', 'Not connected yet.'),
  denied: t('In den Systemeinstellungen abgelehnt.', 'Declined in System Settings.'),
  missing: t('Auf diesem Mac nicht vorhanden.', 'Not on this Mac.'),
};

/** The Mac's apps with their real icons (mac_apps) and a button that asks for the permission
 *  (mac_app_connect). The state is read when the page opens and whenever the window comes back. */
function mountMacApps(container) {
  const root = document.createElement('div');
  root.className = 'pv-mac';
  root.innerHTML = loadingLine();
  container.append(root);
  let rows = null, seq = 0, busy = '', error = '';
  const failed = {}; // id -> why "Verbinden" did not work, shown on its card

  const card = app => {
    const icon = /^data:image\//.test(app.icon || '') ? `<img src="${esc(app.icon)}" alt="">` : `<span class="pv-mac-blank" aria-hidden="true">${esc((app.name || '?').charAt(0))}</span>`;
    const status = MAC_TEXT[app.status] ? app.status : 'ask';
    // `lastSeen`: the app is closed, so this is what was last seen, not what holds for sure.
    const note = !app.lastSeen ? MAC_TEXT[status] : status === 'granted' ? t('Die App ist gerade zu.', 'The app is closed just now.') : `${t('Die App ist gerade zu.', 'The app is closed just now.')} ${MAC_TEXT[status]}`;
    let control = '';
    const waits = busy ? `disabled${busy === app.id ? ' aria-busy="true"' : ''}` : ''; // one question of the Mac at a time
    if (status === 'granted') control = app.lastSeen ? `<span class="pv-mac-done pv-mac-last">${t('Zuletzt verbunden', 'Connected last time')}</span>` : `<span class="pv-mac-done">${svg('check', 14)}${t('Verbunden', 'Connected')}</span>`;
    else if (status !== 'missing') control = `<button type="button" class="btn small" data-mac="${esc(app.id)}" aria-label="${esc(t(`${app.name} verbinden`, `Connect ${app.name}`))}" ${waits}>${busy === app.id ? loadingRing(14) : status === 'denied' ? t('Erneut erlauben', 'Allow again') : t('Verbinden', 'Connect')}</button>`;
    return `<li class="pv-mac-app" tabindex="-1" data-app="${esc(app.id)}" data-status="${status}">${icon}<b title="${esc(app.name)}">${esc(app.name)}</b><small>${note}</small>${failed[app.id] ? `<small class="pv-error" role="alert">${esc(failed[app.id])}</small>` : ''}${control}</li>`;
  };
  function render() {
    const focused = document.activeElement?.closest?.('[data-mac]')?.dataset.mac;
    root.innerHTML = `${error ? errorBand(error, 'mac-again') : ''}${rows?.length ? `<ul class="pv-mac-grid">${rows.map(card).join('')}</ul>` : ''}`;
    if (focused) root.querySelector(`[data-mac="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  }
  async function read() {
    const mine = ++seq;
    try {
      const result = await nativeInvoke('mac_apps');
      if (mine !== seq) return;
      rows = result || [];
      error = '';
    } catch (failure) {
      if (mine !== seq) return;
      // An older Mac app does not have the command yet (Tauri: "Command mac_apps not found" or "… not allowed by ACL").
      error = /command\b.*(not found|not allowed)|unknown command/i.test(String(failure?.message ?? failure))
        ? t('Diese Seite braucht die neue Version der Mac-App. Aktualisiere OrbitBot.', 'This page needs the new version of the Mac app. Update OrbitBot.')
        : germanError(failure);
    }
    render();
  }
  root.addEventListener('click', async event => {
    if (event.target.closest('[data-action="mac-again"]')) { read(); return; }
    const id = event.target.closest('[data-mac]')?.dataset.mac;
    if (!id || busy) return;
    const held = document.activeElement === event.target.closest('[data-mac]');
    busy = id; error = ''; delete failed[id]; render();
    try {
      const row = await nativeInvoke('mac_app_connect', { id });
      seq++; // a read started before this answer is older
      rows = rows.map(app => app.id === id ? row : app);
    } catch (failure) {
      // The Mac app answers with a sentence in the user's language.
      failed[id] = typeof failure === 'string' && failure ? failure : germanError(failure);
    }
    busy = ''; render();
    // The pressed button was locked meanwhile: the keyboard goes back to it, or to its card once it is connected.
    if (held && (document.activeElement === document.body || !document.activeElement)) {
      const app = root.querySelector(`.pv-mac-app[data-app="${CSS.escape(id)}"]`);
      (app?.querySelector('button') || app)?.focus({ preventScroll: true });
    }
  });
  const back = () => {
    if (!root.isConnected) { window.removeEventListener('focus', back); document.removeEventListener('visibilitychange', back); return; }
    if (!document.hidden && !busy) read();
  };
  window.addEventListener('focus', back);
  document.addEventListener('visibilitychange', back);
  read();
}

// ---------------------------------------------------------------- Eigene Server (MCP)

const MCP_ERRORS = {
  mcp_name_invalid: t('Nur Buchstaben, Zahlen, - und einzelne _, kein _ am Ende und nicht „composio“.', 'Only letters, digits, - and single _, no _ at the end and not “composio”.'),
  command_not_found: t('Den Befehl gibt es dort nicht, wo OrbitBot läuft.', 'Command not found where OrbitBot runs.'),
  name_taken: t('Name ist schon vergeben.', 'Name is already taken.'),
  https_required: t('Die Adresse muss mit https:// beginnen.', 'The address must start with https://.'),
  command_required: t('Befehl fehlt.', 'Command is missing.'),
  header_invalid: t('Header-Wert: Tresor-Eintrag wählen.', 'Header value: choose a vault entry.'),
};
const KEY_STAYS = t('Sein Zugangsschlüssel bleibt im Tresor, dort kannst du ihn löschen.', 'Its access key stays in the vault, you can delete it there.');
/** "Mein Wetter-Dienst!" → "Mein-Wetter-Dienst": the server accepts letters, digits, - and _. */
export const serverName = text => String(text).replace(/ä/g, 'ae').replace(/ö/g, 'oe').replace(/ü/g, 'ue').replace(/Ä/g, 'Ae').replace(/Ö/g, 'Oe').replace(/Ü/g, 'Ue').replace(/ß/g, 'ss')
  .replace(/\s+/g, '-').replace(/[^A-Za-z0-9_-]/g, '').replace(/-+/g, '-').slice(0, 64);

/** Whether Orbis can call a server of this name: tools are named mcp__name__tool, and "composio" is Composio itself. */
export const callableName = name => !/__|_$/.test(name) && name.toLowerCase() !== 'composio';

/** Splits at spaces, but an argument the server already had ("/data/My Files") stays one argument. */
export const splitArgs = (text, known = []) => {
  const whole = known.filter(arg => /\S\s+\S/.test(arg)).sort((a, b) => b.length - a.length).map(arg => `(?<!\\S)${arg.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?!\\S)`);
  return text.match(new RegExp([...whole, '\\S+'].join('|'), 'g')) || [];
};

const checks = new Map(); // server name → plain result of the last "Prüfen"

function serverRow(server) {
  const where = server.kind === 'command' ? t(`Befehl: ${[server.command, ...(server.args || [])].join(' ')}`, `Command: ${[server.command, ...(server.args || [])].join(' ')}`) : t(`Adresse: ${server.url}`, `Address: ${server.url}`);
  const check = checks.get(server.name);
  return `<div class="st-row pl-row"><button type="button" class="pl-open" data-server-open="${esc(server.name)}" aria-label="${t(`${esc(server.name)} öffnen`, `Open ${esc(server.name)}`)}"></button>${svg('wrench', 16)}<span class="st-text"><b>${esc(server.name)}</b><small>${esc(where)}</small><small class="${check && !check.ok ? 'pv-error' : 'pv-ok'}" role="status" data-server-status="${esc(server.name)}">${check?.waits ? loadingText(check.text) : esc(check?.text || '')}</small></span><span class="st-end"><button type="button" class="btn small" data-server-check="${esc(server.name)}" title="${t('Fragt den Server, ob er antwortet und welche Werkzeuge er hat', 'Asks the server whether it answers and which tools it has')}">${t('Verbindung prüfen', 'Check connection')}</button><button type="button" class="btn small" data-server-edit="${esc(server.id)}">${t('Ändern', 'Change')}</button><button type="button" class="btn small danger" data-server-delete="${esc(server.id)}" data-name="${esc(server.name)}">${t('Entfernen', 'Remove')}</button></span></div>`;
}

function mountServers(container) {
  let servers = null, failed = '';
  const render = () => {
    container.hidden = !failed && !servers?.length; // nothing of your own yet: the "+" above is enough
    container.innerHTML = `<h2>${t('Eigene MCP-Server', 'Your MCP servers')}</h2>${failed ? errorBand(failed, 'servers-again') : `<div class="card">${(servers || []).map(serverRow).join('')}</div>`}`;
  };
  const load = async () => {
    const before = JSON.stringify(servers);
    try { servers = await api('mcp', 'GET', undefined, true); if (!failed && JSON.stringify(servers) === before) return; failed = ''; }
    catch (error) { failed = germanError(error, t('Die eigenen Server konnten nicht geladen werden.', 'Your own servers could not be loaded.')); }
    render();
  };
  // Added, changed or removed in another window: a moment later, so that this window's own change has answered by then.
  let timer = 0;
  const stop = onServerEvent(value => {
    if (!container.isConnected) { stop(); return; }
    if (value.type !== 'changed' || value.area !== 'mcp') return;
    clearTimeout(timer);
    timer = setTimeout(load, 400);
  });
  // Only the status line changes: a full repaint would replace a button under a press and swallow the click.
  const setCheck = (name, ok, text, waits = false) => {
    checks.set(name, { ok, text, waits });
    const line = container.querySelector(`[data-server-status="${CSS.escape(name)}"]`);
    if (line) { line.className = ok ? 'pv-ok' : 'pv-error'; if (waits) line.innerHTML = loadingText(text); else line.textContent = text; }
  };
  const runCheck = async name => {
    setCheck(name, true, t('Wird geprüft …', 'Checking …'), true);
    try {
      const tools = (await api(`plugins/${encodeURIComponent(name)}/tools`, 'GET', undefined, true)).tools || [];
      setCheck(name, true, t(`Erreichbar · ${tools.length} ${tools.length === 1 ? 'Werkzeug' : 'Werkzeuge'}`, `Reachable · ${tools.length} ${tools.length === 1 ? 'tool' : 'tools'}`));
    } catch (error) { setCheck(name, false, t(`Nicht erreichbar: ${germanError(error, 'Der Server antwortet nicht.')}`, `Not reachable: ${germanError(error, 'The server does not answer.')}`)); }
  };
  container.addEventListener('click', async event => {
    if (event.target.closest('[data-action="servers-again"]')) { load(); return; }
    const open = event.target.closest('[data-server-open]');
    if (open) { openDetail(open.dataset.serverOpen, 'mcp'); return; }
    const edit = event.target.closest('[data-server-edit]');
    if (edit) {
      const server = servers.find(entry => entry.id === edit.dataset.serverEdit);
      const changed = await openServerForm(server);
      if (changed || server.id !== edit.dataset.serverEdit) await load(); // a failed change can also give the server a new id
      if (changed) runCheck(changed);
      return;
    }
    const check = event.target.closest('[data-server-check]');
    if (check) {
      runCheck(check.dataset.serverCheck);
      return;
    }
    const remove = event.target.closest('[data-server-delete]');
    if (remove) {
      const keyed = servers.find(entry => entry.id === remove.dataset.serverDelete)?.headers?.length;
      const keyStays = keyed ? ` ${KEY_STAYS}` : '';
      const id = remove.dataset.serverDelete;
      try {
        if (!await confirmDialog({ run: () => api(`mcp/${encodeURIComponent(id)}`, 'DELETE', undefined, true), title: t(`${remove.dataset.name} entfernen?`, `Remove ${remove.dataset.name}?`), text: t('Deine Orbis können die Werkzeuge dieses Servers danach nicht mehr nutzen. Der Server selbst bleibt, wo er ist.', 'Your Orbis can no longer use the tools of this server afterwards. The server itself stays where it is.') + keyStays, confirm: t('Entfernen', 'Remove'), danger: true })) return;
        toast(t('Server entfernt', 'Server removed')); }
      catch (error) { toast(germanError(error), true); }
      load();
    }
  });
  render();
  const loaded = load();
  return { check: async name => { await loaded; runCheck(name); } };
}

/** The form for one own MCP server, new or `existing`. Resolves the saved name, or false.
 *  The API has no change route: a change removes the old entry and adds the new one (and puts the old one back if that fails;
 *  `existing.id` then is the new id, or empty when the server is gone). */
export async function openServerForm(existing = null) {
  const secrets = await api('secrets', 'GET', undefined, true).catch(() => null);
  if (!secrets && existing) { // without the list a save would drop the access key of the server
    toast(t(`Der Tresor konnte nicht geladen werden. „${existing.name}“ bleibt unverändert. Versuch es gleich noch einmal.`, `The vault could not be loaded. “${existing.name}” stays unchanged. Try again in a moment.`), true);
    return false;
  }
  const inVault = name => (secrets || []).find(entry => entry.name.toLowerCase() === String(name).toLowerCase()); // like the server: upper and lower case are the same
  const vault = (secrets || []).filter(entry => String(entry.name).toLowerCase() !== 'composio' || existing?.headers?.some(header => inVault(header.secret) === entry));
  let kind = existing?.kind || 'https', saving = false;
  // Without command servers only an address works: no choice to make, one sentence says why. One that exists stays editable.
  const onlyHttps = !can('commandServers') && kind === 'https';
  const { layer, close, closed } = modal({
    title: existing ? t(`${existing.name} ändern`, `Change ${existing.name}`) : t('MCP-Server hinzufügen', 'Add MCP server'), form: true, className: 'medium pv-server-form', start: '#pvServerName',
    body: `<label class="fld"><span>Name</span><input class="field" id="pvServerName" maxlength="64" autocomplete="off" spellcheck="false" placeholder="weather" aria-describedby="pvServerNameHint"><small id="pvServerNameHint" class="dialog-hint">${t('Buchstaben, Zahlen, - und _', 'Letters, digits, - and _')}</small></label>
      ${onlyHttps ? '' : '<div class="fld"><span id="pvServerKindLabel">Transport</span><div class="pv-kind" aria-labelledby="pvServerKindLabel"></div></div>'}
      <div data-kind="https"><label class="fld"><span>${t('Adresse (URL)', 'Address (URL)')}</span><input class="field pv-mono" id="pvServerUrl" type="url" maxlength="2000" autocomplete="off" spellcheck="false" placeholder="https://example.com/mcp"${onlyHttps ? ' aria-describedby="pvServerUrlHint"' : ''}>${onlyHttps ? `<small id="pvServerUrlHint" class="dialog-hint">${t('Hier gehen nur Server mit einer Internetadresse, keine Befehle.', 'Only servers with a web address work here, no commands.')}</small>` : ''}</label>
        <fieldset class="pv-optional"><legend>${t('Header (optional)', 'Header (optional)')}</legend>
          <div class="pv-header-row">
            <label class="fld"><span>Name</span><input class="field pv-mono" id="pvServerHeader" maxlength="100" value="Authorization" spellcheck="false" autocomplete="off"></label>
            <label class="fld"><span>${t('Wert', 'Value')}</span><input class="field pv-mono" id="pvServerKey" type="password" maxlength="4096" autocomplete="off" spellcheck="false" placeholder="Bearer …" aria-describedby="pvServerKeyHint"></label>
          </div>
          ${vault.length ? `<label class="fld"><span>${t('Wert aus dem Tresor', 'Value from the vault')}</span>${dropdownHtml({ id: 'pvServerSecret', options: [['', t('Keiner', 'None')], ...vault.map(entry => [entry.name, entry.name])], value: '', label: t('Wert aus dem Tresor', 'Value from the vault') })}</label>` : ''}
          <small id="pvServerKeyHint" class="dialog-hint">${t('Ein neuer Wert wird verschlüsselt im Tresor gespeichert.', 'A new value is stored encrypted in the vault.')}</small>
        </fieldset></div>
      <div data-kind="command" hidden><label class="fld"><span>${t('Befehl', 'Command')}</span><input class="field pv-mono" id="pvServerCommand" maxlength="500" autocomplete="off" spellcheck="false" placeholder="npx"></label>
        <label class="fld"><span>${t('Zusätze zum Befehl (optional)', 'Arguments (optional)')}</span><input class="field pv-mono" id="pvServerArgs" maxlength="2000" autocomplete="off" spellcheck="false" placeholder="-y @scope/mcp-server" aria-describedby="pvServerArgsHint"><small id="pvServerArgsHint" class="dialog-hint">${t('Durch Leerzeichen getrennt. Läuft auf dem OrbitBot-Server.', 'Separated by spaces. Runs on the OrbitBot server.')}</small></label></div>
      <p class="dialog-error" id="pvServerError" role="alert"></p>`,
    foot: `<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button type="submit" class="btn primary" id="pvServerSave">${existing ? t('Speichern', 'Save') : t('Hinzufügen', 'Add')}</button>`,
  });
  const $ = selector => layer.querySelector(selector);
  if (existing) {
    $('#pvServerName').value = existing.name;
    $('#pvServerUrl').value = existing.url || '';
    $('#pvServerCommand').value = existing.command || '';
    $('#pvServerArgs').value = (existing.args || []).join(' ');
    const header = existing.headers?.[0];
    if (header) { if ($('#pvServerSecret')) $('#pvServerSecret').value = inVault(header.secret)?.name || ''; $('#pvServerHeader').value = header.name; }
    layer.querySelectorAll('[data-kind]').forEach(part => { part.hidden = part.dataset.kind !== kind; });
  }
  const shownArgs = $('#pvServerArgs').value;
  const tabs = pillTabs({ items: [{ value: 'https', label: 'HTTP' }, { value: 'command', label: 'stdio' }], value: kind, label: 'Transport', onChange: value => {
    kind = value;
    fail('');
    layer.querySelectorAll('[data-kind]').forEach(part => { part.hidden = part.dataset.kind !== value; });
  } });
  $('.pv-kind')?.append(tabs);
  // The error sits under the field it is about (or at the bottom when it concerns the whole form).
  const fail = (text, focus) => {
    const error = $('#pvServerError'), field = focus ? $(focus)?.closest('.fld') : null;
    if (!layer.isConnected) return showFailure(error, text); // closed while it saved
    if (field) field.after(error); else layer.querySelector('.dialog-footer').before(error);
    error.textContent = text;
    layer.querySelectorAll('.field.error').forEach(item => item.classList.remove('error'));
    if (focus && text) { $(focus)?.classList.add('error'); $(focus)?.focus(); }
  };
  const nameHint = $('#pvServerNameHint'), plainHint = nameHint.textContent;
  $('#pvServerName').addEventListener('input', event => {
    const clean = serverName(event.target.value);
    // L27: say it when the name is changed, not silently.
    nameHint.textContent = clean !== event.target.value ? t(`Gespeichert als „${clean}“`, `Saved as “${clean}”`) : plainHint;
    if (clean !== event.target.value) event.target.value = clean;
  });
  layer.addEventListener('submit', async event => {
    event.preventDefault();
    if (saving) return;
    const name = serverName($('#pvServerName').value);
    if (!name) return fail(t('Name fehlt.', 'Name is missing.'), '#pvServerName');
    if (!callableName(name)) return fail(MCP_ERRORS.mcp_name_invalid, '#pvServerName'); // before the old entry is removed below
    const body = { name, kind };
    const rest = (existing?.headers || []).slice(1); // the form shows the first header only
    if (kind === 'https') {
      const url = $('#pvServerUrl').value.trim();
      if (!url) return fail(t('Die Adresse fehlt.', 'The address is missing.'), '#pvServerUrl');
      if (!/^https:\/\/\S+\.\S+/.test(url)) return fail(t('URL muss mit https:// beginnen, z. B. https://example.com/mcp.', 'URL must start with https://, e.g. https://example.com/mcp.'), '#pvServerUrl');
      body.url = url;
      let secret = $('#pvServerSecret')?.value || '';
      const key = $('#pvServerKey').value.trim();
      if (key) {
        secret = `MCP ${name}`;
        try { // a retry after a failed save updates the entry it already made
          const known = (await api('secrets', 'GET', undefined, true)).find(entry => entry.name === secret);
          if (known) await api(`secrets/${known.id}`, 'PATCH', { name: secret, kind: 'api_key', values: { value: key } }, true);
          else await api('secrets', 'POST', { name: secret, kind: 'api_key', values: { value: key } }, true);
        }
        catch (error) { return fail(germanError(error, t('Header-Wert konnte nicht gespeichert werden.', 'Header value could not be saved.')), '#pvServerKey'); }
      }
      body.headers = [...(secret ? [{ name: ($('#pvServerHeader').value || 'Authorization').trim(), secret }] : []), ...rest];
    } else {
      const command = $('#pvServerCommand').value.trim();
      if (!command) return fail(MCP_ERRORS.command_required, '#pvServerCommand');
      body.command = command;
      const text = $('#pvServerArgs').value;
      body.args = existing && text === shownArgs ? existing.args || [] : splitArgs(text, existing?.args);
      if (existing?.kind === 'command') body.headers = existing.headers || [];
    }
    // Checked before the old entry is removed: the server would refuse the new one and the old one.
    const kept = kind === 'command' ? body.headers || [] : rest;
    const gone = kept.find(header => !inVault(header.secret));
    if (gone) return fail(t(`Der Tresor-Eintrag „${gone.secret}“ fehlt. Lege ihn im Tresor wieder an und öffne „Ändern“ noch einmal.`, `The vault entry “${gone.secret}” is missing. Add it to the vault again, then open “Change” once more.`));
    saving = true; setBusy($('#pvServerSave')); fail('');
    try {
      if (existing?.id) await api(`mcp/${encodeURIComponent(existing.id)}`, 'DELETE', undefined, true);
      try { await api('mcp', 'POST', body, true); }
      catch (error) {
        if (existing) { // put the old entry back so a failed change loses nothing
          const { id: _id, createdAt: _created, ...old } = existing;
          existing.id = (await api('mcp', 'POST', old, true).catch(() => null))?.id || '';
        }
        throw error;
      }
      toast(t(`${name} ist hinzugefügt`, `${name} added`));
      close(name);
    } catch (error) {
      const reason = MCP_ERRORS[error?.code] || germanError(error);
      const lost = existing && !existing.id;
      const again = layer.isConnected ? t('Lass dieses Fenster offen und speichere noch einmal.', 'Keep this window open and save again.') : t('Füge ihn noch einmal hinzu.', 'Add it again.');
      fail(lost ? t(`${reason} Der alte Eintrag „${existing.name}“ konnte nicht wiederhergestellt werden und ist jetzt entfernt. ${again}`, `${reason} The old entry “${existing.name}” could not be restored and is now removed. ${again}`) : reason, error?.code === 'name_taken' || error?.code === 'mcp_name_invalid' ? '#pvServerName' : null);
      saving = false; setBusy($('#pvServerSave'), false);
    }
  });
  return closed;
}

// ---------------------------------------------------------------- page

let page = null;

/** Mounts a connection page into the settings content: `programs` is its own page, `plugins` and `servers` are the tabs of Plugins. */
export function mountProviders(container, tab = 'plugins') {
  if (tab === 'programs') {
    container.innerHTML = `<header class="pv-header"><h1>${t('Programme', 'Programs')}</h1><p>${t('Mit diesen Programmen denken deine Orbis. Melde dich bei mindestens einem an.', 'Your Orbis think with these programs. Sign in to at least one.')}</p></header><div class="pv-body"></div>`;
    mountPrograms(container.querySelector('.pv-body'));
    page = { container, mode: 'programs', tab: () => 'programs' };
    return;
  }
  const revealComposio = tab === 'composio';
  if (tab === 'servers') tab = 'connected'; // the old tab id
  if (!tabsHere().some(([id]) => id === tab)) tab = 'plugins';
  const intro = {
    mac: t('Diese Apps auf deinem Mac dürfen deine Orbis nutzen.', 'Your Orbis may use these apps on your Mac.'),
    other: t('Verbinde Apps über Composio oder füge eigene MCP-Server hinzu. Alle Orbis können sie nutzen.', 'Connect apps through Composio or add your own MCP servers. All Orbis can use them.'),
  };
  container.innerHTML = `<header class="pv-header"><h1>Plugins</h1><p>${intro.other}</p><div class="pv-tabs"></div></header><div class="pv-body" role="tabpanel"></div>`;
  const body = container.querySelector('.pv-body');
  const show = value => {
    tab = value;
    container.querySelector('.pv-header > p').textContent = value === 'mac' ? intro.mac : intro.other;
    const addServer = container.querySelector('.pv-tabs > .btn');
    if (addServer) addServer.hidden = value === 'mac';
    body.replaceChildren();
    body.setAttribute('aria-label', tabsHere().find(([id]) => id === value)[1]);
    const holder = document.createElement('div');
    body.append(holder);
    if (value === 'mac') { mountMacApps(holder); return null; }
    holder.addEventListener('orbit:mcp-removed', () => { if (tab === 'connected') show(tab); }); // removed on its detail page
    const storeView = mountPluginStore(holder, { embedded: true, connected: value === 'connected' });
    if (value !== 'connected') {
      const service = document.createElement('section');
      service.dataset.anchor = 'composio';
      body.prepend(service);
      page.openComposio = mountComposioSettings(service, storeView.refresh);
      // "Erneut versuchen" of the list loads this part again too.
      holder.addEventListener('click', event => {
        if (event.target.closest('[data-action="retry"]') && service.classList.contains('pv-failed')) page.openComposio = mountComposioSettings(service, storeView.refresh);
      });
      return null;
    }
    const own = document.createElement('section');
    own.className = 'st-section pv-own';
    body.append(own);
    return mountServers(own);
  };
  const tabs = pillTabs({ items: tabsHere().map(([value, label]) => ({ value, label })), value: tab, label: t('Bereich', 'Section'), onChange: show });
  const add = document.createElement('button');
  Object.assign(add, { type: 'button', className: 'btn', innerHTML: `${svg('plus', 16)}${t('Eigenen MCP-Server hinzufügen', 'Add your own MCP server')}` });
  add.addEventListener('click', async () => {
    const added = await openServerForm();
    if (!added || !container.contains(tabs)) return;
    tabs.setValue('connected');
    show('connected').check(added); // a new server says at once whether it answers
  });
  add.hidden = tab === 'mac';
  container.querySelector('.pv-tabs').append(tabs, add);
  page = { container, mode: 'plugins', tabs, show, tab: () => tab };
  show(tab);
  if (revealComposio) page.openComposio();
}

/** Settings opens the page again (e.g. from the sidebar): switch tab without a rebuild. */
export function showProvidersTab(tab) {
  if (tab === 'servers') tab = 'connected';
  if (!page?.container.isConnected || page.mode !== 'plugins' || !tab) return false;
  if (tab === 'composio') {
    showProvidersTab('plugins');
    page.openComposio();
    return true;
  }
  if (tab === page.tab()) return showPluginList() !== null;
  if (!tabsHere().some(([id]) => id === tab)) return false;
  page.tabs.setValue(tab);
  page.show(tab);
  return true;
}

export const providersMounted = (container, mode) => !!page && page.container === container && page.mode === mode && !!container.querySelector('.pv-body');
