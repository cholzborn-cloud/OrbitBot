import { join } from 'node:path';
import { expect } from '@playwright/test';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from './remote.js';

// Runs a shell script AS an Orbi: an Orbi's token exists only during a run, so the fake `claude`
// (tests/web/fixtures/bin/claude) executes the script a test leaves at $HOME/brain-run.sh with ORBITBOT_URL and
// ORBITBOT_TOKEN set and keeps its output in $HOME/brain-run.out.
//   - Local run (default): the throwaway HOME of playwright.config.js (E2E_HOME).
//   - Test instance: with ORBITBOT_TEST_URL and STEP7_SSH set, helpers/remote.js writes the script over ssh into its
//     HOME (E2E_HOME = STEP7_HOME) and reads the output back the same way.

const home = () => process.env.E2E_HOME; // on the test instance: its HOME (the live config sets it from STEP7_HOME)

function putScript(script) {
  mkdirSync(join(home(), '.claude'), { recursive: true });
  writeFileSync(join(home(), '.claude', '.credentials.json'), '{}'); // the fake claude is signed in only for this run
  writeFileSync(join(home(), 'brain-run.out'), '');
  writeFileSync(join(home(), 'brain-run.sh'), script);
}
/** A run still going (an earlier test's turn, a check-in) would take the script and delete it before the run this test starts: wait until the Orbi is quiet. */
const quiet = (request, botId) => expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === botId).working).toBeFalsy()).toPass({ timeout: 30000 });
const readOut = () => readFileSync(join(home(), 'brain-run.out'), 'utf8');
function signOut() {
  rmSync(join(home(), '.claude', '.credentials.json'), { force: true }); // other specs expect Claude signed out
}

/** One run of the primary Orbi: the script runs with ORBITBOT_URL and ORBITBOT_TOKEN, its output comes back. */
/** `done` is the text that ends the wait; a script that pauses its own Orbi is cut short before `echo END`, so it waits for the answer line. */
export async function runAsOrbi(request, script, done = 'END') {
  const [bot] = await (await request.get('/api/bots')).json();
  await quiet(request, bot.id);
  putScript(script);
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'brain-test' } });
  await expect(async () => expect(readOut()).toContain(done)).toPass({ timeout: 30000 });
  await expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working).toBeFalsy()).toPass({ timeout: 20000 });
  const out = readOut();
  signOut();
  return out;
}

/** The approval mode of the Orbi `runAsOrbi` uses. Other specs may have given it its own, so the setting is not enough. */
export async function mainOrbiMode(request, approvalMode) {
  const [bot] = await (await request.get('/api/bots')).json();
  expect((await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode } })).ok()).toBeTruthy();
}

/** One run of the primary Orbi inside a group: the user names it there, the script runs in that group turn. */
export async function runInGroup(request, groupId, script) {
  const [bot] = await (await request.get('/api/bots')).json();
  await quiet(request, bot.id);
  putScript(script);
  await request.post(`/api/groups/${groupId}/messages`, { data: { text: `@${bot.name} brain-test` } });
  await expect(async () => expect(readOut()).toContain('END')).toPass({ timeout: 30000 });
  await expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working).toBeFalsy()).toPass({ timeout: 20000 });
  const out = readOut();
  signOut();
  return out;
}

/**
 * One routine run as the Orbi: the script runs with the Orbi's token while the server believes routine `routineId` started it.
 * `trigger` 'schedule' (default) is recorded as a clock run (test mode only, `?testTrigger=schedule`), the only kind that may use a
 * purchase grant (ADR 30). 'manual' is "Jetzt ausführen" by hand: a grant does not apply.
 */
export async function runAsRoutine(request, routineId, script, { trigger = 'schedule' } = {}) {
  const [bot] = await (await request.get('/api/bots')).json();
  await quiet(request, bot.id);
  putScript(script);
  expect((await request.post(`/api/routines/${routineId}/run${trigger === 'schedule' ? '?testTrigger=schedule' : ''}`)).status()).toBe(200);
  await expect(async () => expect(readOut()).toContain('END')).toPass({ timeout: 30000 });
  await expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working).toBeFalsy()).toPass({ timeout: 20000 });
  const out = readOut();
  signOut();
  return out;
}

/** The curl line of a script that calls one Orbi route (`show`, `brain/search` …); its answer ends in ` HTTP=<status>`. */
export const orbiCall = (route, body) => {
  const call = curl(route, body);
  // A place without a photo goes back to the Orbi once; the same call again shows the card as it is.
  return route === 'show' && !body.replace && JSON.stringify(body).includes('"places"') ? `out=$(${call}); case "$out" in *card_without_photo*) ${call};; *) printf '%s\\n' "$out";; esac` : call;
};
const curl = (route, body) => `/usr/bin/curl -s -w ' HTTP=%{http_code}\\n' -X POST -H "Authorization: Bearer $ORBITBOT_TOKEN" -H 'Content-Type: application/json' -d '${JSON.stringify(body).replaceAll("'", "'\\''")}' "$ORBITBOT_URL/api/orbi/${route}"`;
/** The same call as today's `botctl` sends it: with its features, so the server counts the text for the request (the say gate). */
export const botctlCall = (route, body) => curl(route, body).replace("-H 'Content-Type", "-H 'X-Botctl-Features: final,step7' -H 'Content-Type");
/**
 * Says that the Orbi has opened the pages of the products of `card`, as `botctl product` does: without that the server refuses
 * a products card. These pages told nothing (there is no real browser in the tests), so the card stays as it is written.
 */
export const readPages = card => orbiCall('products', { pages: (card.type === 'products' ? card.items : []).filter(item => item.url).map(item => ({ asked: item.url })) });
