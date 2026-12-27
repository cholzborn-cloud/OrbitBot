// Settings → Wissen: every Orbi's memory opens in a window over the settings, and one button summarizes all Orbis.
// The summary runs on the server in the background (GET/POST /api/memory/summary are mocked here; the real run is
// crates/server/tests/memory_summary.rs). The end of a run reaches the page as an event or, as here, after a resync.
import { expect, test } from '@playwright/test';

test.beforeEach(async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#sbProfile').click();
  await page.locator('#sbProfileMenu [data-key="profile"]').click();
  await page.locator('.st-nav').getByRole('button', { name: 'Wissen', exact: true }).click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Wissen');
});

test('an Orbi memory opens in a window inside the settings', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  await page.route(`**/api/bots/${bot.id}/memory`, route => route.fulfill({ json: { text: '# Rules\n- Antwortet immer kurz', user: '- Isst vegetarisch' } }));
  await page.locator(`#settingsWindow [data-memory-bot="${bot.id}"]`).click();
  const dialog = page.getByRole('dialog', { name: `Gedächtnis von ${bot.name}` });
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('.st-know b')).toHaveText(['Antwortet immer kurz', 'Über dich']); // a few lines first
  await expect(dialog.locator('.st-details')).not.toHaveAttribute('open', ''); // the single memories wait folded
  await dialog.locator('.st-details > summary').click();
  await expect(dialog.locator('.oo-entry b')).toHaveText(['Antwortet immer kurz', 'Isst vegetarisch']);
  await expect(dialog.getByText('Über dich (wissen alle Orbis)')).toBeVisible();
  await expect(page.locator('#settingsWindow')).toBeVisible();
  await dialog.getByRole('button', { name: 'Fertig' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('#settingsWindow')).toBeVisible();
});

const LAST = { text: '## Über dich\n- Isst vegetarisch\n- Arbeitet an der Steuererklärung\n\n## Vorlieben und Regeln\n- Antworten kurz halten\n- Termine immer mit Uhrzeit\n\n## Projekte und Arbeit\n- **Steuer 2026:** Belege liegen im Ordner *Steuer*\n- Mira führt die Einkaufsliste', model: 'claude-sonnet-5-5', harness: 'claude', at: Date.UTC(2026, 11, 16, 13, 5) };
const IDLE = { running: false, startedAt: null, error: null, last: null };

/**
 * Mocks the two summary routes; `server.state` is what GET answers, `server.posts` counts the starts. `server.startedAt` is
 * the start the next POST reports: by default 90 s before LAST was made, so LAST is that run's result.
 */
async function mockSummary(page, state = IDLE) {
  const server = { state, posts: 0, post: null, startedAt: LAST.at - 90_000 };
  await page.route('**/api/memory/summary', async route => {
    if (route.request().method() === 'GET') return route.fulfill({ json: server.state });
    server.posts++;
    if (server.post) return route.fulfill(server.post);
    await new Promise(resolve => setTimeout(resolve, 200));
    server.state = { ...server.state, running: true, startedAt: server.startedAt, error: null };
    return route.fulfill({ status: 202, json: { running: true, startedAt: server.state.startedAt } });
  });
  return server;
}
const resync = page => page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:resync')));
const INTERRUPTED = 'Die Zusammenfassung wurde unterbrochen. Starte sie neu.';
/** After a restart of the server during the run: nothing runs, the older summary is all there is. */
const RESTARTED = { running: false, startedAt: null, error: null, last: LAST };
const openKnowledge = async page => {
  await page.locator('.st-nav').getByRole('button', { name: 'Allgemein', exact: true }).click();
  await page.locator('.st-nav').getByRole('button', { name: 'Wissen', exact: true }).click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Wissen');
};

