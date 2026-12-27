import { expect, test } from '@playwright/test';
import { chooseOption, optionLabels } from './helpers.js';

// Settings pages, the vault and how errors show and recover (codes WJ-*, CUI-*, MAINT-* name the original findings). They run against the real
// orbitbotd with throwaway data; failures of the server are forced with page.route().

test.describe.configure({ mode: 'serial' });

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });
const names = ['Orbi', 'Nova', 'Romy'];
let bots = [];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } }); // a new installation would show the first-run setup
  bots = await (await request.get('/api/bots')).json();
  for (const name of names) {
    if (bots.length >= 3) break;
    if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
    bots = await (await request.get('/api/bots')).json();
  }
});

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}
const settings = (page, name, anchor) => page.evaluate(([target, to]) => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target, anchor: to }, cancelable: true })), [name, anchor || null]);

test('settings: Tresor is its own tab after Freigaben; Freigaben has no approvals and no live screen (MAINT-1..3)', async ({ page }) => {
  const errors = await start(page);
  await settings(page, 'security');
  const nav = page.locator('.st-nav [data-page]');
  const labels = await nav.allTextContents();
  expect(labels.indexOf('Tresor')).toBe(labels.indexOf('Freigaben') + 1);
  const content = page.locator('#settingsContent');
  await expect(content.getByRole('heading', { name: 'Freigaben' })).toBeVisible();
  await expect(content.getByRole('heading', { name: 'Immer nachfragen' })).toBeVisible();
  await expect(content.getByText('Offene Freigaben')).toHaveCount(0);
  await expect(content.getByText('Live-Bildschirm')).toHaveCount(0);
  await expect(content.getByText('Tresor', { exact: true })).toHaveCount(0);
  await page.screenshot({ path: test.info().outputPath('security.png') });
  await settings(page, 'workspace');
  await expect(content.getByText('Computer pro Orbi')).toHaveCount(0); // ADR 15: an unnecessary display
  await expect(content.getByText('Programme anmelden')).toHaveCount(0); // programs live only under Einstellungen → Programme (ADR 15)
  await expect(content.getByRole('heading', { name: 'Diktieren' })).toBeVisible();
  await expect(content.getByRole('button', { name: 'Verwalten' })).toHaveCount(0); // MAINT-7
  expect(errors).toEqual([]);
});

for (const [state, setup] of [
  ['not set', { configured: false }],
  ['set and valid', { configured: true, valid: true }],
  ['invalid', { configured: true, valid: false, error: 'Composio rejected this API key' }],
]) {
  test(`Einstellungen → Plugins: Composio, key ${state} (the Tresor has no Composio card)`, async ({ page }) => {
    await page.route('**/api/setup/composio**', route => route.request().method() === 'GET' ? route.fulfill(json({ keyUrl: 'https://example.com/keys', steps: [], ...setup })) : route.continue());
    await start(page);
    await settings(page, 'vault');
    await expect(page.locator('#settingsContent [data-anchor="vault"]')).toBeVisible();
    await expect(page.locator('#settingsComposio, .pv-composio')).toHaveCount(0);
    await settings(page, 'programs');
    await expect(page.locator('.pv-composio, .pv-service')).toHaveCount(0);
    await settings(page, 'providers', 'composio');
    if (setup.valid === true) {
      await expect(page.locator('.pv-composio-ok')).toContainText('Composio ist eingerichtet');
      await expect(page.locator('.pv-composio-ok [data-composio-remove]')).toBeVisible();
      await expect(page.locator('.pv-composio')).toHaveCount(0);
    } else {
      const card = page.locator('.pv-composio');
      await expect(card.locator('input[type="password"]')).toBeVisible();
      await expect(card.getByRole('button', { name: 'Speichern' })).toBeVisible();
      if (setup.configured) await expect(card.locator('#pvComposioError')).toContainText('abgelehnt');
      else await expect(card.locator('#pvComposioError')).toBeHidden();
    }
    await page.screenshot({ path: test.info().outputPath(`composio-${state.replace(/ /g, '-')}.png`) });
  });
}

