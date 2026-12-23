import { expect, test } from '@playwright/test';
import { memoryTest } from './helpers/memory-test.js';

// Orbi editor, group editor, chat and computer dialog in both themes: checks the wording and, with SHOTS_DIR set, takes screenshots.
test.describe.configure({ mode: 'serial' });
const SHOTS = process.env.SHOTS_DIR; // set it (e.g. design/screens) to save the screenshots; plain runs only check
let bots = [], claudeBot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova', 'Romy']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
  bots = await (await request.get('/api/bots')).json();
  claudeBot = bots.find(bot => bot.name === 'Mira2') || await (await request.post('/api/bots', { data: { name: 'Mira2', harness: 'claude' } })).json();
});

const open = async page => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
};

for (const theme of ['dunkel', 'hell']) {
  memoryTest(`editors and chat ${theme}`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme: theme === 'hell' ? 'light' : 'dark' } });
    const shot = async name => { if (!SHOTS) return; await page.waitForTimeout(600); await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` }); };
    await page.route(url => url.pathname === '/api/harnesses/auth', route => route.fulfill({ json: { harnesses: [{ id: 'claude', state: 'out' }, { id: 'codex', state: 'out' }] } }));
    await open(page);

    // Orbi editor: stable height, duplicate name, no name error on "Aussehen", no program signed in
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor')));
    const editor = page.locator('#orbiEditor');
    await expect(editor).toBeVisible();
    await expect(editor.locator('#orbiPrimary')).toHaveAttribute('aria-checked', 'false'); // a main Orbi exists already
    await expect(editor.locator('#orbiPrimary')).toBeVisible();
    const warning = editor.locator('#orbiCoordinatorWarning'), primary = editor.locator('#orbiPrimary');
    await expect(warning).toBeHidden();
    await expect(primary).not.toHaveAttribute('aria-describedby', 'orbiCoordinatorWarning');
    await primary.focus();
    await page.keyboard.press('Space');
    await expect(warning).toBeVisible();
    await expect(warning).toContainText(bots.find(bot => bot.primary).name);
    await expect(primary).toHaveAttribute('aria-describedby', 'orbiCoordinatorWarning');
    await editor.locator('#orbiSave').click();
    await expect(page.getByRole('alertdialog')).toContainText('Koordinator an');
    await page.getByRole('alertdialog').getByRole('button', { name: 'Abbrechen' }).click();
    await primary.press('Space');
    await expect(warning).toBeHidden();
    await expect(editor.locator('#orbiModelPick')).toHaveCount(0);
    await expect(editor.locator('#orbiNoAuth')).toHaveCount(0);
    const height = () => editor.locator('.dialog').evaluate(node => node.offsetHeight);
    const before = await height();
    await editor.locator('#orbiName').fill('nova');
    await expect(editor.locator('#orbiNameError')).toHaveText('nova gibt es schon. Wähle einen anderen Namen.');
    expect(Math.abs((await height()) - before)).toBeLessThan(2);
    await editor.locator('#orbiSave').click();
    await expect(editor).toBeVisible(); // not saved
    await shot('orbi-editor');
    await page.keyboard.press('Escape');
    await expect(editor).toHaveCount(0);

    // group editor
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor')));
    const group = page.locator('#orbisGroupEditor');
    await expect(group).toBeVisible();
    await group.locator('#orbisGroupName').fill('Reise');
    await group.locator('.oo-member').first().click();
    await group.locator('#orbisGroupSave').click();
    await expect(group.locator('#orbisGroupHint')).toHaveClass(/is-error/);
    await shot('gruppe-editor');
    await page.keyboard.press('Escape');
    await expect(group).toHaveCount(0);

    // chat of a signed-out program: one sign-in card, paused line, model chip
    await request.post(`/api/bots/${claudeBot.id}/messages`, { data: { text: 'Hallo' } });
    await page.goto(`/#bot=${claudeBot.id}`);
    await expect(page.locator('.chat-card.hint', { hasText: 'nicht angemeldet' })).toHaveCount(1, { timeout: 20000 });
    await request.post(`/api/bots/${claudeBot.id}/pause`, { data: { paused: true } });
    const resume = page.locator('#chatPaused [data-resume]');
    await expect(resume).toHaveAttribute('aria-label', 'Mira2 ist pausiert. Fortsetzen', { timeout: 10000 });
    await expect(page.getByText('Unterbrochen')).toHaveCount(0);
    await expect(resume).toHaveText('Fortsetzen');
    await expect(page.locator('#chatColumn [data-resume], #chatColumn .chat-live')).toHaveCount(0); // no card, no live line
    await shot('chat-pausiert');
    await request.post(`/api/bots/${claudeBot.id}/pause`, { data: { paused: false } });
    const chip = page.locator('#chatModel');
    await expect(chip).not.toContainText('Claude Code ·'); // only the model's name
    await expect(chip).toHaveAttribute('aria-label', /Claude Code/);
    await expect(chip).not.toContainText('Automatisch'); // every Orbi has a model (maintainer, 2026-12-01)
    await expect(chip).toHaveAttribute('title', 'Modell wählen');
    await shot('modellknopf');
    await chip.click();
    await expect(page.locator('#chatModelMenu')).toBeVisible();
    await shot('modellauswahl');
    await page.keyboard.press('Escape');

    // computer window and panel of an Orbi
    await page.evaluate(id => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: { botId: id } })), claudeBot.id);
    await page.keyboard.press('Escape');
    await page.locator('#pill').click();
    await expect(page.locator('.right .oo-overview')).toBeVisible();
    await expect(page.locator('.right .oo-overview').getByText('Arbeitsrechner', { exact: true })).toHaveCount(1); // its row says it; no heading repeats it
    await shot('rechtes-panel');
    await expect(page.locator('#orbisMacHelp')).toContainText('Öffne OrbitBot auf deinem Mac', { timeout: 10000 });
    await page.locator('#orbNotesOpen').click();
    await expect(page.locator('#orbMemoryNote')).toHaveText('Mira2 hat sich noch nichts gemerkt. Sag zum Beispiel: Merk dir, dass ich vegetarisch esse.');
    await page.locator('#orbNotesBack').click();
    await page.locator('#orbisComputerCard').click();
    const computer = page.locator('#orbisComputer');
    await expect(computer).toBeVisible();
    await expect(computer.locator('#takeoverBtn')).toHaveAttribute('title', 'Du steuerst selbst, Mira2 wartet so lange');
    await expect(computer.locator('.oo-none small')).toContainText('Gerade ist nichts zu sehen. Sobald Mira2 den Rechner benutzt, siehst du hier live zu.', { timeout: 15000 });
    await expect(computer.locator('.oo-none-orbi > i')).toHaveCount(0);
    await shot('computer');
    await page.keyboard.press('Escape');
    await request.put('/api/settings', { data: { theme: 'dark' } });
  });
}