test('a summary runs in the background: one start, a notice, the result when it is done, then "Letzte ansehen"', async ({ page }) => {
  const server = await mockSummary(page);
  await openKnowledge(page);
  const row = page.locator('#settingsContent .st-row').filter({ hasText: 'Alle Orbis zusammenfassen' });
  const start = row.locator('[data-action="memory-summary"]');
  await expect(start).toHaveText('Zusammenfassen');
  await expect(row.locator('[data-action="memory-summary-last"]')).toHaveCount(0);
  await start.dblclick();
  const notice = page.getByRole('dialog', { name: 'Zusammenfassung wird erstellt' });
  await expect(notice).toContainText('im Hintergrund weiter');
  await expect(start).toBeDisabled();
  await expect(start).toHaveText('Wird erstellt …');
  await expect(row).toContainText('Du kannst die Seite verlassen');
  expect(server.posts).toBe(1);

  // Done while the notice is open: the notice becomes the result.
  server.state = { running: false, startedAt: null, error: null, last: LAST };
  await resync(page);
  await expect(notice).toHaveCount(0);
  const result = page.getByRole('dialog', { name: 'Das bist du' });
  await expect(result.locator('.st-summary-scroll h2')).toHaveText(['Vorlieben und Regeln', 'Projekte und Arbeit']); // a summary from before "now" keeps its topics
  await expect(result.locator('.st-you')).toContainText('Isst vegetarisch');
  await expect(result.locator('.st-summary-meta')).toHaveText(/^Erstellt am 16\. Dezember 2026 um \d\d:\d\d mit Sonnet 5\.5$/);
  await result.getByRole('button', { name: 'Fertig' }).click();
  await expect(result).toHaveCount(0);

  await expect(start).toHaveText('Neu erstellen');
  await expect(row).toContainText(/Zuletzt erstellt am 16\. Dezember 2026 um \d\d:\d\d\./);
  await row.getByRole('button', { name: 'Letzte ansehen' }).click();
  await expect(result).toContainText('Mira führt die Einkaufsliste');
});

test('a closed notice stays closed: the row follows the run, a failure explains itself and keeps the last summary', async ({ page }) => {
  const server = await mockSummary(page, { ...IDLE, last: LAST });
  await openKnowledge(page);
  const start = page.locator('[data-action="memory-summary"]');
  await expect(start).toHaveText('Neu erstellen');
  await start.click();
  const notice = page.getByRole('dialog', { name: 'Zusammenfassung wird erstellt' });
  await notice.getByRole('button', { name: 'Okay' }).click();
  await expect(notice).toHaveCount(0);
  // The page loads again: the run is still shown as running (read from the server).
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  if (!(await page.locator('#settingsWindow').isVisible())) { await page.locator('#sbProfile').click(); await page.locator('#sbProfileMenu [data-key="profile"]').click(); }
  await openKnowledge(page);
  await expect(start).toBeDisabled();

  server.state = { running: false, startedAt: null, error: { code: 'summary_timeout', error: 'Die Zusammenfassung hat länger als 2 Minuten gedauert. Versuch es gleich noch einmal.', at: Date.now() }, last: LAST };
  await resync(page);
  await expect(page.locator('#toast')).toContainText('zu lange gedauert');
  await expect(page.locator('.modal .dialog')).toHaveCount(0); // the settings window is a dialog too
  await expect(start).toBeEnabled();
  await expect(page.locator('[data-action="memory-summary-last"]')).toBeVisible();

  // One already runs elsewhere: the start answers busy, the row shows the run instead of an error.
  server.post = { status: 409, json: { code: 'summary_busy', error: 'busy' } };
  server.state = { ...server.state, running: true, startedAt: Date.now(), error: null };
  await start.click();
  await expect(start).toBeDisabled();
  await expect(page.getByRole('dialog', { name: 'Zusammenfassung wird erstellt' })).toHaveCount(0);
});

test('a run cut off by a restart of the server is not answered with the older summary: the open notice says it was interrupted', async ({ page }) => {
  const server = await mockSummary(page, { ...IDLE, last: LAST });
  server.startedAt = LAST.at + 60_000; // the new run starts after LAST was made
  await openKnowledge(page);
  const start = page.locator('[data-action="memory-summary"]');
  await start.click();
  const notice = page.getByRole('dialog', { name: 'Zusammenfassung wird erstellt' });
  await expect(notice).toBeVisible();

  server.state = RESTARTED;
  await resync(page);
  await expect(page.locator('#toast')).toHaveText(INTERRUPTED);
  await expect(notice).toHaveCount(0);
  await expect(page.getByRole('dialog', { name: 'Das bist du' })).toHaveCount(0);
  await expect(page.locator('.modal .dialog')).toHaveCount(0); // the settings window is a dialog too
  await expect(start).toBeEnabled();
  await expect(start).toHaveText('Neu erstellen');
});

