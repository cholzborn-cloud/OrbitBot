import { api, store } from './core/app.js';
import { dropdown, esc } from './core/ui.js';
import { createSwitch } from './core/cell-switch.js';
import { svg } from './core/icons.js';
import { lang, t } from './core/i18n.js';
import { PROGRAM, loadProgramModels, modelCache, modelLabel, startEffort } from './core/model-picker.js';
import { groupModels, modelName } from './core/models.js';

// The parts of the routine form that not every routine needs (ADR 39): a model of its own, the script that looks
// before a run, and the Orbis that work on with the result. Each part gives its
// field and says what changed; the form in routines.js puts them together and saves.

const SEP = '::';
const keyOf = own => (own ? `${own.harness}${SEP}${own.model || ''}` : '');

/** The choices: the Orbi's model first, then the newest models of every signed-in program, and what is stored now. */
export function modelOptions(owner, own, programs, cache = modelCache) {
  const nameOf = (program, model) => {
    const name = modelName(model);
    return program === 'claude' && !/^claude\b/i.test(name) ? `Claude ${name}` : name;
  };
  const options = [['', t(`Wie ${owner.name} (${modelLabel(owner, cache.get(owner.harness)?.models)})`, `Same as ${owner.name} (${modelLabel(owner, cache.get(owner.harness)?.models)})`)]];
  for (const program of programs) {
    for (const model of groupModels(cache.get(program)?.models || []).newest) options.push([keyOf({ harness: program, model: model.id }), nameOf(program, model)]);
  }
  if (own && !options.some(([key]) => key === keyOf(own))) options.push([keyOf(own), own.model ? modelLabel(own, cache.get(own.harness)?.models) : PROGRAM[own.harness] || own.harness]);
  return options;
}

/** "Welches Modell?" The chat keeps its own model, whatever is chosen here. */
export function modelField(routine, owner) {
  const el = document.createElement('div');
  el.className = 'fld';
  el.id = 'rtModelField';
  const own = routine?.model || null, before = keyOf(routine?.model), label = t('Welches Modell?', 'Which model?');
  let programs = [...new Set([owner.harness, own?.harness].filter(Boolean))], value = keyOf(own), run = 0;
  const draw = () => {
    if (el.contains(document.activeElement)) return; // never under the user's hand
    el.innerHTML = `<span>${label}</span>`;
    el.append(dropdown({ id: 'rtModel', options: modelOptions(owner, own, programs), value, label, onChange: next => { value = next; } }));
  };
  const load = () => {
    const mine = ++run, again = () => { if (mine === run && el.isConnected) draw(); };
    draw();
    for (const program of programs) loadProgramModels(program, owner, again).then(again);
    api('harnesses/auth', 'GET', undefined, true).then(result => {
      if (mine !== run) return;
      programs = [...new Set([...programs, ...(result.harnesses || []).filter(item => item.state === 'ok' && PROGRAM[item.id]).map(item => item.id)])];
      for (const program of programs) loadProgramModels(program, owner, again).then(again);
    }).catch(() => {});
  };
  return {
    el, load,
    /** `model` for the server when it changed. */
    patch() {
      if (value === before) return {};
      if (!value) return { model: null };
      const at = value.indexOf(SEP), harness = value.slice(0, at), model = value.slice(at + SEP.length);
      const efforts = modelCache.get(harness)?.models?.find(item => item.id === model)?.efforts || [];
      return { model: { harness, model, effort: startEffort(harness, model, efforts) } };
    },
  };
}

/** One line for the row of a routine: the model it runs with, when it is its own. */
export const modelLine = routine => (routine.model ? esc(routine.model.model ? modelLabel(routine.model, modelCache.get(routine.model.harness)?.models) : PROGRAM[routine.model.harness] || routine.model.harness) : '');

