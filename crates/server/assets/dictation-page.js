// Settings > "Diktieren" in the Mac app: a short try on top, below it the speech models that turn speech into text on this
// Mac, and their download. The Mac app says everything about the models (`models` in `dictation_state`, apps/macos/src/speech_models.rs);
// an older Mac app has none, then settings.js keeps its plain row. The building blocks (`ui`) come from settings.js.
import { hasNative, nativeInvoke } from './core/app.js';
import { macDictation, recognizeOnMac } from './core/dictation.js';
import { svg } from './core/icons.js';
import { lang, t } from './core/i18n.js';
import { formatNumber } from './core/number-value.js';
import { confirmDialog, esc, germanError, loadingBar, loadingRing, reducedMotion, setBar } from './core/ui.js';

const locale = lang === 'en' ? 'en-GB' : 'de-DE';
/** Bytes as macOS counts them (1 MB = 1,000,000). */
export const sizeText = bytes => bytes >= 1e9
  ? `${formatNumber(Math.round(bytes / 1e8) / 10, { locale })} GB`
  : `${formatNumber(Math.round(bytes / 1e6), { locale })} MB`;
const share = model => Math.min(1, model.loaded / model.size);
const loadedText = model => t(`${sizeText(model.loaded)} von ${sizeText(model.size)}`, `${sizeText(model.loaded)} of ${sizeText(model.size)}`);
const LONGEST = 30; // seconds of a try

export const hasModels = mac => Array.isArray(mac?.models);
/** A download runs: the page asks again soon. */
export const modelsBusy = mac => hasModels(mac) && mac.models.some(model => ['loading', 'checking'].includes(model.state));

const used = text => `<span class="st-value small dm-used">${esc(text)}</span>`;
/** The sign in front of a model: in use, here to use, or still to be loaded. */
const sign = kind => `<span class="dm-sign" data-kind="${kind}" aria-hidden="true">${kind === 'used' ? svg('check', 14) : kind === 'load' ? svg('cloudDownload', 18) : kind === 'off' ? svg('desktop', 18) : kind === 'problem' ? svg('alert', 18) : ''}</span>`;
const act = (ui, text, action, id, kind = 'small', more = '') => ui.button(text, `id="dictation-${action}-${esc(id)}" data-action="dictation-${action}" data-model="${esc(id)}" ${more}`, kind);

/** What stands at the end of a model's row. `here`: dictation happens on this Mac, not on the server. */
function modelEnd(ui, model, primary, here) {
  const name = `aria-label="${esc(model.name)}: `;
  const remove = `<button type="button" class="btn small quiet dm-bin" id="dictation-remove-${esc(model.id)}" data-action="dictation-remove" data-model="${esc(model.id)}" title="${t('Löschen', 'Delete')}" ${name}${t('Löschen', 'Delete')}">${svg('trash', 16)}</button>`;
  if (model.state === 'checking') return `<span class="st-value small" role="status">${t('Wird geprüft …', 'Checking …')}</span>`;
  if (model.state === 'loading') return act(ui, t('Abbrechen', 'Cancel'), 'cancel', model.id, 'small quiet', `${name}${t('Abbrechen', 'Cancel')}"`);
  if (model.state === 'ready') return remove + (model.active && here ? used(t('Aktiv', 'Active')) : act(ui, t('Benutzen', 'Use'), 'use', model.id, 'small', `${name}${t('Benutzen', 'Use')}"`));
  const word = model.state === 'error' ? t('Erneut versuchen', 'Try again') : model.state === 'paused' ? t('Fortsetzen', 'Resume') : t('Laden', 'Download');
  return (model.loaded ? '' : `<span class="st-value small dm-size">${esc(sizeText(model.size))}</span>`)
    + (model.loaded ? act(ui, t('Verwerfen', 'Discard'), 'remove', model.id, 'small danger quiet', `${name}${t('Verwerfen', 'Discard')}"`) : '')
    + act(ui, word, 'load', model.id, primary ? 'small primary' : 'small', `${name}${word}" ${model.fits ? '' : 'disabled'}`);
}