test('Tresor: a failed save keeps the typed secret and shows the reason; the retry works (WJ-04)', async ({ page, request }) => {
  const errors = await start(page);
  let fail = true;
  await page.route('**/api/secrets', route => route.request().method() === 'POST' && fail ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await settings(page, 'vault');
  await page.getByRole('button', { name: 'Neuer Eintrag' }).click();
  await page.locator('#vaultName').fill('E2E Mail');
  await page.locator('#vaultFields [data-vf="username"]').fill('e2e');
  await page.locator('#vaultFields [data-vf="password"]').fill('geheim-123');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vaultError')).toBeVisible();
  await expect(page.locator('#vaultFields [data-vf="password"]')).toHaveValue('geheim-123');
  await expect(page.locator('#vaultSave')).toBeEnabled();
  fail = false;
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault.open')).toHaveCount(0);
  await expect(page.locator('#settingsContent')).toContainText('E2E Mail');
  for (const entry of await (await request.get('/api/secrets')).json()) if (entry.name === 'E2E Mail') await request.delete(`/api/secrets/${entry.id}`);
  expect(errors).toEqual([]);
});

test('Tresor: the hint names every kind, a taken name says so, an error goes while typing, Löschen names the entry', async ({ page, request }) => {
  const errors = await start(page);
  const name = 'E2E Doppelt';
  const created = await (await request.post('/api/secrets', { data: { name, kind: 'api_key', values: { value: 'geheim-123' } } })).json();
  await settings(page, 'vault');
  // The intro names all five kinds of the "Was möchtest du speichern?" choice, as short words.
  await expect(page.locator('#settingsContent')).toContainText('Passwörter, Schlüssel, Karten, Notizen und Lieferadressen, die deine Orbis');
  await page.getByRole('button', { name: 'Neuer Eintrag' }).click();
  expect(await optionLabels(page, '#vaultKind')).toHaveLength(5);
  await page.locator('#vaultSave').click(); // no name yet: the reason is at the field
  const nameField = page.locator('#vault [data-fld="label"]');
  await expect(nameField).toHaveClass(/\berror\b/);
  await expect(nameField.locator('small')).toContainText('Bezeichnung');
  await page.locator('#vaultName').fill(name);
  await expect(nameField).not.toHaveClass(/\berror\b/); // the error goes once the field is filled
  await chooseOption(page, '#vaultKind', 'api_key');
  await page.locator('#vaultFields [data-vf="value"]').fill('geheim-456');
  await page.locator('#vaultSave').click();
  await expect(nameField.locator('small')).toHaveText('Dieser Name ist schon vergeben.');
  await expect(page.locator('#vaultName')).toBeFocused();
  await page.locator('#vault [data-close]').first().click();
  await page.locator(`[data-vault-delete="${created.id}"]`).click();
  const confirm = page.getByRole('alertdialog', { name: `„${name}“ löschen?` });
  await expect(confirm).toBeVisible();
  await confirm.getByRole('button', { name: 'Löschen' }).click();
  await expect(page.locator('#settingsContent')).not.toContainText(name);
  expect(errors).toEqual([]);
});

test('settings: a page that cannot load shows the reason and a retry, not "wird geladen" for ever (WJ-10)', async ({ page }) => {
  await start(page);
  let fail = true;
  await page.route('**/api/approval-rules', route => fail ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await settings(page, 'security');
  const content = page.locator('#settingsContent');
  await expect(content.locator('.st-error')).toBeVisible();
  await expect(content.getByText('wird geladen')).toHaveCount(0);
  fail = false;
  await content.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(content.getByRole('heading', { name: 'Immer nachfragen' })).toBeVisible();
});

test('settings: a failing action shows a message and leaks no unhandled rejection (WJ-14)', async ({ page, request }) => {
  const errors = await start(page);
  const rule = await (await request.post('/api/approval-rules', { data: { reason: 'geld', mode: 'ask' } })).json();
  await page.route(`**/api/approval-rules/${rule.id}`, route => route.fulfill(json({ error: 'boom' }, 500)));
  await settings(page, 'security');
  await page.locator(`[data-rule-delete="${rule.id}"]`).click();
  await expect(page.locator('#settingsContent > .st-error')).toBeVisible();
  await page.unroute(`**/api/approval-rules/${rule.id}`);
  await request.delete(`/api/approval-rules/${rule.id}`);
  expect(errors).toEqual([]);
});

test('chat: a failed history load keeps its error and retry button when the store updates (WJ-06)', async ({ page, request }) => {
  let fail = true;
  await page.route(url => /\/api\/bots\/[^/]+\/messages$/.test(url.pathname) && !url.search, route => fail ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await start(page);
  const retry = page.locator('#chatColumn [data-reload-chat]');
  await expect(retry).toBeVisible();
  // Another change arrives (a new Orbi): the store updates and the chat re-renders.
  const extra = await (await request.post('/api/bots', { data: { name: 'Zufall' } })).json();
  await expect(page.locator('#sidebar')).toContainText('Zufall');
  await expect(retry).toBeVisible();
  await expect(page.locator('#chatColumn')).not.toContainText('Womit legen wir los');
  fail = false;
  await retry.click();
  await expect(retry).toHaveCount(0);
  await request.delete(`/api/bots/${extra.id}`);
});

test('live stream: after a reconnect the page reloads its data without a page reload (WJ-02, A2)', async ({ page, request }) => {
  let streams = 0;
  await page.route('**/api/events', route => {
    streams += 1;
    // The first stream is cut right away; whatever happens meanwhile is never delivered.
    return streams === 1 ? route.fulfill({ status: 200, contentType: 'text/event-stream', body: '' }) : route.continue();
  });
  await start(page);
  await page.evaluate(() => { window.__noReload = true; });
  const gap = await (await request.post('/api/bots', { data: { name: 'Luecke' } })).json();
  await expect(page.locator('#sidebar')).toContainText('Luecke', { timeout: 20_000 });
  expect(await page.evaluate(() => window.__noReload)).toBe(true);
  await request.delete(`/api/bots/${gap.id}`);
});

test('chat: "Chat leeren" asks first and Abbrechen keeps everything (CUI-02)', async ({ page }) => {
  await start(page);
  let deletes = 0;
  page.on('request', request => { if (request.method() === 'DELETE' && /\/messages$/.test(request.url())) deletes += 1; });
  await page.locator('#sidebar .sb-row, #sidebar .sb-tile').first().click({ button: 'right' });
  await page.locator('#orbisMenu [data-key="clear"]').click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('leeren?');
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(dialog).toHaveCount(0);
  expect(deletes).toBe(0);
});

test('chat: "Chat leeren" says whether the files of the AI programs go, too', async ({ page }) => {
  for (const [computer, sentence, other] of [
    ['docker', 'was die Programme der Orbis zu diesem Gespräch gespeichert haben, das Arbeitsprotokoll', 'bleibt dort'],
    ['ssh', 'auf dem verbundenen Computer zu diesem Gespräch gespeichert haben, bleibt dort', 'Auch weg: was die Programme der Orbis'],
  ]) {
    await page.route('**/api/state', async route => {
      const response = await route.fetch();
      await route.fulfill({ response, json: { ...await response.json(), computer } });
    });
    await start(page);
    await page.locator('#sidebar .sb-row, #sidebar .sb-tile').first().click({ button: 'right' });
    await page.locator('#orbisMenu [data-key="clear"]').click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText(sentence);
    await expect(dialog).not.toContainText(other);
    await expect(dialog).toContainText('Offene Freigaben und Bestellungen bleiben.');
    await dialog.getByRole('button', { name: 'Abbrechen' }).click();
    await page.unroute('**/api/state');
  }
});

test('group editor: a double click on "Gruppe anlegen" creates one group (WJ-08)', async ({ page, request }) => {
  await start(page);
  const posts = [];
  page.on('request', req => { if (req.method() === 'POST' && new URL(req.url()).pathname === '/api/groups') posts.push(req.url()); });
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor')));
  await page.locator('#orbisGroupName').fill('Doppelklick');
  const members = page.locator('#orbisGroupMembers .oo-member');
  await members.nth(0).click();
  await members.nth(1).click();
  await page.locator('#orbisGroupSave').dblclick();
  await expect(page.locator('#orbisGroupEditor.open')).toHaveCount(0);
  expect(posts).toHaveLength(1);
  for (const group of await (await request.get('/api/groups')).json()) if (group.name === 'Doppelklick') await request.delete(`/api/groups/${group.id}`);
});

test('composer: removing an upload while others still upload keeps the rest (WJ-07)', async ({ page }) => {
  await start(page);
  let uploads = 0;
  await page.route('**/api/bots/*/attachments?**', async route => {
    const number = ++uploads;
    if (number > 1) await new Promise(resolve => setTimeout(resolve, 1500));
    await route.fulfill(json({ id: `att${number}`, name: `datei${number}.txt`, mediaType: 'text/plain', size: 3 }));
  });
  await page.route('**/api/attachments/*', route => route.fulfill(json({ ok: true })));
  await page.locator('#chatFile').setInputFiles(['a.txt', 'b.txt', 'c.txt'].map(name => ({ name, mimeType: 'text/plain', buffer: Buffer.from('abc') })));
  const chips = page.locator('#chatAttachments .chat-attachment'); // HeroUI Chat Attachment
  await expect(chips).toHaveCount(3);
  await page.locator('#chatAttachments [data-remove-file]').first().click();
  await expect(chips).toHaveCount(2);
  await expect(page.locator('#chatAttachments .chat-attachment[data-pending]')).toHaveCount(0, { timeout: 10_000 }); // both finished
  await expect(chips).toHaveCount(2); // none vanished
});

test('Allgemein: one "Proaktiv" switch replaces the check-in schedule (MAINT-13)', async ({ page }) => {
  let put = null;
  await page.route('**/api/checkin', route => {
    if (route.request().method() === 'PUT') { put = route.request().postDataJSON(); return route.fulfill(json({ enabled: true })); }
    return route.fulfill(json({ enabled: false }));
  });
  await start(page);
  await settings(page, 'general');
  const content = page.locator('#settingsContent');
  await expect(content.getByText('Zeitplan')).toHaveCount(0);
  await expect(content.getByText('Check-in', { exact: true })).toHaveCount(0);
  await content.getByRole('switch', { name: 'Proaktiv' }).click();
  await expect.poll(() => put).toEqual({ enabled: true });
});

test('Allgemein: no accent colour row, and a stored custom accent is not applied (MAINT-12)', async ({ page }) => {
  await page.route('**/api/settings', async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const real = await (await route.fetch()).json();
    return route.fulfill(json({ ...real, accent: '#ff0000' }));
  });
  await start(page);
  await settings(page, 'general');
  await expect(page.locator('#settingsContent')).toContainText('Bewegung reduzieren');
  await expect(page.locator('#settingsContent')).not.toContainText('Akzentfarbe');
  expect(await page.evaluate(() => document.documentElement.style.getPropertyValue('--accent'))).toBe('');
});

test('Personalisierung: no Gedächtnis section; the instructions stay locked until they are loaded (MAINT-8/9, WJ-10)', async ({ page }) => {
  await page.route('**/api/instructions', async route => {
    if (route.request().method() === 'GET') await new Promise(resolve => setTimeout(resolve, 1200));
    return route.continue();
  });
  await start(page);
  await settings(page, 'personalization');
  const field = page.locator('textarea[data-instructions]');
  await expect(field).toBeDisabled();
  await expect(field).toBeEnabled({ timeout: 10_000 });
  await expect(page.locator('#settingsContent')).toContainText('an die Standard-Anweisungen aller Orbis angehängt');
  await expect(field).toHaveCSS('resize', 'none');
  await expect(page.locator('#settingsContent h2').filter({ hasText: /^Gedächtnis$/ })).toHaveCount(0);
});

test('an error shows as one alert pill, a success shows nothing (WJ-03)', async ({ page }) => {
  await start(page);
  await page.route(url => /\/api\/bots\/[^/]+\/messages$/.test(url.pathname), route => route.request().method() === 'DELETE' ? route.fulfill(json({ error: 'The Orbi is working' }, 409)) : route.continue());
  await page.locator('#sidebar .sb-row, #sidebar .sb-tile').first().click({ button: 'right' });
  await page.locator('#orbisMenu [data-key="clear"]').click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Leeren' }).click();
  const pill = page.locator('#toast');
  await expect(pill).toHaveAttribute('role', 'alert');
  await expect(pill).toContainText('arbeitet');
  await expect(pill).toHaveClass(/\bon\b/);
});

test('Allgemein: no app icon choice; "Orbis dürfen diesen Mac nutzen" pauses the access', async ({ page }) => {
  await page.addInitScript(() => {
    window.__calls = [];
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      window.__calls.push([command, args]);
      window.__paused ??= true; // a pause stored earlier
      if (command === 'mac_access_paused') return { paused: window.__paused };
      if (command === 'set_mac_access_paused') {
        if (window.__refuse) throw new Error('refused');
        window.__paused = args.paused;
        return { paused: window.__paused };
      }
      if (command === 'app_status') return {};
      if (command === 'permission_status') return { screen: true, input: true, notifications: true, fullDisk: true, automation: window.__automation ?? null };
      return null;
    } } };
  });
  await start(page);
  await settings(page, 'appearance'); // the old page id lands on Allgemein
  await expect(page.locator('#settingsContent h1')).toHaveText('Allgemein');
  await expect(page.locator('.st-icon-choice')).toHaveCount(0);
  const access = page.locator('#settingsContent input[data-toggle="native.macAccess"]');
  await expect(access).not.toBeChecked();
  // The Mac asks before it lets the Orbis in again; refused, the switch stays off.
  await page.evaluate(() => { window.__refuse = true; });
  await access.evaluate(input => input.click());
  await expect(access).not.toBeChecked();
  await page.evaluate(() => { window.__refuse = false; });
  await access.evaluate(input => input.click());
  await expect(access).toBeChecked();
  expect(await page.evaluate(() => window.__calls)).toContainEqual(['set_mac_access_paused', { paused: false }]);
  // Automation: unknown (the app is not running) is not "refused"; only a yes reads as allowed.
  await settings(page, 'workspace');
  const automation = page.locator('#settingsContent .st-row').filter({ hasText: 'Automation' });
  await expect(automation.getByRole('button', { name: 'Systemeinstellungen öffnen' })).toBeVisible();
  await expect(automation).not.toContainText('Nicht erlaubt');
  await page.evaluate(() => { window.__automation = true; window.dispatchEvent(new Event('focus')); });
  await expect(automation).toContainText('Erlaubt');
});

