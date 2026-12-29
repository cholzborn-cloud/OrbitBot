import { expect, test } from '@playwright/test';
import { motionDone, openPanel } from './helpers.js';

// A new routine is written in the chat: "Neue Routine" only starts the sentence in the message field. The right panel lists
// the routines of its Orbi and starts a new one; "Alle Routinen" shows those of every Orbi.
test.beforeEach(async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

const firstBot = async request => (await (await request.get('/api/bots')).json())[0];
const fromMenu = async page => {
  await page.locator('#sbNew').click();
  await page.locator('#sbNewMenu [data-key="routine"]').click();
};
/** The text stands in the message field, the cursor is at its end. */
async function composed(page, value) {
  const input = page.locator('#chatInput');
  await expect(input).toHaveValue(value);
  await expect(input).toBeFocused();
  expect(await input.evaluate(el => [el.selectionStart, el.selectionEnd])).toEqual([value.length, value.length]);
}

test('the New menu starts the sentence in the chat and keeps what was typed; the panel has no Mac line', async ({ page }) => {
  const writes = [];
  page.on('request', request => { if (request.method() === 'POST' && /\/(messages|routines|chat)(\?|$)/.test(request.url())) writes.push(request.url()); });
  await fromMenu(page);
  await composed(page, 'Neue Routine: ');
  await page.locator('#chatInput').fill('die Pflanzen gießen');
  await fromMenu(page);
  await composed(page, 'Neue Routine: die Pflanzen gießen');
  await fromMenu(page); // the beginning is not written twice
  await composed(page, 'Neue Routine: die Pflanzen gießen');
  await expect(page.locator('.modal.open')).toHaveCount(0);
  expect(writes).toEqual([]);
  await openPanel(page);
  await expect(page.locator('.right .oo-overview')).toBeVisible();
  await expect(page.locator('#orbisMacRow')).toHaveCount(0);
  await expect(page.locator('.right')).not.toContainText('Dein Mac');
  await motionDone(page);
  await page.locator('#chatInput').fill('');
  await page.locator('#orbRoutines').getByRole('button', { name: 'Neue Routine' }).click();
  await composed(page, 'Neue Routine: ');
  await page.locator('#chatInput').fill('');
});

test('the panel lists the routines of its Orbi, follows a change and opens the one that is clicked', async ({ page, request }) => {
  const bot = await firstBot(request);
  await openPanel(page);
  const panel = page.locator('#orbRoutines');
  await expect(panel.getByRole('button', { name: 'Neue Routine' })).toBeVisible();
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Pflanzen gießen', cron: '0 9 * * *', instruction: 'Erinnere mich an die Pflanzen.' } })).json();
  try {
    await expect(panel.locator('[data-panel-routine]', { hasText: 'Pflanzen gießen' })).toContainText(/(Heute|Morgen) um 9 Uhr/); // no reload
    await request.patch(`/api/routines/${made.id}`, { data: { enabled: false } });
    await expect(panel.locator('[data-panel-routine]', { hasText: 'Pflanzen gießen' })).toContainText('Pausiert');
    await motionDone(page);
    await page.screenshot({ path: test.info().outputPath('panel-routines.png') });
    await panel.locator('[data-panel-routine]', { hasText: 'Pflanzen gießen' }).click();
    await expect(page.locator(`.rt-overview .rt-row.opened[data-routine="${made.id}"]`)).toBeVisible();
  } finally { await request.delete(`/api/routines/${made.id}`); }
  await expect(panel.locator('[data-panel-routine]', { hasText: 'Pflanzen gießen' })).toHaveCount(0); // another file may have left one of its own
});

test('the panel says when a one-time routine was missed, and one routine more than five needs no extra line', async ({ page, request }) => {
  const bot = await firstBot(request), missed = { id: 'r-missed', botId: bot.id, name: 'Verpasst', instruction: 'x', enabled: false, cron: '', onceAt: Date.now() - 864e5, lastRunAt: null, next: [] };
  let count = 1;
  await page.route(`**/api/bots/${bot.id}/routines`, route => route.fulfill({ json: Array.from({ length: count }, (_, at) => ({ ...missed, id: `r-${at}`, lastRunAt: at ? missed.onceAt : null })) }));
  await openPanel(page);
  const rows = page.locator('#orbRoutines [data-panel-routine]'), all = page.locator('#orbRoutines [data-panel-all]');
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText('Abgelaufen');
  await expect(rows.first()).not.toContainText('Erledigt');
  for (const [many, shown, more] of [[6, 6, 0], [7, 5, 1]]) {
    count = many;
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:resync')));
    await expect(rows).toHaveCount(shown);
    await expect(all).toHaveCount(more);
  }
  await expect(all).toContainText('2 weitere');
});

const signedOut = { id: 'claude', state: 'login', canLogin: true, keySet: false };
const isAuth = url => url.pathname === '/api/harnesses/auth';

test('without a signed-in program "Neue Routine" says what to do first and leads there', async ({ page }) => {
  await page.route(isAuth, route => route.fulfill({ json: { cached: true, harnesses: [signedOut, { id: 'codex', state: 'missing', canLogin: false }] } }));
  await openPanel(page);
  await page.locator('#orbRoutines [data-panel-new]').dblclick();
  const dialog = page.getByRole('alertdialog', { name: 'Melde zuerst ein Programm an' });
  await expect(dialog).toHaveCount(1);
  await expect(page.locator('#chatInput')).toHaveValue('');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await fromMenu(page); // the same answer from every place
  await dialog.getByRole('button', { name: 'Zu den Programmen' }).click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Programme');
});

test('"Neue Routine" shows that it waits for the check of the programs', async ({ page }) => {
  let release;
  const free = new Promise(resolve => { release = resolve; });
  await page.route(isAuth, async route => { await free; await route.fulfill({ json: { cached: true, harnesses: [signedOut] } }).catch(() => {}); });
  await openPanel(page);
  const button = page.locator('#orbRoutines [data-panel-new]');
  await button.click();
  await expect(button.locator('.loading-ring')).toBeVisible();
  release();
  await expect(page.getByRole('alertdialog', { name: 'Melde zuerst ein Programm an' })).toHaveCount(1);
  await expect(button.locator('.loading-ring')).toHaveCount(0);
  await expect(button.locator('svg').first()).toBeVisible();
});

test('an old "signed out" gives way to the fresh check, and an unknown state never stands in the way', async ({ page }) => {
  let known = signedOut;
  await page.route(isAuth, route => route.fulfill({ json: { cached: true, harnesses: [route.request().url().includes('known=1') ? known : { ...signedOut, state: 'ok' }] } }));
  await fromMenu(page);
  await composed(page, 'Neue Routine: ');
  await expect(page.locator('.modal.open')).toHaveCount(0);
  await page.locator('#chatInput').fill('');
  known = { ...signedOut, state: 'unknown' };
  await fromMenu(page);
  await composed(page, 'Neue Routine: ');
  await page.locator('#chatInput').fill('');
  await page.route(isAuth, route => route.abort());
  await fromMenu(page);
  await composed(page, 'Neue Routine: ');
  await page.locator('#chatInput').fill('');
});

test('the search and "Alle Routinen" lead to the same message field; a window on top closes', async ({ page }) => {
  await page.locator('#chatInput').fill('');
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Neue Routine');
  await page.locator('.search-hit', { hasText: 'Neue Routine' }).click();
  await composed(page, 'Neue Routine: ');
  await page.locator('#chatInput').fill('Später');
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Alle Routinen');
  await page.locator('.search-hit', { hasText: 'Alle Routinen' }).click();
  await page.locator('.rt-overview [data-new]').click();
  await expect(page.locator('.rt-overview')).toHaveCount(0);
  await composed(page, 'Neue Routine: Später');
  await page.locator('#chatInput').fill('');
});

test('a group stays open, and a panel that lies over the chat closes', async ({ page, request }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'Gruppenorbi', harness: 'claude' } })).json();
  let group;
  try {
    const bot = await firstBot(request);
    group = await (await request.post('/api/groups', { data: { name: 'Rückblickteam', members: [bot.id, other.id] } })).json();
    await page.goto(`/#group=${group.id}`);
    await page.reload(); // the group came after the page loaded
    await expect(page.locator('#chatName')).toHaveText('Rückblickteam');
    await fromMenu(page);
    await composed(page, 'Neue Routine: ');
    await expect(page.locator('#chatName')).toHaveText('Rückblickteam');
    await page.locator('#chatInput').fill('');

    await page.setViewportSize({ width: 820, height: 900 });
    await page.goto(`/#bot=${bot.id}`);
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await openPanel(page);
    await expect(page.locator('body')).toHaveClass(/panel-over/);
    await motionDone(page);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:new', { detail: { kind: 'routine' }, cancelable: true })));
    await expect(page.locator('body')).not.toHaveClass(/panel-over/);
    await composed(page, 'Neue Routine: ');
    await page.locator('#chatInput').fill('');
  } finally {
    if (group) await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});

