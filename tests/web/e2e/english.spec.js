import { expect, test } from '@playwright/test';
import { chooseOption } from './helpers.js';

// Settings → Language: English switches the whole app, not only the Orbis' replies (maintainer, 2026-12-01).
// German-only words that must not show in the English UI (UI wording, not names or server texts).
const GERMAN = /\b(Einstellungen|Neuer Chat|Abbrechen|Speichern|Schließen|Suchen|Nachricht|Denkstufe|Modell wählen|Darstellung|Allgemein|Programme|Löschen|Fertig|Zurück)\b/;

/** Visible UI text in German. Chat messages are left out: their words come from Orbis and other tests. */
async function visibleGerman(page) {
  const text = await page.evaluate(() => {
    const hidden = [...document.querySelectorAll('.chat-entry, .sb-preview, .sb-item small')];
    hidden.forEach(element => { element.dataset.i18nSkip = element.style.display; element.style.display = 'none'; });
    // biome-ignore lint/performance/useDomNodeTextContent: only the visible text counts here
    const visible = document.body.innerText;
    hidden.forEach(element => { element.style.display = element.dataset.i18nSkip; delete element.dataset.i18nSkip; });
    return visible;
  });
  return text.split('\n').filter(line => GERMAN.test(line));
}

test('English: the language setting switches the whole app and reloads it once', async ({ page, request }) => {
  test.setTimeout(120000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const before = await (await request.get('/api/settings')).json();
  await request.put('/api/settings', { data: { language: 'en', setupDone: true } });
  try {
    await page.goto('/');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en', { timeout: 15000 });
    await page.waitForLoadState('networkidle');
    errors.length = 0; // WebKit reports the requests the one-time language reload cut off
    await expect(page).toHaveTitle(/OrbitBot/);
    await expect(page.locator('#chatModel')).toBeVisible({ timeout: 15000 });
    expect(await visibleGerman(page)).toEqual([]);
    await page.screenshot({ path: test.info().outputPath('chat-en.png') });

    // Every settings page, with the same opener the other tests use.
    const pages = ['general', 'appearance', 'personalization', 'programs', 'providers', 'plugins', 'workspace', 'security', 'vault', 'usage'];
    const leftovers = [];
    for (const name of pages) {
      await page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);
      await page.waitForTimeout(500);
      leftovers.push(...(await visibleGerman(page)).map(line => `${name}: ${line}`));
      if (!['workspace', 'vault'].includes(name)) await page.screenshot({ path: test.info().outputPath(`settings-${name}-en.png`) }); // live screens there keep a screenshot waiting
    }
    expect(leftovers).toEqual([]);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' }, cancelable: true })));
    await expect(page.getByText('Language', { exact: true }).first()).toBeVisible();
    await page.keyboard.press('Escape');

    await page.goto('/');
    await page.locator('#chatModel').click();
    await expect(page.locator('#chatModelMenu')).toBeVisible();
    expect(await visibleGerman(page)).toEqual([]);
    await page.screenshot({ path: test.info().outputPath('models-en.png') });
    expect(errors).toEqual([]);
  } finally {
    // Leave the live stream before restoring the server language. Otherwise a second
    // navigation can race with the browser closing this context.
    await page.goto('about:blank');
    await request.put('/api/settings', { data: { language: 'de', setupDone: !!before.setupDone } });
  }
});

test('German stays the default and switching back reloads in German', async ({ page, request }) => {
  await request.put('/api/settings', { data: { language: 'de' } });
  await page.goto('/');
  await expect(page.locator('html')).toHaveAttribute('lang', 'de');
  await expect(page.locator('#chatModel')).toBeVisible({ timeout: 15000 });
});


test('changing the language from General keeps Settings and the chat location open', async ({ page, request }) => {
  await request.put('/api/settings', { data: { language: 'de', setupDone: true } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const chat = new URL(page.url()).hash;
  await page.evaluate(() => dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' } })));
  try {
    await chooseOption(page, '#settingsLanguage', 'en');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(page.locator('#settingsWindow.open [data-page="general"]')).toHaveAttribute('aria-current', 'page');
    await expect(page.locator('#settingsContent').getByText('Language', { exact: true })).toBeVisible();
    expect(new URL(page.url()).hash).toBe(chat);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await chooseOption(page, '#settingsLanguage', 'de');
    await expect(page.locator('html')).toHaveAttribute('lang', 'de');
    await expect(page.locator('#settingsWindow.open [data-page="general"]')).toHaveAttribute('aria-current', 'page');
    await expect(page.locator('#settingsContent').getByText('Sprache', { exact: true })).toBeVisible();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    expect(new URL(page.url()).hash).toBe(chat);
  } finally {
    await page.goto('about:blank');
    await request.put('/api/settings', { data: { language: 'de' } });
  }
});

test('English: fixed German lines of the server show in English, an Orbi’s own words stay', async ({ page, request }) => {
  const json = body => ({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
  await request.put('/api/settings', { data: { language: 'en', setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  const bot = bots[0];
  const at = Date.now();
  const list = [
    { id: 9101, botId: bot.id, role: 'bot', text: 'Gestoppt. 2 wartende Nachrichten verworfen.', at },
    { id: 9102, botId: bot.id, role: 'bot', text: 'Pausiert. Die Aufgabennotiz bleibt erhalten.', at: at + 1 },
    { id: 9103, botId: bot.id, role: 'bot', text: 'Ich habe das Limit von 30 Minuten für eine Aufgabe erreicht und aufgehört.', at: at + 2 },
    { id: 9104, botId: bot.id, role: 'bot', text: 'Gestoppt. Ich mache gleich weiter.', at: at + 3 },
  ];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.fulfill(json(list)));
  await page.route(url => url.pathname === '/api/state', async route => {
    const state = await (await route.fetch()).json();
    state.bots = state.bots.map(item => (item.id === bot.id ? { ...item, working: true, status: 'Öffnet die Datei Bericht.pdf' } : item));
    await route.fulfill(json(state));
  });
  try {
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('html')).toHaveAttribute('lang', 'en', { timeout: 15000 });
    const chat = page.locator('#chatColumn');
    await expect(chat).toContainText('Stopped. 2 waiting messages dropped.');
    await expect(chat).toContainText('Paused. The task note is kept.');
    await expect(chat).toContainText('I reached the limit of 30 minutes for a task and stopped.');
    await expect(chat).toContainText('Gestoppt. Ich mache gleich weiter.'); // an Orbi’s own words stay
    await expect(chat.locator('.chat-live-text')).toContainText('Opening the file Bericht.pdf');
    expect(await chat.textContent()).not.toMatch(/wartende|Aufgabennotiz|Öffnet die Datei/);
  } finally {
    await request.put('/api/settings', { data: { language: 'de' } });
  }
});
