import { expect, test } from '@playwright/test';

// Step 7 W0-SEC (@step7): the new risk reason "Kalender lesen" in Settings → Freigaben, and the API rules
// behind it. Runs against the real orbitbotd with throwaway data. With SHOTS_DIR set it saves screenshots.
const SHOTS = process.env.SHOTS_DIR; // /…/tests/web/gallery/shots/step7

test.describe.configure({ mode: 'serial' });

const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target, anchor: null }, cancelable: true })), name);

async function dropCalendarRules(request) {
  for (const rule of await (await request.get('/api/approval-rules')).json()) {
    if (rule.reason === 'kalender') await request.delete(`/api/approval-rules/${rule.id}`);
  }
}

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await dropCalendarRules(request);
});

test('@step7 a calendar rule: "ask first" is allowed, "always allow" is allowed, money never is', async ({ request }) => {
  const ask = await request.post('/api/approval-rules', { data: { reason: 'kalender', mode: 'ask' } });
  expect(ask.status()).toBe(201);
  const allow = await request.post('/api/approval-rules', { data: { reason: 'kalender', mode: 'allow' } });
  expect(allow.status()).toBe(201); // Kalender lesen may be always allowed (D26)
  const money = await request.post('/api/approval-rules', { data: { reason: 'geld', mode: 'allow' } });
  expect(money.status()).toBe(400);
  expect((await money.json()).code).toBe('allow_rule_not_possible');
  await dropCalendarRules(request);
});

for (const theme of ['light', 'dark']) {
  test(`@step7 Settings → Freigaben names the calendar reason (${theme})`, async ({ page, request }) => {
    const before = (await (await request.get('/api/settings')).json()).theme;
    await request.put('/api/settings', { data: { theme } });
    try {
      await request.post('/api/approval-rules', { data: { reason: 'kalender', mode: 'ask' } });
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.emulateMedia({ colorScheme: theme });
      await page.goto('/');
      await expect(page.locator('#connection')).toHaveText(/Live/);
      await settings(page, 'security');
      await expect(page.locator('#settingsContent').locator('.st-row', { hasText: 'Kalender lesen' })).toBeVisible();
      // A sign-in notice from the throwaway Claude may cover the page: close it, then let the screen settle.
      const notice = page.locator('#settingsContent').getByRole('button', { name: 'Schließen', exact: true });
      if (await notice.count()) await notice.first().click({ timeout: 3000 });
      await page.waitForTimeout(700);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/${theme}/settings-freigaben-kalender.png` });
      expect(errors).toEqual([]);
    } finally {
      await dropCalendarRules(request);
      await request.put('/api/settings', { data: { theme: before || 'dark' } });
    }
  });
}