for (const [name, server, shown] of [
  ['a server is shown by its address', { onThisMac: false, address: '203.0.113.10' }, '203.0.113.10'],
  ['a virtual machine is "Auf diesem Mac"', { onThisMac: true }, 'Auf diesem Mac'],
  ['an app that does not name it', undefined, 'Dein Server'],
]) {
  test(`Allgemein in the Mac app: ${name}, never the tunnel`, async ({ page }) => {
    await page.addInitScript(value => {
      window.__TAURI__ = { core: { invoke: async command => command === 'app_status' ? { native: true, server: value } : null } };
    }, server);
    await start(page);
    await settings(page, 'general');
    const row = page.locator('#settingsContent .st-row', { has: page.locator('[data-action="change-server"]') });
    await expect(row.locator('small')).toHaveText(shown);
    await expect(page.locator('#settingsContent')).not.toContainText('127.0.0.1');
  });
}

test('Mac permissions keep their last values during a refresh and change when it completes', async ({ page }) => {
  await page.addInitScript(() => {
    window.permissions = { screen: true, input: true, microphone: true, notifications: false };
    window.__TAURI__ = { core: { invoke: async command => {
      if (command === 'permission_status') {
        if (window.permissionWait) await window.permissionWait;
        return { ...window.permissions };
      }
      return null;
    } } };
  });
  await start(page);
  await settings(page, 'workspace');
  const mic = page.locator('.st-row').filter({ has: page.getByText('Mikrofon', { exact: true }) });
  await expect(mic.getByText('Erlaubt')).toBeVisible();
  await page.evaluate(() => {
    window.permissionWait = new Promise(resolve => { window.completePermissionRead = resolve; });
    window.permissions.microphone = false;
    dispatchEvent(new Event('focus'));
  });
  await settings(page, 'general');
  await settings(page, 'workspace');
  await expect(mic.getByText('Erlaubt')).toBeVisible();
  await expect(mic.getByRole('button', { name: 'Erlauben', exact: true })).toHaveCount(0);
  await page.evaluate(() => window.completePermissionRead());
  await expect(mic.getByRole('button', { name: 'Erlauben', exact: true })).toBeVisible();
  await page.screenshot({ path: test.info().outputPath('mac-permissions.png'), animations: 'disabled' });
});