test('a run cut off by a restart says so with the notice closed too, also when the server reports it (summary_interrupted)', async ({ page }) => {
  const server = await mockSummary(page, { ...IDLE, last: LAST });
  server.startedAt = LAST.at + 60_000;
  await openKnowledge(page);
  const start = page.locator('[data-action="memory-summary"]');
  const notice = page.getByRole('dialog', { name: 'Zusammenfassung wird erstellt' });
  const pill = page.locator('#toast');
  const run = async () => {
    await start.click();
    await notice.getByRole('button', { name: 'Okay' }).click();
    await expect(notice).toHaveCount(0);
    await expect(start).toBeDisabled();
  };
  await run();
  server.state = RESTARTED;
  await resync(page);
  await expect(pill).toHaveText(INTERRUPTED);
  await expect(pill).toHaveClass(/\bon\b/);
  await expect(start).toBeEnabled();

  // The server after the boot: the start it kept became the error of the run.
  await page.evaluate(() => { const shown = document.querySelector('#toast'); shown.textContent = ''; shown.classList.remove('on'); });
  await run();
  server.state = { ...RESTARTED, error: { code: 'summary_interrupted', error: INTERRUPTED, at: Date.now() } };
  await resync(page);
  await expect(pill).toHaveText(INTERRUPTED);
  await expect(pill).toHaveClass(/\bon\b/);
  await expect(page.getByRole('dialog', { name: 'Das bist du' })).toHaveCount(0);
  await expect(start).toBeEnabled();
});

test('a missing model is explained and starts nothing', async ({ page }) => {
  const server = await mockSummary(page);
  server.post = { status: 503, json: { code: 'summary_no_model', error: 'no model' } };
  await openKnowledge(page);
  await page.locator('[data-action="memory-summary"]').click();
  await expect(page.locator('#toast')).toContainText('Claude (Sonnet) oder Codex (Sol)');
  await expect(page.locator('.modal .dialog')).toHaveCount(0); // the settings window is a dialog too
  await expect(page.locator('[data-action="memory-summary"]')).toBeEnabled();
});

// Proof shots for the maintainer, only when SUMMARY_SHOTS names a folder: the row, the notice, the result and a run cut off by
// a restart, light and dark.
for (const theme of ['light', 'dark']) {
  test(`summary screenshots (${theme})`, async ({ page, request }) => {
    test.skip(!process.env.SUMMARY_SHOTS, 'SUMMARY_SHOTS is not set');
    test.setTimeout(90_000);
    const before = (await (await request.get('/api/settings')).json()).theme;
    await request.put('/api/settings', { data: { theme } });
    try {
      await page.emulateMedia({ colorScheme: theme });
      const server = await mockSummary(page, { ...IDLE, last: LAST });
      await page.reload();
      await expect(page.locator('#connection')).toHaveText(/Live/);
      if (!(await page.locator('#settingsWindow').isVisible())) { await page.locator('#sbProfile').click(); await page.locator('#sbProfileMenu [data-key="profile"]').click(); }
      await openKnowledge(page);
      const dir = process.env.SUMMARY_SHOTS;
      await expect(page.locator('[data-action="memory-summary-last"]')).toBeVisible();
      await page.locator('#settingsWindow').screenshot({ path: `${dir}/summary-row-${theme}.png` });
      await page.locator('[data-action="memory-summary"]').click();
      const notice = page.getByRole('dialog', { name: 'Zusammenfassung wird erstellt' });
      await expect(notice).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({ path: `${dir}/summary-running-${theme}.png` });
      server.state = { running: false, startedAt: null, error: null, last: LAST };
      await resync(page);
      const result = page.getByRole('dialog', { name: 'Das bist du' });
      await expect(result).toBeVisible();
      await page.waitForTimeout(400);
      await page.screenshot({ path: `${dir}/summary-result-${theme}.png` });
      await result.getByRole('button', { name: 'Fertig' }).click();
      await expect(result).toHaveCount(0);
      server.startedAt = LAST.at + 60_000;
      await page.locator('[data-action="memory-summary"]').click();
      await expect(notice).toBeVisible();
      server.state = RESTARTED;
      await resync(page);
      await expect(page.locator('#toast')).toHaveText(INTERRUPTED);
      await expect(notice).toHaveCount(0);
      await page.waitForTimeout(400);
      await page.screenshot({ path: `${dir}/summary-interrupted-${theme}.png` });
    } finally {
      await request.put('/api/settings', { data: { theme: before } });
    }
  });
}