function modelRow(ui, model, primary, here) {
  const waits = model.state !== 'ready' && !model.loaded; // then its size stands beside the button
  const facts = [waits ? '' : sizeText(model.size), model.languages, model.by].filter(Boolean).map(esc).join(' · ');
  const loading = model.state === 'loading';
  const full = model.state !== 'ready' && !loading && !model.fits ? `<small class="dm-problem">${esc(t(`Dafür ist zu wenig Platz auf dem Mac (${sizeText(model.free)} frei).`, `There is too little space on the Mac (${sizeText(model.free)} free).`))}</small>` : '';
  const note = model.state === 'error' ? `<small class="dm-problem" role="alert">${esc(model.error || t('Das Laden hat nicht geklappt.', 'The download did not work.'))}</small>`
    : model.state === 'paused' ? `<small>${esc(t(`Angehalten: ${loadedText(model)}`, `Paused: ${loadedText(model)}`))}</small>${full}` : full;
  return `<div class="st-row dm-row" data-model-row="${esc(model.id)}" data-state="${esc(model.state)}">${sign(model.state === 'ready' ? (model.active && here ? 'used' : 'ready') : model.state === 'error' ? 'problem' : 'load')}<span class="st-text">
      <b>${esc(model.name)}${model.recommended ? `<span class="chip chip--soft chip--accent">${t('Empfohlen', 'Recommended')}</span>` : ''}</b>
      <small class="dm-use">${esc(model.text)}</small><small>${facts}</small>${note}
      ${loading ? `<span class="dm-progress">${loadingBar()}<small data-loaded>${esc(loadedText(model))}</small></span>` : ''}
    </span><span class="st-end">${modelEnd(ui, model, primary, here)}</span></div>`;
}

function appleRow(ui, apple, here) {
  const busy = apple.state === 'installing';
  const set = ui.button(busy ? t('Wird eingerichtet …', 'Setting up …') : t('Einrichten', 'Set up'), `data-action="mac-dictation-install" ${busy ? 'disabled' : ''}`, 'small');
  const off = ui.button(t('Ausschalten', 'Turn off'), 'data-action="mac-dictation-remove"', 'small quiet');
  const ready = apple.state === 'ready';
  return `<div class="st-row dm-row" data-model-row="apple">${sign(ready && apple.active && here ? 'used' : ready ? 'ready' : 'off')}<span class="st-text"><b>${t('Apple-Spracherkennung', 'Apple speech recognition')}</b>
      <small class="dm-use">${t('Schon auf deinem Mac. Springt auch ein, wenn ein anderes Modell ausfällt.', 'Already on your Mac. Also steps in when another model fails.')}</small>
      <small>${t('Ohne Download · Sprache der App', 'No download · language of the app')}</small>
      ${apple.state === 'error' && apple.error ? `<small class="dm-problem">${esc(apple.error)}</small>` : ''}</span>
    <span class="st-end">${!ready ? set : off + (apple.active && here ? used(t('Aktiv', 'Active')) : act(ui, t('Benutzen', 'Use'), 'use', 'apple'))}</span></div>`;
}

// ---------------------------------------------------------------- the try

let trial = null; // {step: 'asking'|'recording'|'working'|'done'|'error', rec, stream, start, text, by, seconds, note, problem}
let repaint = () => {};
let onThisMac = true; // the page as last drawn: dictation happens here, not on the server

const clock = seconds => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
export const secondsText = seconds => (seconds === 1 ? t('1 Sekunde', '1 second') : t(`${formatNumber(seconds, { locale })} Sekunden`, `${formatNumber(seconds, { locale })} seconds`));
const spoken = () => Math.floor((Date.now() - trial.start) / 1000);