const RESULT = { news: t('Neues gefunden', 'Found something new'), nothing: t('Nichts Neues', 'Nothing new'), error: t('Hat nicht geklappt', 'Did not work') };
const moment = at => new Date(at).toLocaleString(lang === 'en' ? 'en-GB' : 'de-DE', { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
/** "Zuletzt Do., 24. Dez., 08:00: Nichts Neues" */
export const lookedLine = check => {
  if (!check?.last) return t('Hat noch nicht nachgesehen.', 'Has not looked yet.');
  const { at, result, text } = check.last, what = RESULT[result] || result;
  return t(`Zuletzt ${moment(at)}: ${what}${result === 'error' && text ? `. ${text}` : ''}`, `Last ${moment(at)}: ${what}${result === 'error' && text ? `. ${text}` : ''}`);
};

/** "Schaut vorher nach, ob es Neues gibt": the Orbi wrote the script; the user reads it and may switch it off. */
export function checkField(routine, changed = () => {}) {
  const el = document.createElement('div');
  el.className = 'fld rt-check';
  el.id = 'rtCheckField';
  const check = routine?.check;
  let on = !!check;
  el.hidden = !check;
  if (!check) return { el, patch: () => ({}), on: () => false };
  const hint = document.createElement('small');
  const say = () => { hint.textContent = on ? t('Gibt es nichts Neues, bleibt der Chat still und es kostet nichts von deinem Limit.', 'With nothing new the chat stays quiet and none of your limit is used.') : t('Aus: Die Routine läuft jedes Mal. Dein Orbi kann das Nachsehen wieder einrichten.', 'Off: the routine runs every time. Your Orbi can set the look up again.'); };
  el.append(createSwitch({ selected: on, label: t('Schaut vorher nach, ob es Neues gibt', 'Looks first whether there is anything new'), id: 'rtCheck', onChange: value => { on = value; say(); changed(); } }).el, hint);
  say();
  el.insertAdjacentHTML('beforeend', `<details class="chat-details"><summary>${t('Details', 'Details')}${svg('chevd', 14)}</summary>
    <p>${esc(lookedLine(check))}</p>${check.last?.result === 'news' && check.last.text ? `<p class="rt-found">${esc(check.last.text)}</p>` : ''}
    <p>${t('Dieses Skript hat dein Orbi zum Nachsehen geschrieben. Was eine Freigabe bräuchte, lehnt OrbitBot ab.', 'Your Orbi wrote this script to look. OrbitBot refuses whatever would need an approval.')}</p><pre tabindex="0">${esc(check.script)}</pre></details>`);
  return { el, patch: () => (on ? {} : { check: null }), on: () => on };
}

const MAX_NEXT = 3;
const nameOf = id => store.get().bots.find(bot => bot.id === id)?.name || t('Gelöschter Orbi', 'Deleted Orbi');

/** "Danach macht weiter: Bea, dann Carl", for the row of a routine. */
export const nextLine = routine => (routine.next?.length ? t(`Danach macht weiter: ${routine.next.map(item => nameOf(item.botId)).join(', dann ')}`, `Then continues with: ${routine.next.map(item => nameOf(item.botId)).join(', then ')}`) : '');

/** "Danach macht weiter": the Orbis that work on with the result, each with its job, in order. */
export function nextField(routine, owner) {
  const el = document.createElement('div');
  el.className = 'fld rt-next-field';
  el.id = 'rtNextField';
  let list = (routine?.next || []).map(item => ({ ...item })), wrong = -1;
  const before = JSON.stringify(routine?.next || []), title = t('Danach macht weiter', 'Then continues with');
  /** Nobody hands on to itself: the Orbi before is no choice. */
  const choices = index => {
    const previous = index ? list[index - 1].botId : owner.id, now = list[index]?.botId;
    const options = store.get().bots.filter(item => item.id !== previous).map(item => [item.id, item.name]);
    if (now && !options.some(([id]) => id === now)) options.push([now, nameOf(now)]);
    return options;
  };
  const draw = focus => {
    el.innerHTML = `<span id="rtNextTitle">${title}</span>`;
    list.forEach((item, index) => {
      const row = document.createElement('div'), name = nameOf(item.botId);
      row.className = 'rt-next-step';
      row.dataset.step = index;
      const head = document.createElement('div');
      head.className = 'rt-next-head';
      const pick = document.createElement('div');
      pick.className = 'fld';
      pick.append(dropdown({ id: `rtNext${index}`, options: choices(index), value: item.botId, label: t(`${index + 1}. Orbi`, `Orbi ${index + 1}`), onChange: value => { item.botId = value; draw(); el.querySelector(`#rtNext${index} button`)?.focus(); } }));
      head.append(pick);
      head.insertAdjacentHTML('beforeend', `<button type="button" class="btn small quiet" data-remove aria-label="${esc(t(`${name} entfernen`, `Remove ${name}`))}">${t('Entfernen', 'Remove')}</button>`);
      row.append(head);
      row.insertAdjacentHTML('beforeend', `<textarea class="field" rows="2" maxlength="4000" aria-label="${esc(t(`Auftrag für ${name}`, `Job for ${name}`))}" placeholder="${esc(t('Was soll mit dem Ergebnis passieren?', 'What should happen with the result?'))}">${esc(item.brief)}</textarea>${wrong === index ? `<small class="rt-error" role="alert">${t('Schreib auf, was dieser Orbi tun soll.', 'Write down what this Orbi should do.')}</small>` : ''}`);
      row.querySelector('textarea').addEventListener('input', event => { item.brief = event.target.value; if (wrong === index && item.brief.trim()) { wrong = -1; row.querySelector('.rt-error')?.remove(); } });
      row.querySelector('[data-remove]').addEventListener('click', () => { list.splice(index, 1); wrong = -1; draw(); el.querySelector('[data-add]')?.focus(); });
      el.append(row);
    });
    const free = choices(list.length);
    if (list.length < MAX_NEXT && free.length) {
      el.insertAdjacentHTML('beforeend', `<button type="button" class="btn small" data-add>${list.length ? t('Noch einen Orbi anhängen', 'Add another Orbi') : t('Ergebnis an einen Orbi weitergeben', 'Hand the result on to an Orbi')}</button>`);
      el.querySelector('[data-add]').addEventListener('click', () => { list.push({ botId: free[0][0], brief: '' }); draw(list.length - 1); });
    }
    const gone = list.some(item => !store.get().bots.some(bot => bot.id === item.botId));
    if (gone) el.insertAdjacentHTML('beforeend', `<small class="rt-error">${t('Einen dieser Orbis gibt es nicht mehr. Wähle einen anderen oder entferne ihn.', 'One of these Orbis no longer exists. Pick another one or remove it.')}</small>`);
    else if (list.length) el.insertAdjacentHTML('beforeend', `<small>${esc(t(`Das Ergebnis steht am Ende im Chat von ${nameOf(list.at(-1).botId)}. Gibt es nichts Neues, passiert nichts.`, `The result ends up in the chat of ${nameOf(list.at(-1).botId)}. With nothing new, nothing happens.`))}</small>`);
    if (focus != null) el.querySelector(`[data-step="${focus}"] textarea`)?.focus();
  };
  draw();
  return {
    el,
    /** The first Orbi without a job gets the cursor and a line; `show` opens the part the field stands in. */
    check(show) {
      wrong = list.findIndex(item => !item.brief.trim());
      if (wrong >= 0) { show?.(); draw(wrong); }
      return wrong < 0;
    },
    patch: () => (JSON.stringify(list) === before ? {} : { next: list.map(item => ({ botId: item.botId, brief: item.brief.trim() })) }),
  };
}

/** The order of an open list: `places` (ids as shown, null = just opened) stays, gone ones fall out, a new one of `sorted` comes in after the one before it. */
export function placesOf(places, sorted) {
  if (!places) return sorted;
  const kept = places.filter(id => sorted.includes(id));
  sorted.forEach((id, i) => { if (!kept.includes(id)) kept.splice(i ? kept.indexOf(sorted[i - 1]) + 1 : 0, 0, id); });
  return kept;
}

// ---------------------------------------------------------------------------- times in words
export const pad = number => String(number).padStart(2, '0');
const hm = (hour, minute) => `${Number(hour)}:${pad(Number(minute))}`;
/** Plain spoken time: "8 Uhr", "8:30 Uhr". */
export const timeLabel = (hour, minute) => lang === 'en' ? hm(hour, minute) : Number(minute) ? `${hm(hour, minute)} Uhr` : `${Number(hour)} Uhr`;
export const joinList = items => items.length > 1 ? `${items.slice(0, -1).join(', ')}${t(' und ', ' and ')}${items[items.length - 1]}` : items[0] ?? '';
const regularStep = values => values.length > 1 && values.every((value, index) => index === 0 || value - values[index - 1] === values[1] - values[0]) ? values[1] - values[0] : 0;

/** Only a complete cycle (00,15,30,45) is "every 15 minutes". Ranges, offsets and lists keep their endpoints. */
export function describeTimes(hours, minutes) {
  const step = regularStep(minutes), fullHour = step && !minutes[0] && step * minutes.length === 60;
  if (hours.length * minutes.length <= 4) {
    const times = joinList(hours.flatMap(hour => minutes.map(minute => timeLabel(hour, minute))));
    return t(`um ${times}`, `at ${times}`);
  }
  const interval = step === 1 ? t('jede Minute', 'every minute') : t(`alle ${step} Minuten`, `every ${step} minutes`);
  if (hours.length === 24 && fullHour) return interval;
  if (regularStep(hours) === 1 && hours.length < 24 && (minutes.length === 1 || fullHour)) {
    const first = timeLabel(hours[0], minutes[0]), last = timeLabel(hours.at(-1), minutes.at(-1));
    const rate = fullHour ? interval : t('stündlich', 'hourly');
    return t(`${rate} von ${first} bis ${last}`, `${rate} from ${first} to ${last}`);
  }
  if (minutes.length === 1) {
    if (hours.length === 24) return minutes[0] ? t(`jede Stunde zur Minute ${pad(minutes[0])}`, `every hour at minute ${pad(minutes[0])}`) : t('jede Stunde', 'every hour');
    const every = regularStep(hours), at = hours.map(hour => timeLabel(hour, minutes[0]));
    if (!every) return t(`um ${joinList(at)}`, `at ${joinList(at)}`);
    const rate = t(`alle ${every} Stunden`, `every ${every} hours`);
    return every * hours.length === 24 && !hours[0] && !minutes[0] ? rate : t(`${rate} von ${at[0]} bis ${at.at(-1)}`, `${rate} from ${at[0]} to ${at.at(-1)}`);
  }
  const hourList = joinList(hours.map(pad));
  const when = hours.length === 24 ? t('jede Stunde', 'every hour') : t(`in den Stunden ${hourList}`, `during hours ${hourList}`);
  if (fullHour) return `${when}, ${interval}`;
  const list = joinList(minutes.map(pad));
  if (step && minutes.length > 3) return t(`${when}, ${interval} von Minute ${pad(minutes[0])} bis ${pad(minutes.at(-1))}`, `${when}, ${interval} from minute ${pad(minutes[0])} to ${pad(minutes.at(-1))}`);
  return t(`${when} zu den Minuten ${list}`, `${when} at minutes ${list}`);
}