test('Mac permissions: Full Disk Access is a checked row, an old "not allowed" waits for a fresh read', async ({ page }) => {
  await page.addInitScript(() => {
    // From an earlier visit: allowed stays allowed, the old "not allowed" must not show.
    localStorage.setItem('orbit.mac-permissions', JSON.stringify({ screen: true, input: false, microphone: true, notifications: true, fullDisk: false }));
    window.permissions = { screen: true, input: true, microphone: true, notifications: true, fullDisk: false };
    window.__calls = [];
    window.permissionWait = new Promise(resolve => { window.completePermissionRead = resolve; });
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      window.__calls.push([command, args]);
      if (command === 'permission_status') {
        if (window.permissionWait) await window.permissionWait;
        return { ...window.permissions };
      }
      if (command === 'open_permission_settings') { window.permissions.fullDisk = true; return null; }
      return null;
    } } };
  });
  await start(page);
  await settings(page, 'workspace');
  const row = name => page.locator('.st-row').filter({ has: page.getByText(name, { exact: true }) });
  const disk = row('Festplattenvollzugriff');
  await expect(row('Bildschirmaufnahme').getByText('Erlaubt')).toBeVisible();
  await expect(row('Bedienungshilfen').getByText('Wird geprüft …')).toBeVisible();
  await expect(disk.getByText('Wird geprüft …')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Erlauben', exact: true })).toHaveCount(0);
  await page.evaluate(() => { window.permissionWait = null; window.completePermissionRead(); });
  await expect(row('Bedienungshilfen').getByText('Erlaubt')).toBeVisible();
  await disk.getByRole('button', { name: 'Erlauben', exact: true }).click();
  await expect(disk.getByText('Erlaubt')).toBeVisible();
  const calls = await page.evaluate(() => window.__calls);
  expect(calls).toContainEqual(['open_permission_settings', { kind: 'full-disk' }]);
  expect(calls.some(([command]) => command === 'request_permission')).toBe(false); // no macOS prompt exists for it
  await page.screenshot({ path: test.info().outputPath('mac-permissions-full-disk.png'), animations: 'disabled' });
});