/** The large round button records and stops; what it heard stands right under it. */
function stage(ui, mac, here) {
  const step = trial?.step || 'idle', ready = mac.state === 'ready' || mac.retry === true;
  const waits = ['asking', 'working'].includes(step);
  const name = step === 'recording' ? t('Fertig', 'Done') : waits ? (step === 'asking' ? t('Mikrofon …', 'Microphone …') : t('Wird zu Text …', 'Turning into text …'))
    : ['done', 'error'].includes(step) ? t('Nochmal', 'Again') : t('Aufnehmen', 'Record');
  // Not `disabled` while it waits: that would drop the keyboard focus.
  const mic = `<button type="button" class="dm-mic" id="dictation-try" data-action="dictation-try" aria-label="${esc(name)}" title="${esc(name)}" ${ready ? '' : 'disabled'} ${waits ? 'aria-disabled="true" aria-busy="true"' : ''}>${waits ? loadingRing(24) : svg(step === 'recording' ? 'stop' : 'mic', 28)}</button>`;
  const active = mac.models.find(model => model.active)?.name || (mac.apple.state === 'ready' ? t('Apple-Spracherkennung', 'Apple speech recognition') : '');
  const facts = step === 'done' ? [trial.by, secondsText(trial.seconds)].filter(Boolean).join(' · ') : '';
  const words = {
    recording: () => `<span class="dm-live"><span class="chat-wave" aria-hidden="true">${'<i></i>'.repeat(32)}</span><small data-clock>${clock(spoken())}</small></span>`,
    asking: () => `<b role="status">${esc(name)}</b>`,
    working: () => `<b role="status">${esc(name)}</b>`,
    done: () => `<p class="dm-heard" role="status">${esc(trial.text || t('Ich habe nichts verstanden. Sprich etwas lauter und versuch es noch einmal.', 'I did not catch that. Speak a little louder and try again.'))}</p>${trial.text ? `<small>${esc(facts)}</small>` : ''}${trial.note ? `<small class="dm-problem">${esc(trial.note)}</small>` : ''}`,
    error: () => `<small class="dm-problem" role="alert">${esc(trial.problem)}</small>`,
    idle: () => `<b>${t('Sprich einen Satz', 'Say a sentence')}</b><small>${ready ? t('Danach siehst du hier, was angekommen ist. Die Aufnahme wird sofort gelöscht.', 'You then see here what came through. The recording is deleted at once.') : t('Lade zuerst ein Modell oder richte Apple ein.', 'Download a model or set up Apple first.')}</small>`,
  }[step]();
  const with_ = active && `<p class="dm-now">${here ? t('Du diktierst mit', 'You dictate with') : t('Probe auf diesem Mac mit', 'A try on this Mac with')} <b>${esc(active)}</b></p>`;
  return ui.section('', ui.card(`<div class="dm-stage" data-step="${step}">${with_}${mic}<div class="dm-words">${words}</div></div>`), 'dictation-try');
}

function stopTracks() {
  if (!trial) return;
  clearInterval(trial.tick);
  cancelAnimationFrame(trial.frame);
  trial.stream?.getTracks().forEach(track => track.stop());
  trial.ctx?.close().catch(() => {});
}

/** The page is left: nothing goes on recording behind it. */
export function endTrial() {
  if (!trial) return;
  if (trial.rec) trial.rec.onstop = null;
  if (trial.rec?.state === 'recording') trial.rec.stop();
  stopTracks();
  trial = null;
}

/** The level of the microphone in the bars; only decoration. */
function showLevel(run) {
  if (reducedMotion()) return;
  try {
    run.ctx = new AudioContext();
    const analyser = run.ctx.createAnalyser();
    analyser.fftSize = 256;
    run.ctx.createMediaStreamSource(run.stream).connect(analyser);
    const values = new Uint8Array(analyser.frequencyBinCount);
    const draw = () => {
      if (trial !== run || run.step !== 'recording') return;
      analyser.getByteFrequencyData(values);
      // The ring around the button breathes with the voice.
      document.querySelector('.dm-mic')?.style.setProperty('--level', (Math.max(...values.subarray(2, 40)) / 255).toFixed(3));
      document.querySelectorAll('.dm-live .chat-wave i').forEach((bar, i) => { bar.style.transform = `scaleY(${(0.15 + 0.85 * Math.min(1, values[2 + i * 2] / 255 * 1.4)).toFixed(3)})`; });
      run.frame = requestAnimationFrame(draw);
    };
    draw();
  } catch { /* no level */ }
}

