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
    document.querySelector('.update-pill .up-x').click();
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
});
