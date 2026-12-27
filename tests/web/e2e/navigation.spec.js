import { expect, test } from '@playwright/test';

// Navigation checks in Chromium and WebKit.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

test.beforeEach(async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

test('"+ Neu" lists its items; the icon buttons have a title', async ({ page }) => {
  const plus = page.locator('#sbNew');
  await expect(plus).toHaveAttribute('title', /Orbi, Gruppe, Routine oder Skill/);
  await plus.click();
  await expect(page.locator('#sbNewMenu .menu-item')).toHaveText(['Neuer Orbi', 'Neue Gruppe', 'Neue Routine', 'Neuer Skill', 'Neue Kategorie']);
  await page.locator('#sbNewMenu [data-key="skill"]').click();
  await expect(page.locator('#skillEditor')).toBeVisible();
});

test('the profile menu opens the settings, in the 0.3.0 order without folding, with a Plugins button', async ({ page }) => {
  await expect(page.locator('#sbNav')).toHaveCount(0);
  await expect(page.locator('#sbProfile')).toHaveAttribute('aria-haspopup', 'menu');
  await page.locator('#sbProfile').click();
  await page.locator('#sbProfileMenu [data-key="profile"]').click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Profil');
  await expect(page.locator('[data-instructions]')).toBeEnabled();
  await expect(page.locator('.st-nav .group-title')).toHaveText(['OrbitBot', 'Verbindungen und Nutzung', 'System und Zugriff']);
  await expect(page.locator('.st-nav details, .st-nav summary')).toHaveCount(0);
  await expect(page.locator('.st-nav .st-nav-group button')).toHaveText(['Allgemein', 'Darstellung', 'Wissen', 'Skills', 'Programme', 'Plugins', 'Nutzung', /Diktieren/, 'Freigaben', 'Tresor']);
  for (const heading of ['Programme', 'Plugins', 'Nutzung', 'Darstellung', 'Allgemein', 'Wissen']) {
    await page.locator('.st-nav').getByRole('button', { name: heading, exact: true }).click();
    await expect(page.locator('#settingsContent h1')).toHaveText(heading);
  }
  // Skills is its own settings page (no sidebar button): Wissen has no Skills row and the page no back link.
  await expect(page.locator('#settingsContent [data-anchor="skills"], [data-action="open-skills"]')).toHaveCount(0);
  await page.locator('.st-nav').getByRole('button', { name: 'Skills', exact: true }).click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Skills');
  await expect(page.locator('#settingsContent [data-action="knowledge"], #settingsContent .st-link')).toHaveCount(0);
  await expect(page.locator('.st-nav [aria-current="page"]')).toHaveText('Skills');
  await page.locator('[data-close-settings]').click();
  await expect(page.locator('#sbRoutines')).toHaveCount(0);
  await expect(page.locator('#sbPlugins')).toHaveAttribute('aria-label', 'Plugins verbinden');
  await page.locator('#sbNew').click();
  const newMenu = page.locator('#sbNewMenu');
  await expect(newMenu).toBeVisible();
  await expect(newMenu.locator('[role="menuitem"][data-focus-visible="true"]')).toHaveCount(0);
  await page.keyboard.press('ArrowDown');
  await expect(newMenu.locator('[role="menuitem"][data-focus-visible="true"]')).toHaveCount(1);
});

test('settings → Skills: add, edit and delete a skill (with confirmation)', async ({ page, request }) => {
  for (const skill of await (await request.get('/api/skills')).json()) if (skill.name.startsWith('e2e-')) await request.delete(`/api/skills/${skill.name}`);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'skills' }, cancelable: true })));
  await expect(page.locator('#settingsContent h1')).toHaveText('Skills');
  await page.locator('[data-action="skill-add"]').first().click();
  await page.locator('#skillName').fill('E2E Blumen gießen');
  await page.locator('#skillDescription').fill('Gießt alle Blumen.');
  await page.locator('#skillBody').fill('1. Wasser holen.');
  await page.locator('#skillSave').click();
  const row = page.locator('#settingsContent [data-skill="e2e-blumen-giessen"]');
  await expect(row).toContainText('Gießt alle Blumen.');
  await row.click();
  await page.locator('#skillDescription').fill('Gießt alle Pflanzen.');
  await page.locator('#skillSave').click();
  await expect(row).toContainText('Gießt alle Pflanzen.');
  await row.click();
  await page.locator('#skillDelete').click();
  await page.locator('.modal.open button.danger', { hasText: 'Löschen' }).last().click();
  await expect(page.locator('#settingsContent [data-skill="e2e-blumen-giessen"]')).toHaveCount(0);
});