const micProblem = error => ['NotFoundError', 'NotReadableError', 'AbortError', 'OverconstrainedError'].includes(error?.name)
  ? t('Das Mikrofon lässt sich gerade nicht nutzen. Prüfe, ob eins angeschlossen ist.', 'The microphone cannot be used right now. Check that one is connected.')
  : t('OrbitBot darf das Mikrofon nicht nutzen. Erlaube es in den Systemeinstellungen unter Mikrofon.', 'OrbitBot is not allowed to use the microphone. Allow it in System Settings under Microphone.');

async function toggleTrial() {
  if (trial?.step === 'recording') { trial.rec.stop(); return; }
  if (['asking', 'working'].includes(trial?.step)) return;
  const run = { step: 'asking' };
  trial = run;
  repaint();
  const fail = problem => { if (trial !== run) return; stopTracks(); trial = { step: 'error', problem }; repaint(); };
  let stream;
  try { stream = await navigator.mediaDevices.getUserMedia({ audio: true }); } catch (error) { return fail(micProblem(error)); }
  if (trial !== run) { stream.getTracks().forEach(track => track.stop()); return; } // the page was left meanwhile
  run.stream = stream;
  const chunks = [];
  try { run.rec = new MediaRecorder(stream); } catch { return fail(t('Hier ist keine Audioaufnahme möglich.', 'Audio recording is not possible here.')); }
  run.rec.ondataavailable = event => { if (event.data.size) chunks.push(event.data); };
  run.rec.onstop = async () => {
    stopTracks();
    run.step = 'working';
    repaint();
    const began = performance.now();
    try {
      // Always this Mac, whatever the setting says: a try never goes to the server.
      const heard = await recognizeOnMac(new Blob(chunks, { type: run.rec.mimeType || 'audio/mp4' }), lang);
      if (trial !== run) return;
      trial = { step: 'done', text: heard.text.trim(), by: heard.by, note: heard.fallback || heard.notice, seconds: Math.max(0.1, Math.round((performance.now() - began) / 100) / 10) };
    } catch (error) { return fail(germanError(error, t('Das Diktat hat nicht geklappt.', 'Dictation did not work.'))); }
    repaint();
  };
  run.start = Date.now();
  run.rec.start();
  run.step = 'recording';
  run.tick = setInterval(() => {
    const at = document.querySelector('.dm-live [data-clock]');
    if (at) at.textContent = clock(spoken());
    if (spoken() >= LONGEST && run.rec.state === 'recording') run.rec.stop();
  }, 250);
  repaint();
  showLevel(run);
}

// ---------------------------------------------------------------- the page

const licence = model => model.licenseUrl ? `<a href="${esc(model.licenseUrl)}" target="_blank" rel="noopener noreferrer">${esc(model.license)}</a>` : esc(model.license);

/** The try and the models. `paint` draws the page again; without `here` the server is in use and "Use" changes to this Mac. */
export function modelsHtml(ui, mac, paint, here = true) {
  repaint = paint;
  onThisMac = here;
  const chosen = mac.models.some(model => model.active) || mac.models.some(model => ['loading', 'checking'].includes(model.state));
  const rows = mac.models.map(model => modelRow(ui, model, model.recommended && !chosen, here)).join('');
  const credits = mac.models.map(model => `<a href="${esc(model.url)}" target="_blank" rel="noopener noreferrer">${esc(model.name)}</a> (${esc(model.by)}${model.base ? esc(t(`, auf Basis von ${model.base}`, `, based on ${model.base}`)) : ''}, ${licence(model)})`).join(', ');
  const open = document.querySelector('.dm-credits')?.open; // a repaint keeps it unfolded
  return stage(ui, mac, here)
    + `<section class="st-section" data-anchor="speech"><h2>${t('Sprachmodell auf diesem Mac', 'Speech model on this Mac')}</h2>${ui.card(rows + appleRow(ui, mac.apple, here))}
      <p class="st-hint-text">${here ? t('Deine Aufnahmen bleiben auf diesem Mac und werden nach dem Umwandeln gelöscht.', 'Your recordings stay on this Mac and are deleted once they are text.')
        : t('Zurzeit wandelt dein Server die Aufnahmen um. Mit „Benutzen“ bleiben sie auf diesem Mac.', 'Your server turns recordings into text right now. With “Use” they stay on this Mac.')} ${t('Nur das Modell wird aus dem Internet geladen, und nur, wenn du auf „Laden“ klickst.', 'Only the model comes from the internet, and only when you click “Download”.')}</p></section>`
    + (credits ? `<details class="dm-credits" ${open ? 'open' : ''}><summary>${svg('chevr', 14)}${t('Herkunft und Lizenzen', 'Origin and licences')}</summary><p>${t('Modelle', 'Models')}: ${credits}. ${t('Umgewandelt und verkleinert von handy-computer für transcribe.cpp (MIT), geladen von huggingface.co.', 'Converted and reduced by handy-computer for transcribe.cpp (MIT), downloaded from huggingface.co.')}</p></details>` : '');
}

