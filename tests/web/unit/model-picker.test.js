import { afterEach, describe, expect, it, vi } from 'vitest';

// core/model-picker.js reads its model cache from localStorage when it loads. So every test fills localStorage first and
// imports a fresh copy of the module. `fetch` is a stub that records the calls.
const STORE = 'orbit.modelle.v1';
const reply = body => Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve(body) });
let fetchCalls;
let copy = 0;
// The browser keeps one copy of a module per address, so a query makes a fresh one (vi.resetModules does not reach native imports).
const PICKER = new URL('../../../crates/server/assets/core/model-picker.js', import.meta.url).href;
const fresh = () => import(/* @vite-ignore */ `${PICKER}?copy=${++copy}`);

// Test files share one localStorage while they run side by side: only this file's own keys are touched, never `clear()`.
const forget = () => { localStorage.removeItem(STORE); for (const key of Object.keys(localStorage)) if (key.startsWith('orbit.stufe.')) localStorage.removeItem(key); };

async function load(stored) {
  forget();
  if (stored) localStorage.setItem(STORE, JSON.stringify(stored));
  return fresh();
}
const stubFetch = answer => {
  fetchCalls = [];
  vi.stubGlobal('fetch', vi.fn((url, init) => { fetchCalls.push(String(url)); return answer(String(url), init); }));
};

afterEach(() => { vi.unstubAllGlobals(); forget(); });

describe('modelLabel', () => {
  it('shows what the server runs without a stored model, and a choice as soon as it is stored', async () => {
    const { modelLabel } = await load();
    const models = [{ id: 'claude-opus-5-6[1m]', label: 'Opus 5.6 1M' }, { id: 'claude-sonnet-5-6', label: 'Sonnet 5.6' }];
    expect(modelLabel({ harness: 'claude', model: null, engine: { model: 'claude-opus-5-6[1m]', effort: 'medium' } }, models)).toContain('Opus 5.6');
    expect(modelLabel({ harness: 'claude', model: 'claude-sonnet-5-6', engine: null }, models)).toBe('Sonnet 5.6');
  });

  it('shows the program when no model is set', async () => {
    const { modelLabel, PROGRAM } = await load();
    expect(modelLabel({ harness: 'claude' }, [])).toBe(PROGRAM.claude);
    expect(modelLabel({ harness: 'unknown-program' }, [])).toBe('unknown-program');
  });

  it('shows Auto for auto in any case', async () => {
    const { modelLabel } = await load();
    expect(modelLabel({ harness: 'cursor', model: 'auto' }, [])).toBe('Auto');
    expect(modelLabel({ harness: 'cursor', model: 'AUTO' }, [])).toBe('Auto');
  });

  it('finds a model by its id or by an alias, else prettifies the raw id', async () => {
    const { modelLabel } = await load();
    const models = [{ id: 'claude-opus-4-8', label: 'Opus 4.8', aliases: ['opus'] }];
    expect(modelLabel({ harness: 'claude', model: 'claude-opus-4-8' }, models)).toBe('Opus 4.8');
    expect(modelLabel({ harness: 'claude', model: 'opus' }, models)).toBe('Opus 4.8');
    expect(modelLabel({ harness: 'claude', model: 'claude-sonnet-4-6' }, models)).toBe('Sonnet 4.6');
    expect(modelLabel({ harness: 'claude', model: 'claude-sonnet-4-6' }, undefined)).toBe('Sonnet 4.6');
  });
});

describe('startEffort', () => {
  it('prefers the remembered level while the model still has it', async () => {
    const { startEffort, saveEffort } = await load();
    saveEffort('claude', 'm1', 'high');
    expect(startEffort('claude', 'm1', ['low', 'medium', 'high'])).toBe('high');
  });

  it('forgets a remembered level the model no longer offers', async () => {
    const { startEffort, saveEffort } = await load();
    saveEffort('claude', 'm1', 'max');
    expect(startEffort('claude', 'm1', ['low', 'medium'])).toBe('medium');
  });

  it('falls back to medium, then the first level, then null', async () => {
    const { startEffort } = await load();
    expect(startEffort('claude', 'm2', ['low', 'medium', 'high'])).toBe('medium');
    expect(startEffort('claude', 'm2', ['low', 'high'])).toBe('low');
    expect(startEffort('claude', 'm2', [])).toBeNull();
  });

  it('remembers per program and model', async () => {
    const { startEffort, saveEffort } = await load();
    saveEffort('claude', 'm1', 'high');
    expect(startEffort('codex', 'm1', ['low', 'medium', 'high'])).toBe('medium');
    expect(startEffort('claude', 'm9', ['low', 'medium', 'high'])).toBe('medium');
  });
});

