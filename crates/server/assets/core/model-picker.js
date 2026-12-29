// The ONE model picker (mountModelPicker, the HeroUI Model Selector) and what it needs: the models per program (remembered in this browser, refreshed in the background), model names,
// and the effort remembered per model. Used by the chat bar (chat.js), the Orbi editor (orbis.js) and the settings (settings.js).
import { api } from './app.js';
import { createModelSelector } from './model-selector.js';
import { brandLogo, svg } from './icons.js';
import { t } from './i18n.js';
import { HARNESS_LABELS, HARNESS_ORDER, groupModels, modelName, niceModel } from './models.js';

export const PROGRAM = Object.fromEntries(HARNESS_ORDER.map(id => [id, HARNESS_LABELS[id]]));
const MODEL_STORE = 'orbit.modelle.v1';
// program -> { models, error }. Kept in localStorage so the menu opens instantly with the last known state.
export const modelCache = new Map((() => { try { return Object.entries(JSON.parse(localStorage.getItem(MODEL_STORE) || '{}').models || {}).map(([id, entry]) => [id, { ...entry, models: (entry.models || []).filter(model => id === 'cursor' || !/^auto$/i.test(model.id)) }]); } catch { return []; } })());
export const storedPrograms = (() => { try { return (JSON.parse(localStorage.getItem(MODEL_STORE) || '{}').programs || []).filter(id => PROGRAM[id]); } catch { return []; } })();
export const persistModels = (programs) => { try { localStorage.setItem(MODEL_STORE, JSON.stringify({ models: Object.fromEntries(modelCache), programs: programs || storedPrograms })); } catch {} };
const refreshing = new Map(); // program -> running refresh
export const modelLabel = (bot, models) => {
  const id = bot.engine?.model || bot.model; // what the server runs (engine.rs), else what is stored
  if (!id) return PROGRAM[bot.harness] || bot.harness;
  if (/^auto$/i.test(id)) return 'Auto';
  const hit = models?.find(item => item.id === id || item.aliases?.includes(id));
  return hit ? modelName(hit) : niceModel(id);
};
// The effort is remembered per model (this browser/app), so switching back restores it.
const effortKey = (harness, model) => `orbit.stufe.${harness}.${model}`;
const savedEffort = (harness, model) => { try { return localStorage.getItem(effortKey(harness, model)) || null; } catch { return null; } };
export const saveEffort = (harness, model, effort) => { try { localStorage.setItem(effortKey(harness, model), effort); } catch {} };
/** The effort a model starts with: the remembered one if it still exists, else Mittel, else none. */
export const startEffort = (harness, model, efforts) => {
  const saved = savedEffort(harness, model);
  return saved && efforts.includes(saved) ? saved : efforts.includes('medium') ? 'medium' : efforts[0] || null;
};

/** Last known models at once; a refresh runs in the background and only replaces the list when it differs. */
export async function loadProgramModels(program, bot, onChange) {
  const known = modelCache.get(program);
  if (!refreshing.has(program)) {
    const own = bot.harness === program ? `?botId=${encodeURIComponent(bot.id)}` : '';
    const run = api(`harnesses/${encodeURIComponent(program)}/models${own}`, 'GET', undefined, true)
      .then(result => {
        if (result.models && program !== 'cursor') result.models = result.models.filter(model => !/^auto$/i.test(model.id)); // "Auto" only for Cursor
        if (result.error || !result.models?.length) return null;
        const changed = JSON.stringify(modelCache.get(program)?.models) !== JSON.stringify(result.models);
        if (changed) { modelCache.set(program, { models: result.models, error: false }); persistModels(); }
        return changed;
      }).catch(() => null).finally(() => refreshing.delete(program));
    refreshing.set(program, run);
  }
  const run = refreshing.get(program);
  run?.then(changed => { if (changed) onChange?.(); });
  if (known) return known;
  await run;
  return modelCache.get(program) || { models: [], error: true };
}

/** The effort levels in words (chat bar, model selector). */
export const EFFORT = { off: t('Aus', 'Off'), minimal: t('Minimal', 'Minimal'), low: t('Niedrig', 'Low'), medium: t('Mittel', 'Medium'), high: t('Hoch', 'High'), xhigh: t('Sehr hoch', 'Very high'), max: t('Maximal', 'Maximum'), ultra: 'Ultra' };
const KEY = '::'; // a model row's key is "program::model id"
const keyOf = (program, id) => `${program}${KEY}${id}`;
let mounted = null;

export const closeModelPicker = () => mounted?.close();

/** The maker of a program's models: the group title and the logo in the picker and on the chat bar's button. */
const MAKER = { claude: ['Anthropic', 'modelclaude'], codex: ['OpenAI', 'modelopenai'], antigravity: ['Google', 'modelgemini'] };
export const modelLogo = (program, size) => brandLogo(MAKER[program]?.[1] || program, size) || svg('cpu', size);

/**
 * THE model picker: the HeroUI Model Selector (core/model-selector.js) on the chat bar's model button, as in the HeroUI default example
 * (maintainer, 2026-12-02): the newest models of every signed-in program under their maker's name, older ones folded, the effort slider
 * below. Every other "choose a model" (command palette) clicks this button. `current()` gives the Orbi ({ id, harness, model, effort });
 * it only picks, the caller saves: onChoose(program, modelId, efforts), onEffort(effort).
 */
