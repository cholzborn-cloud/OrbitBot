import './orbi-core.js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const answers = {};
let calls;

beforeEach(() => {
  vi.resetModules();
  calls = [];
  for (const key of Object.keys(answers)) delete answers[key];
  window.__TAURI__ = { core: { invoke: async (command, args) => {
    calls.push([command, args]);
    const answer = answers[command];
    if (answer instanceof Error || typeof answer === 'string') throw answer;
    return answer ?? null;
  } } };
});
afterEach(() => { delete window.__TAURI__; document.body.innerHTML = ''; vi.useRealTimers(); });

const load = () => import('../../../crates/server/assets/core/app-update.js');
const names = () => calls.map(([command]) => command);

describe('a newer version of the Mac app', () => {
  it('asks nothing in a browser', async () => {
    delete window.__TAURI__;
    const update = await load();
    update.startAppUpdates();
    expect(update.appUpdates()).toBeNull();
  });

  it('asks an app that does not know the question only once', async () => {
    vi.useFakeTimers();
    answers.app_update_status = new Error('command not found');
    const update = await load();
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(300_000);
    expect(names()).toEqual(['app_update_status']);
    expect(update.appUpdates()).toBeNull();
  });

  it('follows a download every second and rests otherwise', async () => {
    vi.useFakeTimers();
    answers.app_update_status = { state: 'downloading', version: '9.9.9', percent: 45 };
    const update = await load(), seen = vi.fn();
    update.onAppUpdates(seen);
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(3100);
    expect(calls.length).toBe(4);
    expect(seen).toHaveBeenCalledTimes(1); // nothing new, nobody is told
    expect(update.updateLabel()).toContain('45 %');
    answers.app_update_status = { state: 'none' };
    await vi.advanceTimersByTimeAsync(1000);
    calls.length = 0;
    await vi.advanceTimersByTimeAsync(59_000);
    expect(calls).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1500);
    expect(calls).toHaveLength(1);
  });

  it('keeps what it knows while the connection is gone for a moment', async () => {
    vi.useFakeTimers();
    answers.app_update_status = { state: 'ready', version: '9.9.9', notes: [] };
    const update = await load();
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(10);
    answers.app_update_status = 'Nicht erlaubt';
    await vi.advanceTimersByTimeAsync(60_100);
    expect(calls).toHaveLength(2);
    expect(update.appUpdates().state).toBe('ready');
    answers.app_update_status = { state: 'none' };
    await vi.advanceTimersByTimeAsync(60_100);
    expect(update.appUpdates().state).toBe('none');
  });

  it('tells once that the version from before is back', async () => {
    answers.app_update_status = { state: 'none', cameBack: true };
    const update = await load();
    update.startAppUpdates();
    await vi.waitFor(() => expect(document.querySelector('.dialog h2')?.textContent).toBe('Das Update hat nicht geklappt'));
    expect(update.appUpdates()).toEqual({ state: 'none' });
  });

  it('asks before it restarts, shows what is new as plain text, and sends no version', async () => {
    answers.app_update_status = { state: 'ready', version: '9.9.9', notes: [['<img src=x>', 'Text']] };
    const update = await load();
    update.startAppUpdates();
    await vi.waitFor(() => expect(update.appUpdates()?.state).toBe('ready'));
    const no = update.openUpdate();
    expect(document.querySelector('.dialog h2').textContent).toBe('Update bereit');
    expect(document.querySelector('.dialog img')).toBeNull();
    document.querySelector('.up-news').click(); // what is new, page by page
    expect(document.querySelector('.wn h3').textContent).toBe('<img src=x>');
    expect(document.querySelector('.dialog img')).toBeNull();
    document.querySelector('.wn .wn-x').click();
    document.querySelector('.update-card .up-x').click();
    await no;
    expect(names()).not.toContain('app_update_install');
    answers.app_update_install = 'Dein Server lässt sich von hier nicht aktualisieren.';
    const yes = update.openUpdate();
    [...document.querySelectorAll('.modal.open [data-go]')].at(-1).click(); // the first card may still fade out
    await yes;
    expect(calls.find(([command]) => command === 'app_update_install')[1]).toEqual({});
    expect([...document.querySelectorAll('.dialog')].at(-1).textContent).toContain('Dein Server lässt sich von hier nicht aktualisieren.');
  });

  it('says how a look by hand went', async () => {
    answers.app_update_status = { state: 'none' };
    answers.app_update_check = { state: 'none' };
    const update = await load();
    expect(await update.lookForUpdate()).toBe(true);
    answers.app_update_check = 'GitHub ist gerade nicht erreichbar.';
    expect(await update.lookForUpdate()).toBe(false);
    expect(update.isLooking()).toBe(false);
  });

  const title = () => [...document.querySelectorAll('.dialog h2')].at(-1)?.textContent;
  const press = selector => [...document.querySelectorAll(`.modal.open ${selector}`)].at(-1).click();
  const failedDownload = { state: 'error', version: '9.9.9', error: 'Das Laden ist abgebrochen.' };

  it('"Erneut" looks anew and shows the new download, not the old failure', async () => {
    vi.useFakeTimers();
    answers.app_update_status = failedDownload;
    const update = await load();
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(10);
    const done = update.openUpdate();
    expect(title()).toBe('Das Update hat nicht geklappt');
    // As in the app: the check stays open while it downloads, and the status keeps the old failure until the feed answered.
    let finish;
    answers.app_update_check = new Promise(resolve => { finish = resolve; });
    press('[data-retry]');
    await vi.advanceTimersByTimeAsync(2100);
    expect(title()).toBe('Suche …');
    answers.app_update_status = { state: 'downloading', version: '9.9.9', percent: 40 };
    await vi.advanceTimersByTimeAsync(1000);
    expect(title()).toBe('Neue Version wird geladen');
    answers.app_update_status = { state: 'ready', version: '9.9.9', notes: [] };
    finish(answers.app_update_status);
    await vi.advanceTimersByTimeAsync(1000);
    expect(title()).toBe('Update bereit');
    expect(names()).not.toContain('app_update_install');
    press('.up-x');
    await done;
  });

  it('"Erneut" says the new reason, and a look that fails says its own, both in the card', async () => {
    vi.useFakeTimers();
    answers.app_update_status = failedDownload;
    const update = await load();
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(10);
    const done = update.openUpdate();
    answers.app_update_check = 'GitHub ist gerade nicht erreichbar.';
    press('[data-retry]');
    await vi.advanceTimersByTimeAsync(100);
    expect([...document.querySelectorAll('.up-text small')].at(-1).textContent).toBe('GitHub ist gerade nicht erreichbar.');
    expect(document.querySelector('#toast.on')).toBeNull();
    answers.app_update_check = answers.app_update_status = { ...failedDownload, error: 'Die Datei ist beschädigt.' };
    press('[data-retry]');
    await vi.advanceTimersByTimeAsync(100);
    expect([...document.querySelectorAll('.up-text small')].at(-1).textContent).toBe('Die Datei ist beschädigt.');
    press('.up-x');
    await done;
  });

  it('keeps "did not work" while the app loads that version again', async () => {
    vi.useFakeTimers();
    answers.app_update_status = { state: 'none', cameBack: true };
    const update = await load();
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(10);
    expect(title()).toBe('Das Update hat nicht geklappt');
    answers.app_update_status = { state: 'ready', version: '9.9.9', notes: [] };
    await vi.advanceTimersByTimeAsync(61_000);
    expect(update.appUpdates().state).toBe('ready');
    expect(title()).toBe('Das Update hat nicht geklappt');
    press('[data-retry]');
    expect(names()).toContain('app_update_install');
  });

  it('keeps "did not work" while the progress of that download moves', async () => {
    vi.useFakeTimers();
    answers.app_update_status = { state: 'downloading', version: '9.9.9', percent: 5, cameBack: true };
    const update = await load();
    update.startAppUpdates();
    await vi.advanceTimersByTimeAsync(10);
    answers.app_update_status = { state: 'downloading', version: '9.9.9', percent: 20 };
    await vi.advanceTimersByTimeAsync(1100);
    expect(update.appUpdates().percent).toBe(20);
    expect(title()).toBe('Das Update hat nicht geklappt');
  });

  it('a look by hand answers over "did not work"', async () => {
    answers.app_update_status = { state: 'none', cameBack: true };
    const update = await load();
    update.startAppUpdates();
    await vi.waitFor(() => expect(title()).toBe('Das Update hat nicht geklappt'));
    answers.app_update_status = answers.app_update_check = { state: 'ready', version: '9.9.9', notes: [] };
    expect(await update.lookForUpdate(true)).toBe(true);
    expect(title()).toBe('Update bereit');
    press('.up-x');
  });

  it('shows the newer download when the app says the ready version is gone', async () => {
    answers.app_update_status = { state: 'ready', version: '9.9.9', notes: [] };
    const update = await load();
    update.startAppUpdates();
    await vi.waitFor(() => expect(update.appUpdates()?.state).toBe('ready'));
    update.openUpdate();
    answers.app_update_install = 'Das Update ist noch nicht bereit. Versuche es gleich noch einmal.';
    answers.app_update_status = { state: 'downloading', version: '9.9.10', percent: 5 };
    press('[data-go]');
    await vi.waitFor(() => expect(title()).toBe('Neue Version wird geladen'));
    expect(document.querySelector('.modal.open .up-x').hidden).toBe(false);
    press('.up-x');
  });

  it('says who is still at work before it restarts', async () => {
    answers.app_update_status = { state: 'ready', version: '9.9.9', notes: [] };
    const update = await load();
    const { store } = await import('../../../crates/server/assets/core/app.js');
    store.set({ bots: [{ id: 'a', working: true }, { id: 'b', working: true }, { id: 'c', working: true, paused: true }] });
    update.startAppUpdates();
    await vi.waitFor(() => expect(update.appUpdates()?.state).toBe('ready'));
    const done = update.openUpdate();
    expect([...document.querySelectorAll('.up-text small')].at(-1).textContent).toBe('Startet kurz neu');
    press('[data-go]');
    expect(title()).toBe('2 Orbis arbeiten noch');
    expect(document.activeElement.matches('.up-x')).toBe(true);
    document.querySelector('.modal.open [data-force]').dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 2 }));
    expect(names()).not.toContain('app_update_install');
    store.set({ bots: [{ id: 'a', working: true }] });
    expect(title()).toBe('1 Orbi arbeitet noch');
    store.set({ bots: [] });
    expect(title()).toBe('Update bereit');
    expect(names()).not.toContain('app_update_install');
    store.set({ bots: [{ id: 'a', working: true }] });
    press('[data-go]');
    press('[data-force]');
    await vi.waitFor(() => expect(names()).toContain('app_update_install'));
    store.set({ bots: [] });
    press('.up-x');
    await done;
  });
});