describe('the models remembered in this browser', () => {
  it('drops "auto" from every program but Cursor when loading', async () => {
    const { modelCache } = await load({ models: {
      claude: { models: [{ id: 'auto' }, { id: 'opus' }], error: false },
      cursor: { models: [{ id: 'auto' }, { id: 'x' }], error: false },
    } });
    expect(modelCache.get('claude').models.map(model => model.id)).toEqual(['opus']);
    expect(modelCache.get('cursor').models.map(model => model.id)).toEqual(['auto', 'x']);
  });

  it('survives broken stored data', async () => {
    forget();
    localStorage.setItem(STORE, '{not json');
    const { modelCache, storedPrograms } = await fresh();
    expect(modelCache.size).toBe(0);
    expect(storedPrograms).toEqual([]);
  });

  it('keeps only known programs in storedPrograms', async () => {
    const { storedPrograms } = await load({ programs: ['claude', 'nonsense', 'codex'] });
    expect(storedPrograms).toEqual(['claude', 'codex']);
  });
});

describe('loadProgramModels', () => {
  const bot = { id: 'b 1', harness: 'claude' };

  it('fetches once for two calls at the same time', async () => {
    const { loadProgramModels } = await load();
    let release;
    stubFetch(() => new Promise(resolve => { release = () => resolve({ ok: true, json: () => Promise.resolve({ models: [{ id: 'opus' }] }) }); }));
    const first = loadProgramModels('claude', bot);
    const second = loadProgramModels('claude', bot);
    await vi.waitFor(() => expect(release).toBeTypeOf('function'));
    release();
    const [one, two] = await Promise.all([first, second]);
    expect(fetchCalls).toHaveLength(1);
    expect(one.models.map(model => model.id)).toEqual(['opus']);
    expect(two.models.map(model => model.id)).toEqual(['opus']);
  });

  it('sends botId only for the Orbi\'s own program', async () => {
    const { loadProgramModels } = await load();
    stubFetch(() => reply({ models: [{ id: 'm' }] }));
    await loadProgramModels('claude', bot);
    await loadProgramModels('codex', bot);
    expect(fetchCalls).toEqual(['/api/harnesses/claude/models?botId=b%201', '/api/harnesses/codex/models']);
  });

  it('filters "auto" out except for Cursor, and remembers the list in localStorage', async () => {
    const { loadProgramModels } = await load();
    stubFetch(url => reply({ models: [{ id: 'auto' }, { id: url.includes('cursor') ? 'c1' : 'o1' }] }));
    const claude = await loadProgramModels('claude', bot);
    const cursor = await loadProgramModels('cursor', { id: 'b', harness: 'claude' });
    expect(claude.models.map(model => model.id)).toEqual(['o1']);
    expect(cursor.models.map(model => model.id)).toEqual(['auto', 'c1']);
    const saved = JSON.parse(localStorage.getItem(STORE));
    expect(saved.models.claude.models.map(model => model.id)).toEqual(['o1']);
    expect(saved.models.cursor.models.map(model => model.id)).toEqual(['auto', 'c1']);
  });

  it('answers at once with the remembered list and calls onChange only when the fresh list differs', async () => {
    const { loadProgramModels } = await load({ models: { claude: { models: [{ id: 'old' }], error: false } } });
    stubFetch(() => reply({ models: [{ id: 'new' }] }));
    const onChange = vi.fn();
    const known = await loadProgramModels('claude', bot, onChange);
    expect(known.models.map(model => model.id)).toEqual(['old']);
    await vi.waitFor(() => expect(onChange).toHaveBeenCalledTimes(1));

    stubFetch(() => reply({ models: [{ id: 'new' }] }));
    const same = vi.fn();
    const now = await loadProgramModels('claude', bot, same);
    expect(now.models.map(model => model.id)).toEqual(['new']);
    await vi.waitFor(() => expect(fetchCalls).toHaveLength(1));
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(same).not.toHaveBeenCalled();
  });

  it('answers { models: [], error: true } when nothing is known and the call fails or is empty', async () => {
    const { loadProgramModels } = await load();
    stubFetch(() => Promise.reject(new Error('offline')));
    expect(await loadProgramModels('claude', bot)).toEqual({ models: [], error: true });
    stubFetch(() => reply({ models: [], error: false }));
    expect(await loadProgramModels('codex', bot)).toEqual({ models: [], error: true });
    stubFetch(() => reply({ error: 'not signed in' }));
    expect(await loadProgramModels('antigravity', bot)).toEqual({ models: [], error: true });
    expect(localStorage.getItem(STORE)).toBeNull();
  });

  it('keeps the remembered list when the fresh call fails', async () => {
    const { loadProgramModels } = await load({ models: { claude: { models: [{ id: 'old' }], error: false } } });
    stubFetch(() => Promise.reject(new Error('offline')));
    const result = await loadProgramModels('claude', bot);
    expect(result.models.map(model => model.id)).toEqual(['old']);
  });
});