export function mountModelPicker(trigger, { current, onChoose, onEffort }) {
  // Fixed order (maintainer): Claude, GPT, Google, Cursor. Cursor shows only "Auto"; all its other models are folded.
  const order = ['claude', 'codex', 'antigravity', 'cursor'];
  let connected = [...storedPrograms], note = null, token = 0;
  const groupName = program => MAKER[program]?.[0] || PROGRAM[program] || program;
  const foldName = program => `${groupName(program)} · ${program === 'cursor' ? t('Weitere Modelle', 'More models') : t('Ältere Modelle', 'Older models')}`;
  const rank = id => (order.includes(id) ? order.indexOf(id) : order.length);
  const programsOf = bot => [...new Set([bot.harness, ...connected])].filter(id => PROGRAM[id] || id === bot.harness).sort((a, b) => rank(a) - rank(b));
  function modelsOf(bot) {
    const chosen = chosenKey(bot);
    return programsOf(bot).flatMap(program => {
      const all = modelCache.get(program)?.models || [];
      const { newest, older } = groupModels(all.filter(model => !/^auto$/i.test(model.id)));
      const top = program === 'cursor' ? all.filter(model => /^auto$/i.test(model.id)) : newest;
      const rest = program === 'cursor' ? [...newest, ...older] : older;
      const item = (model, folded) => {
        const name = modelName(model), efforts = model.efforts || [];
        return {
          id: keyOf(program, model.id), program, modelId: model.id, rawEfforts: efforts,
          name: program === 'claude' && !/^claude\b/i.test(name) ? `Claude ${name}` : name, shortName: name,
          provider: groupName(program), group: folded ? foldName(program) : groupName(program), icon: modelLogo(program, 16),
          efforts: efforts.map(id => {
            const tone = id === 'ultra' ? 'ultra' : id === 'max' || id === 'xhigh' && efforts.at(-1) === id ? 'max' : undefined, label = EFFORT[id] || id;
            return { id, label, tone, description: tone && efforts.at(-1) === id ? t(`${label} verbraucht dein Limit am schnellsten.`, `${label} uses your limit fastest.`) : undefined };
          }),
        };
      };
      // The chosen model is always in sight, so a fold can stay closed.
      const inSight = rest.filter(model => keyOf(program, model.id) === chosen);
      return [...top, ...inSight].map(model => item(model, false)).concat(rest.filter(model => !inSight.includes(model)).map(model => item(model, true)));
    });
  }
  const chosenKey = bot => {
    const hit = (modelCache.get(bot.harness)?.models || []).find(item => item.id === bot.model || item.aliases?.includes(bot.model));
    return hit ? keyOf(bot.harness, hit.id) : null;
  };
  const footer = () => {
    note = document.createElement('p');
    note.className = 'model-selector__note cm-note';
    note.textContent = t('Weitere Programme: unter Einstellungen → Programme anmelden.', 'More programs: sign in under Settings → Programs.');
    note.hidden = true; // shown once the sign-ins are known (onOpenChange)
    return note;
  };
  const selector = createModelSelector({
    trigger, detail: false, placement: 'top start', footer, foldable: order.map(foldName),
    labels: { effort: t('Denkstufe', 'Thinking level') },
    onChange: (_id, model) => onChoose(model.program, model.modelId, model.rawEfforts),
    onEffortChange: (effort, model) => { const bot = current(); if (selector.isOpen() && bot && model?.modelId === bot.model) onEffort(effort); }, // not the fallback right after a model change
    onOpenChange: open => {
      const pop = note?.closest('.popover');
      if (!open) { pop?.removeAttribute('id'); return; }
      if (pop) pop.id = 'chatModelMenu'; // one id for the open picker (tests, the old menu's name)
      const bot = current(), mine = ++token;
      if (!bot) return;
      const refresh = () => { if (mine === token && selector.isOpen()) sync(); };
      for (const program of programsOf(bot)) loadProgramModels(program, bot, refresh).then(refresh);
      api('harnesses/auth', 'GET', undefined, true).then(result => {
        if (mine !== token) return;
        const ok = (result.harnesses || []).filter(item => item.state === 'ok').map(item => item.id).filter(id => PROGRAM[id]);
        connected = [...new Set([bot.harness, ...ok])].sort((a, b) => order.indexOf(a) - order.indexOf(b));
        if (note) note.hidden = ok.length >= order.length; // some programs are not signed in yet
        persistModels(connected); storedPrograms.splice(0, storedPrograms.length, ...connected);
        for (const program of connected) loadProgramModels(program, bot, refresh).then(refresh);
      }).catch(() => {});
    },
  });
  let shown = '';
  /** Puts the Orbi's models, model and effort into the selector (call it whenever the Orbi or the model lists change). */
  function sync() {
    const bot = current(); if (!bot) return;
    const models = modelsOf(bot), signature = JSON.stringify(models.map(model => [model.id, model.name, model.group, model.rawEfforts]));
    if (signature !== shown) { shown = signature; selector.setModels(models); }
    selector.setValue(chosenKey(bot));
    selector.setEffort(bot.effort || null);
  }
  mounted = { ...selector, sync };
  return mounted;
}