for (const [name, answer] of [['without the Full Disk Access check', {}], ['without a file to check', { fullDisk: null }]]) {
  test(`Mac permissions: a Mac app ${name} keeps the System Settings button`, async ({ page }) => {
    await page.addInitScript(answer => {
      window.__calls = [];
      window.__TAURI__ = { core: { invoke: async (command, args) => {
        window.__calls.push([command, args]);
        return command === 'permission_status' ? { screen: true, input: true, microphone: true, notifications: true, ...answer } : null;
      } } };
    }, answer);
    await start(page);
    await settings(page, 'workspace');
    const disk = page.locator('.st-row').filter({ has: page.getByText('Festplattenvollzugriff', { exact: true }) });
    await expect(disk.getByText('Den aktuellen Status zeigt macOS in den Systemeinstellungen.')).toBeVisible();
    await expect(disk.getByRole('button', { name: 'Erlauben', exact: true })).toHaveCount(0);
    await disk.getByRole('button', { name: 'Systemeinstellungen öffnen' }).click();
    await expect.poll(() => page.evaluate(() => window.__calls)).toContainEqual(['open_permission_settings', { kind: 'full-disk' }]);
  });
}

test('Mac permissions: calendar, contacts, reminders and automation have a way to allow them', async ({ page }) => {
  await page.addInitScript(() => {
    window.__calls = [];
    // Never asked, refused, allowed.
    window.permissions = { screen: true, input: true, microphone: true, notifications: true, fullDisk: true, calendar: null, contacts: false, reminders: true };
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      window.__calls.push([command, args]);
      if (command === 'permission_status') return { ...window.permissions };
      if (command === 'request_permission') return args.kind === 'calendar' ? { granted: null, asked: true } : { granted: false };
      return null;
    } } };
  });
  await start(page);
  await settings(page, 'workspace');
  const row = name => page.locator('.st-row').filter({ has: page.getByText(name, { exact: true }) });
  await expect(row('Erinnerungen').getByText('Erlaubt')).toBeVisible();
  await row('Kalender').getByRole('button', { name: 'Erlauben', exact: true }).click();
  await row('Kontakte').getByRole('button', { name: 'Erlauben', exact: true }).click();
  await row('Automation').getByRole('button', { name: 'Systemeinstellungen öffnen' }).click();
  const opened = () => page.evaluate(() => window.__calls.filter(([command]) => command === 'open_permission_settings').map(([, args]) => args.kind));
  await expect.poll(opened).toEqual(['contacts', 'automation']); // macOS itself asks for the calendar
  await row('Automation').scrollIntoViewIfNeeded();
  await page.screenshot({ path: test.info().outputPath('mac-permissions-personal.png'), animations: 'disabled' });
});