test('search matches visible names, filters platform-only pages and deduplicates the vault', async ({ page }) => {
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Routinen');
  await expect(page.locator('.search-hit', { hasText: 'Alle Routinen' })).toHaveCount(1);
  for (const [query, title] of [['Neuer Skill','Neuer Skill'], ['Brain','Brain'], ['Dateien','Dateien'], ['Bibliothek','Dateien']]) {
    await page.locator('#globalSearchInput').fill(query);
    await expect(page.locator('.search-hit', { hasText: title }).first()).toBeVisible();
  }
  await page.locator('#globalSearchInput').fill('Tresor');
  await expect(page.locator('.search-hit', { hasText: 'Tresor' })).toHaveCount(1);
  await page.locator('#globalSearchInput').fill('Mac-Freigaben');
  await expect(page.locator('.search-hit', { hasText: 'Mac-Freigaben' })).toHaveCount(0);
  await page.locator('#globalSearchInput').fill('Skills');
  await page.locator('.search-hit', { hasText: 'Skills' }).first().click();
  await expect(page.locator('#settingsContent h1')).toHaveText('Skills');
});

test('search "Modell" offers "Modell wählen" and opens the model picker', async ({ page }) => {
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Modell');
  const hit = page.locator('.search-hit', { hasText: 'Modell wählen' });
  await expect(hit).toBeVisible();
  await expect(page.locator('.search-hit', { hasText: 'Standardmodell' })).toHaveCount(0);
  await hit.click();
  await expect(page.locator('#chatModel')).toHaveAttribute('aria-expanded', 'true', { timeout: 10000 });
});

// Screenshots for the design review (run with SHOTS=1).
for (const theme of ['dunkel', 'hell']) {
  test(`screenshots ${theme}`, async ({ page, request, browserName }) => {
    test.skip(!process.env.SHOTS || browserName !== 'chromium');
    await request.put('/api/settings', { data: { theme: theme === 'hell' ? 'light' : 'dark' } });
    await page.goto('/');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    const out = name => ({ path: `test-results/screens/${name}-${theme}.png` });
    await page.waitForTimeout(600);
    await page.screenshot(out('seitenleiste'));
    await page.locator('#sbNew').click();
    await page.waitForTimeout(400);
    await page.screenshot(out('neu-menue'));
    await page.keyboard.press('Escape');
    await page.locator('#sbProfile').click();
    await page.waitForTimeout(400);
    await page.screenshot(out('profil-menue'));
    await page.keyboard.press('Escape');
    await page.locator('#toggleSide').click();
    await page.waitForTimeout(800);
    await page.screenshot(out('seitenleiste-eingeklappt'));
    await request.put('/api/settings', { data: { theme: 'dark' } });
  });
}

test('sidebar chats are buttons (not listitems) whose name keeps the state and preview', async ({ page, request }) => {
  // The primary Orbi is pinned, not a list row: make sure the list has one Orbi of its own, whatever ran before.
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => !bot.primary)) {
    await request.post('/api/bots', { data: { name: 'Listen-Orbi' } });
    await page.reload();
  }
  const row = page.locator('#sidebar .sb-row').first();
  await expect(row).toBeVisible();
  await expect(page.locator('#sidebar [role="listitem"]')).toHaveCount(0);
  await expect(page.locator('#sidebar button.sb-row').first()).toHaveAttribute('aria-label', /.+/);
  expect(await page.locator('#sidebar').getByRole('button', { name: await row.locator('b').textContent(), exact: false }).count()).toBeGreaterThan(0);
});