test('in English the sentence starts with "New routine: "', async ({ page, request }) => {
  await page.goto('about:blank'); // an open app reloads by itself when the language changes
  await request.put('/api/settings', { data: { language: 'en' } });
  try {
    await page.addInitScript(() => localStorage.setItem('orbit.lang', 'en'));
    await page.goto('/');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.locator('#chatInput').fill('');
    await fromMenu(page);
    await composed(page, 'New routine: ');
    await page.locator('#chatInput').fill('');
  } finally { await request.put('/api/settings', { data: { language: 'de' } }); }
});

test('a routine found in the search opens in "Alle Routinen", its card open', async ({ page, request }) => {
  const bot = await firstBot(request);
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Kakteenzeit', instruction: 'Gieße die Kakteen.', cron: '0 8 * * *' } })).json();
  try {
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.keyboard.press('ControlOrMeta+k');
    await page.locator('#globalSearchInput').fill('Kakteenzeit');
    await page.locator('.search-hit', { hasText: 'Kakteenzeit' }).click();
    const row = page.locator(`#rtAll [data-routine="${made.id}"]`);
    await expect(row.locator('.rt-details')).toContainText('Gieße die Kakteen.');
    await expect(row).toBeInViewport();
    // One an Orbi makes while the overview is open comes in by itself, with a short glow.
    const later = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Nachzügler', instruction: 'Sag hallo.', cron: '0 9 * * *' } })).json();
    await expect(page.locator(`#rtAll [data-routine="${later.id}"]`)).toHaveClass(/fresh/);
    await request.delete(`/api/routines/${later.id}`);
    await expect(page.locator(`#rtAll [data-routine="${later.id}"]`)).toHaveCount(0);
  } finally { await request.delete(`/api/routines/${made.id}`); }
});