test('a Mac app that does not know the calendar permission shows no row for it', async ({ page }) => {
  await page.addInitScript(() => {
    window.__TAURI__ = { core: { invoke: async command => command === 'permission_status' ? { screen: true, input: true, microphone: true, notifications: true, fullDisk: true } : null } };
  });
  await start(page);
  await settings(page, 'workspace');
  await expect(page.locator('.st-row').filter({ hasText: 'Festplattenvollzugriff' })).toBeVisible();
  await expect(page.locator('.st-row').filter({ hasText: 'Automation' })).toHaveCount(0);
});

test('search: the number shortcuts follow the order of the sidebar (WJ-17)', async ({ page, request }) => {
  const all = await (await request.get('/api/bots')).json();
  const second = all.find(bot => bot.name === 'Nova');
  await request.put('/api/settings', { data: { pins: [`bot:${second.id}`] } }); // pinned chats come first in the sidebar
  try {
    await start(page);
    await page.keyboard.press('Control+k');
    const hit = page.locator('.search-hit, .search-section [role="option"], .search-section button').filter({ hasText: 'Nova' }).first();
    await expect(hit).toContainText(/(Strg |⌘)1/);
  } finally { await request.put('/api/settings', { data: { pins: null } }); }
});

test('Plugins: Composio setup stays on the same page and is never a plugin', async ({ page }) => {
  const errors = await start(page);
  await settings(page, 'plugins'); // the old page id opens Plugins
  const content = page.locator('#settingsContent');
  await expect(content.getByRole('heading', { name: 'Plugins' })).toBeVisible();
  await expect(content.locator('.pv-composio')).toHaveCount(0);
  await content.getByRole('button', { name: 'Composio einrichten' }).click();
  await expect(content.getByRole('heading', { name: 'Plugins' })).toBeVisible();
  await expect(content.locator('.pv-composio .pv-steps > li')).toHaveCount(3);
  await expect(content.getByRole('button', { name: 'Zum Tresor' })).toHaveCount(0);
  // Configured: the list from the server would still be filtered on the client.
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill(json({ configured: true, valid: true })));
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill(json({ composioConfigured: true, categories: ['Nachrichten', 'Entwicklung'], plugins: [
    { slug: 'gmail', name: 'Gmail', description: 'Mail', categories: [] },
    { slug: 'composio', name: 'Composio', description: 'Composio', categories: [] },
  ] })));
  await settings(page, 'general'); // Plugins loads afresh on every visit
  await settings(page, 'plugins');
  await expect(content.getByText('Gmail', { exact: true })).toBeVisible();
  const categories = content.getByRole('radiogroup', { name: 'Kategorie' });
  await expect(categories.getByRole('radio', { name: 'Nachrichten' })).toBeVisible();
  await categories.getByRole('radio', { name: 'Entwicklung' }).click();
  await expect(categories.getByRole('radio', { name: 'Entwicklung' })).toHaveAttribute('aria-checked', 'true');
  await expect(content.getByText('Composio ist noch nicht eingerichtet')).toHaveCount(0);
  await expect(content.locator('.pl-row[data-row="composio"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a plugin category with nothing on the first page goes on to the next one', async ({ page }) => {
  await page.goto('/');
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill(json({ configured: true, valid: true })));
  await page.route(url => url.pathname === '/api/plugins', route => {
    const query = new URL(route.request().url()).searchParams, music = query.get('category') === 'Musik', late = query.get('cursor') === 'two';
    const app = (slug, name) => ({ slug, name, description: name, categories: [] });
    return route.fulfill(json({ composioConfigured: true, categories: ['Musik'], nextCursor: late ? null : 'two', plugins: music ? (late ? [app('spotify', 'Spotify')] : []) : [app('gmail', 'Gmail')] }));
  });
  await settings(page, 'plugins');
  const content = page.locator('.st-content');
  await content.getByRole('radio', { name: 'Musik' }).click();
  await expect(content.getByText('Bisher ist nichts Passendes dabei.')).toBeVisible();
  await expect(content).not.toContainText('gibt es noch keine Plugins');
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/plugins-category.png` });
  await content.getByRole('button', { name: 'Mehr laden' }).click();
  await expect(content.getByText('Spotify', { exact: true }).first()).toBeVisible();
  await expect(content.getByRole('button', { name: 'Mehr laden' })).toHaveCount(0);
});

test('Plugins are for every Orbi: no Orbi picker on the list, no Orbi switches on the detail page', async ({ page }) => {
  const errors = await start(page);
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill(json({ configured: true, valid: true })));
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill(json({ composioConfigured: true, categories: [], plugins: [
    { slug: 'gmail', name: 'Gmail', description: 'Mail', category: 'Nachrichten', connectionStatus: 'connected', accounts: [] },
  ] })));
  await page.route(url => url.pathname === '/api/plugins/gmail', route => route.fulfill(json(
    { slug: 'gmail', name: 'Gmail', description: 'Mail', category: 'Nachrichten', connectionStatus: 'connected', accounts: [] })));
  await page.route(url => url.pathname === '/api/plugins/gmail/actions', route => route.fulfill(json({ actions: [] })));
  let orbisCalls = 0;
  await page.route(url => url.pathname === '/api/plugins/gmail/orbis', route => { orbisCalls += 1; return route.fulfill(json({ error: 'gone' }, 404)); });
  await settings(page, 'plugins');
  const content = page.locator('#settingsContent');
  await expect(content.getByText('Gmail', { exact: true })).toBeVisible();
  await expect(content.getByText('Orbi für neue Verbindungen')).toHaveCount(0);
  await expect(content.locator('#plOrbi, .pl-orbi')).toHaveCount(0);
  await content.locator('[data-open="gmail"]').first().click();
  await expect(content.getByRole('heading', { name: 'Gmail' })).toBeVisible();
  await expect(content.getByText('Welche Orbis')).toHaveCount(0);
  await expect(content.locator('[data-orbi-switch]')).toHaveCount(0);
  expect(orbisCalls).toBe(0);
  expect(errors).toEqual([]);
});

test('a check-in wake is invisible: no "Check-in" label in the chat, a message the Orbi writes is shown', async ({ page }) => {
  const primary = bots[0];
  await page.route(url => url.pathname === `/api/bots/${primary.id}/messages` && !url.search, async route => {
    const base = Date.now(); // only these two: other specs leave routine lines in this Orbi's chat
    await route.fulfill(json([
      { id: 9000001, botId: primary.id, role: 'checkin', text: '', card: null, error: false, reactions: {}, attachments: [], at: base - 2000 },
      { id: 9000002, botId: primary.id, role: 'bot', text: 'Hallo aus dem Check-in', card: null, error: false, reactions: {}, attachments: [], at: base - 1000 },
    ]));
  });
  const errors = await start(page);
  const chat = page.locator('#chatColumn');
  await expect(chat.getByText('Hallo aus dem Check-in')).toBeVisible();
  await expect(chat.getByText('Check-in', { exact: true })).toHaveCount(0);
  await expect(chat.locator('.chat-system')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a card answer is not a chat message: the message marked cardAnswer is not shown', async ({ page }) => {
  const primary = bots[0];
  await page.route(url => url.pathname === `/api/bots/${primary.id}/messages` && !url.search, async route => {
    const real = await (await route.fetch()).json();
    const base = Date.now();
    await route.fulfill(json([...real,
      { id: 9100001, botId: primary.id, role: 'user', text: 'Antwort-Blase-versteckt', card: null, error: false, reactions: {}, attachments: [], cardAnswer: true, at: base - 1000 },
      { id: 9100002, botId: primary.id, role: 'user', text: 'Normale Nachricht', card: null, error: false, reactions: {}, attachments: [], cardAnswer: false, at: base - 500 },
    ]));
  });
  const errors = await start(page);
  const chat = page.locator('#chatColumn');
  await expect(chat.getByText('Normale Nachricht')).toBeVisible();
  await expect(chat.getByText('Antwort-Blase-versteckt')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('chat: switching away and back after a failed load shows the chat again (WJ-06 follow-up)', async ({ page }) => {
  let fail = true;
  await page.route(url => /\/api\/bots\/[^/]+\/messages$/.test(url.pathname) && !url.search, route => fail ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await start(page);
  const retry = page.locator('#chatColumn [data-reload-chat]');
  await expect(retry).toBeVisible();
  fail = false;
  const rows = page.locator('#sidebar .sb-row, #sidebar .sb-tile');
  await expect.poll(() => rows.count()).toBeGreaterThan(1); // the sidebar may still be drawing on a slow machine
  await rows.nth(1).click();
  await rows.nth(0).click();
  await expect(retry).toHaveCount(0);
});

test('settings: a redraw keeps unsaved instructions and an unsaved rule, a save drops the draft', async ({ page, request }) => {
  await request.put('/api/settings', { data: { replyLength: 'medium' } });
  const before = (await (await request.get('/api/instructions')).json()).text;
  await start(page);
  let fail = true;
  await page.route('**/api/instructions', route => fail && route.request().method() === 'PUT' ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await page.route('**/api/approval-rules', route => fail && route.request().method() === 'POST' ? route.fulfill(json({ error: 'boom' }, 500)) : route.continue());
  await settings(page, 'personalization');
  const area = page.locator('textarea[data-instructions]'), save = page.locator('[data-action="save-instructions"]'), band = page.locator('#settingsContent > .st-error');
  await expect(area).toBeEnabled();
  await area.fill('Mein Entwurf');
  const replies = () => page.locator('#setting-replyLength').evaluate(element => element.value);
  expect(await replies()).not.toBe('long');
  await Promise.all([
    page.waitForResponse(response => {
      const request = response.request();
      return response.url().endsWith('/api/settings') && request.method() === 'PUT' && request.postDataJSON().replyLength === 'long' && response.ok();
    }),
    chooseOption(page, '#setting-replyLength', 'long'),
  ]);
  // Settings renders the choice from the saved response, together with the new textarea.
  await expect.poll(replies).toBe('long');
  await expect(area).toHaveValue('Mein Entwurf');
  await save.click();
  await expect(band).toBeVisible();
  await expect(area).toHaveValue('Mein Entwurf');
  fail = false;
  await save.click();
  await expect(save).toBeDisabled();
  await expect.poll(async () => (await (await request.get('/api/instructions')).json()).text).toBe('Mein Entwurf');
  await area.fill('Noch nicht gespeichert');
  await settings(page, 'security'); // switching pages preserves unsaved input
  const rule = page.locator('#settingsRuleContains'), add = page.locator('#settingsRule [type="submit"]');
  fail = true;
  await rule.fill('E2E-Werkzeug');
  await add.click();
  await expect(band).toBeVisible();
  await expect(rule).toHaveValue('E2E-Werkzeug');
  fail = false;
  await add.click();
  await expect(page.locator('#settingsContent .st-row', { hasText: 'E2E-Werkzeug' })).toBeVisible();
  await expect(rule).toHaveValue('');
  await settings(page, 'profile');
  await expect(area).toHaveValue('Noch nicht gespeichert');
  expect((await (await request.get('/api/instructions')).json()).text).toBe('Mein Entwurf');
  for (const entry of await (await request.get('/api/approval-rules')).json()) if (entry.contains === 'E2E-Werkzeug') await request.delete(`/api/approval-rules/${entry.id}`);
  await request.put('/api/instructions', { data: { text: before } });
  await request.put('/api/settings', { data: { replyLength: 'medium' } });
});

test('Nutzung: a slow older answer never replaces a newer one, and a failed one offers the retry', async ({ page }) => {
  await start(page);
  const run = { botId: 'x', harness: 'codex', startedAt: Date.now(), durationMs: 1000, inputTokens: 1, outputTokens: 1, costUsd: null };
  const usage = count => json({ runs: Array(count).fill(run), providers: [] });
  let mode = 'first', slowDone = false;
  await page.route('**/api/usage?*', async route => {
    if (mode === 'fail') return route.fulfill(json({ error: 'boom' }, 500));
    if (mode === 'slow') { mode = 'fast'; await new Promise(resolve => setTimeout(resolve, 1200)); await route.fulfill(usage(3)); slowDone = true; return; }
    return route.fulfill(usage(mode === 'first' ? 1 : 2));
  });
  const count = page.locator('.st-numbers [data-metric="tasks"] b'), content = page.locator('#settingsContent');
  await settings(page, 'usage');
  await expect(count).toHaveText('1');
  await settings(page, 'general');
  mode = 'slow';
  await settings(page, 'usage'); // shows the old numbers while the slow answer is on its way
  await chooseOption(page, '#setting-usageRange', 'month');
  await expect(count).toHaveText('2');
  await expect.poll(() => slowDone).toBe(true);
  await page.waitForTimeout(300);
  await expect(count).toHaveText('2');
  mode = 'fail';
  await chooseOption(page, '#setting-usageRange', 'week');
  await expect(content.locator('.st-error')).toBeVisible();
  await expect(content.getByText('wird geladen')).toHaveCount(0);
  mode = 'fast';
  await content.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(count).toHaveText('2');
});

test('Skills: a double click opens one editor and saves the new text', async ({ page, request }) => {
  const name = 'e2e-doppelklick';
  await request.post('/api/skills', { data: { name, description: 'Test', body: 'alt' } });
  await start(page);
  await page.route(`**/api/skills/${name}`, async route => { await new Promise(resolve => setTimeout(resolve, 300)); return route.continue(); });
  await settings(page, 'skills');
  await page.locator(`[data-skill="${name}"]`).dblclick();
  await expect(page.locator('.skill-dialog').first()).toBeVisible();
  await page.waitForTimeout(500);
  await expect(page.locator('.skill-dialog')).toHaveCount(1);
  await page.locator('#skillBody').fill('neu');
  await page.locator('#skillSave').click();
  await expect(page.locator('.skill-dialog')).toHaveCount(0);
  expect((await (await request.get(`/api/skills/${name}`)).json()).body.trim()).toBe('neu');
  await request.delete(`/api/skills/${name}`);
});