/** After a paint, and while only the numbers of a download change. */
export function showProgress(content, mac) {
  for (const model of hasModels(mac) ? mac.models : []) {
    const row = model.state === 'loading' && content.querySelector(`[data-model-row="${CSS.escape(model.id)}"]`);
    if (!row) continue;
    const bar = row.querySelector('.loading-bar');
    bar?.setAttribute('aria-label', model.name);
    setBar(bar, share(model));
    const words = row.querySelector('[data-loaded]');
    if (words) words.textContent = loadedText(model);
  }
}

const appleReady = () => macDictation()?.apple?.state === 'ready';
/** What turning Apple off means here: with a downloaded model in use dictation goes on. */
export function appleOffWords() {
  const active = macDictation()?.models?.find(model => model.active);
  return {
    title: t('Apple-Spracherkennung ausschalten?', 'Turn off Apple speech recognition?'),
    text: `${!onThisMac ? '' : active ? t(`Du diktierst weiter mit ${active.name}. Fällt es aus, springt Apple nicht mehr ein. `, `You keep dictating with ${active.name}. If it fails, Apple no longer steps in. `)
      : t('Danach kannst du hier nicht mehr diktieren, bis du ein Modell benutzt. ', 'You then cannot dictate here until you use a model. ')}${t('Du kannst sie jederzeit wieder einrichten.', 'You can set it up again at any time.')}`,
    confirm: t('Ausschalten', 'Turn off'),
  };
}

/** The buttons of the page. `chooseMac` makes this Mac the place of dictation. */
export async function dictationAction(action, id, { reload, chooseMac }) {
  if (!hasNative()) return;
  if (action === 'dictation-try') return toggleTrial();
  const what = action.replace('dictation-', '');
  const model = macDictation()?.models?.find(one => one.id === id);
  if (what === 'remove') {
    const part = model?.state !== 'ready';
    try {
      // The dialog stays with a busy button until the file is gone: a recording at work is finished first.
      await confirmDialog({
        run: () => nativeInvoke('dictation_model', { id, action: what }),
        title: part ? t('Angefangenen Download verwerfen?', 'Discard the started download?') : t(`${model.name} löschen?`, `Delete ${model.name}?`),
        text: part ? t('Beim nächsten Mal lädt das Modell von vorn.', 'Next time the model loads from the start.')
          : model.active && onThisMac ? `${appleReady() ? t('Danach diktierst du mit Apple.', 'You then dictate with Apple.') : t('Danach kannst du hier nicht mehr diktieren, bis du ein anderes Modell wählst oder Apple einrichtest.', 'You then cannot dictate here until you choose another model or set up Apple.')} ${t('Du kannst das Modell jederzeit wieder laden.', 'You can download the model again at any time.')}`
            : t('Du kannst das Modell jederzeit wieder laden.', 'You can download the model again at any time.'),
        confirm: part ? t('Verwerfen', 'Discard') : t('Löschen', 'Delete'), danger: true,
      });
    } finally { await reload(); }
    return;
  }
  try {
    await nativeInvoke('dictation_model', { id, action: what });
    if (what === 'use') await chooseMac();
  } finally { await reload(); }
}
