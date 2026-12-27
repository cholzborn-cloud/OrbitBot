// Model picker logic (pure, no DOM): splits a harness's model list into "newest" and "older".
// A model's family is its name without version numbers and variant words ("Claude Opus 5.5 1M Max"
// and "claude-opus-5-thinking" -> "claude opus"); inside one family only the highest version stays
// on top, the rest goes to the folded "older" list. Variants of the top version all stay on top.
import { t } from './i18n.js';

const VARIANT = new Set(['1m', 'max', 'fast', 'thinking', 'none', 'no', 'zdr', 'low', 'medium', 'high', 'xhigh', 'extra', 'current', 'default', 'latest']);

/** The programs (harnesses) in the order the screens show them, and their names. "fake" is the test program. */
export const HARNESS_ORDER = ['claude', 'codex', 'cursor', 'antigravity'];
/** Approval reasons that can never get an "always allow" rule: money, permanent deletion, sending in the user's name,
 *  publishing and account/security settings. The server refuses such rules too (400 `allow_rule_not_possible`). */
export const NEVER_ALLOW = ['geld', 'loeschen', 'nachricht', 'veroeffentlichen', 'system'];
export const canAlwaysAllow = reason => !NEVER_ALLOW.includes(reason);
/** The three approval modes of an Orbi (ADR 33), from the most to the fewest questions. `line` says in one short line what it does. */
export const APPROVAL_MODES = [
  { id: 'ask', icon: 'hand', label: t('Nachfragen', 'Ask'), line: t('Fragt vor jedem riskanten Schritt', 'Asks before every risky step') },
  { id: 'auto', icon: 'shieldCheck', label: 'Auto', line: t('Prüft selbst, fragt selten', 'Checks for itself, rarely asks') },
  { id: 'all', icon: 'lockOpen', label: t('Alles erlauben', 'Allow everything'), line: t('Fragt bei Geld und bleibenden Folgen', 'Asks about money and lasting changes') },
];
/** The mode by its id; a missing or unknown one is "auto", as on the server. */
export const approvalMode = id => APPROVAL_MODES.find(mode => mode.id === id) || APPROVAL_MODES[1];
/** The three modes as menu rows: the chosen one has the check, the setting's default the badge. */
export const approvalModeItems = (current, standard) => [{
  type: 'section', selectionMode: 'single',
  items: APPROVAL_MODES.map(mode => ({
    id: `mode:${mode.id}`, icon: mode.icon, label: mode.label, detail: mode.line,
    selected: mode.id === approvalMode(current).id, badge: mode.id === approvalMode(standard).id ? t('Standard', 'Default') : '',
  })),
}];
export const HARNESS_LABELS = { claude: 'Claude Code', codex: 'Codex', cursor: 'Cursor', antigravity: 'Antigravity', fake: 'Test' };
/** The program's name for people; an unknown id stays as it is. */
export const harnessName = id => HARNESS_LABELS[id] || id;

/** { family, version: number[] } from a label or id. Dates and long numbers are not versions. */
export function parseModel(model) {
  const words = String(model.label || model.id || '').toLowerCase().split(/[\s/_:()[\]-]+/).filter(Boolean);
  const version = [], family = [];
  for (const word of words) {
    if (/^v?\d{1,3}(\.\d{1,3})*$/.test(word)) version.push(...word.replace(/^v/, '').split('.').map(Number));
    else if (/^\d{4,}$/.test(word)) continue; // build date such as 20250514
    else if (!VARIANT.has(word)) family.push(word);
  }
  return { family: family.sort().join(' '), version };
}

export function compareVersions(a, b) {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const diff = (a[i] ?? 0) - (b[i] ?? 0);
    if (diff) return diff;
  }
  return 0;
}

/** { newest, older }: newest keeps the API order, older follows the family order, newest first. Nothing is dropped. */
export function groupModels(models) {
  const parsed = (models || []).map((model, index) => ({ model, index, ...parseModel(model) }));
  const best = new Map();
  for (const item of parsed) {
    const top = best.get(item.family);
    if (!top || compareVersions(item.version, top) > 0) best.set(item.family, item.version);
  }
  const isNewest = item => compareVersions(item.version, best.get(item.family)) === 0;
  const newest = parsed.filter(isNewest);
  const rank = family => newest.findIndex(item => item.family === family); // older ones follow their family's order on top
  const older = parsed.filter(item => !isNewest(item))
    .sort((a, b) => rank(a.family) - rank(b.family) || compareVersions(b.version, a.version) || a.index - b.index);
  return { newest: newest.map(item => item.model), older: older.map(item => item.model) };
}

/** Case-insensitive match on label and id. */
export const matchModels = (models, query) => {
  const needle = String(query || '').trim().toLowerCase();
  return needle ? models.filter(model => `${model.label} ${model.id}`.toLowerCase().includes(needle)) : models;
};

/** "claude-opus-5-5-20250514" -> "Opus 5.5": a readable name for an id the list does not know (yet). */
export const niceModel = id => {
  const parts = String(id).replace(/^[a-z0-9.-]+\//i, '').replace(/\[1m\]/i, '').split(/[-_]/).filter(part => part && !/^\d{5,}$/.test(part) && part.toLowerCase() !== 'claude');
  const words = [], numbers = [];
  for (const part of parts) (/^\d+(\.\d+)*$/.test(part) ? numbers : words).push(part);
  const long = words.findIndex(word => /^1m$/i.test(word)); if (long >= 0) words.splice(long, 1);
  const name = words.map(word => word.length <= 3 && /^[a-z]+$/i.test(word) && !/^sol$/i.test(word) ? word.toUpperCase() : word[0].toUpperCase() + word.slice(1)).join(' ');
  return [name, numbers.join('.')].filter(Boolean).join(' ') || String(id);
};

/** The "1M" / "long context" part of a model name: left out, names stay short (maintainer, 2026-12-01). */
export const LONG_CONTEXT = /\s*(?:\((?:1M(?: context)?|long context|langer Kontext)\)|\b1M\b)/i;
const LONG_CONTEXT_ALL = new RegExp(LONG_CONTEXT.source, 'gi');
export const plainModelLabel = label => String(label).replace(LONG_CONTEXT_ALL, '').replace(/\s+/g, ' ').trim();

/** The name of one entry of a model list: no "1M", no raw id, "GPT-6.2 Sol" instead of "GPT-6.2-Sol". */
export const modelName = model => {
  if (/^auto$/i.test(model.id)) return 'Auto';
  const raw = model.label && model.label !== model.id ? plainModelLabel(model.label) : niceModel(model.id).replace(/^GPT (.*?) ?(\d[\d.]*)$/, (_all, words, version) => `GPT-${version} ${words}`.trim());
  return raw.replace(/^GPT-(\d[\d.]*)-/i, 'GPT-$1 ');
};
