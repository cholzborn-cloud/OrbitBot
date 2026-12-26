import { fileURLToPath } from 'node:url';
import { test, expect } from '@playwright/test';

// The Mac setup window (apps/macos/ui/index.html) on its own, with a stubbed Tauri bridge.
test.use({ locale: 'de-DE', viewport: { width: 1080, height: 700 }, reducedMotion: 'reduce' });

const base = 'http://localhost:7432';

async function macSetup(page, { fail = 'Der Server antwortet nicht auf dem angegebenen Port', status = {}, start = '#welcome' } = {}) {
  await page.route(`${base}/**`, route => {
    const path = new URL(route.request().url()).pathname;
    if (!path.startsWith('/mac/')) return route.fulfill({ status: 404, body: '' });
    return route.fulfill({ path: fileURLToPath(new URL(`../../../apps/macos/ui/${path.slice(5)}`, import.meta.url)) });
  });
  await page.addInitScript(([message, status]) => {
    window.__TAURI__ = {
      core: { invoke: async (command, args) => {
        window.calls?.push(args === undefined ? [command] : [command, args]);
        if (window.answers?.[command]) return window.answers[command](args);
        if (command === 'connect') window.connectedTo = args;
        if (command === 'connection_status') return status;
        // A connect that never answers when the test sets `window.connectHangs`: "Abbrechen" ends it.
        if (command === 'connect' && window.connectHangs) return new Promise(() => {});
        if (command === 'connect' || command === 'setup_server') throw message;
        if (command === 'get_app_theme') return 'light';
        return null;
      } },
      window: { getCurrentWindow: () => ({ show: async () => {} }) },
      event: { listen: async () => () => {} },
    };
  }, [fail, status]);
  await page.goto(`${base}/mac/index.html`);
  await expect(page.locator(start)).toBeVisible();
}

test('one click on Back leaves the server form after a failed connect', async ({ page }) => {
  await macSetup(page);
  await page.locator('#start').click();
  await page.locator('#chooseExisting').click();
  await page.locator('#sshAlias').click();
  await page.locator('#target').fill('name@203.0.113.10');
  await page.locator('#connect').click();
  await expect(page.locator('#setup')).toBeVisible();
  await expect(page.locator('#targetHint')).toContainText('antwortet nicht');
  await page.locator('#back').click();
  await expect(page.locator('#provision')).toBeVisible();
  await page.locator('#back').click();
  await expect(page.locator('#choose')).toBeVisible();
});

test('the form of a server shows only the last error, at the address or at the port', async ({ page }) => {
  await macSetup(page);
  await page.locator('#start').click();
  await page.locator('#chooseExisting').click();
  await page.locator('#sshAlias').click();
  await page.locator('#target').fill('name@203.0.113.10');
  await page.locator('#connect').click();
  await expect(page.locator('#targetHint')).toContainText('antwortet nicht');
  await page.locator('#portMore summary').click();
  await page.locator('#port').fill('99999');
  await page.locator('#connect').click();
  await expect(page.locator('#bridgeNote')).toContainText('zwischen 1 und 65535');
  await expect(page.locator('#targetField')).not.toHaveClass(/error/);
  await expect(page.locator('#targetHint')).toContainText('zum Beispiel');
  await page.locator('#port').fill('7420');
  await page.locator('#connect').click();
  await expect(page.locator('#targetHint')).toContainText('antwortet nicht');
  await expect(page.locator('#bridgeNote')).toBeEmpty();
});

test('one click on Back leaves the new-server form after a failed setup', async ({ page }) => {
  await macSetup(page, { fail: 'Die Verbindung zum Server hat nicht geklappt.' });
  await page.locator('#start').click();
  await page.locator('#chooseNew').click();
  await page.locator('#host').fill('203.0.113.10');
  await page.locator('#password').fill('example');
  await page.locator('#provisionButton').click();
  await expect(page.locator('#provision')).toBeVisible();
  await expect(page.locator('#provisionError')).toContainText('nicht geklappt');
  await page.locator('#back').click();
  await expect(page.locator('#choose')).toBeVisible();
});

test('one click on Back leaves the server form after cancelling a connect', async ({ page }) => {
  await macSetup(page);
  await page.evaluate(() => { window.connectHangs = true; });
  await page.locator('#start').click();
  await page.locator('#chooseExisting').click();
  await page.locator('#sshAlias').click();
  await page.locator('#target').fill('name@203.0.113.10');
  await page.locator('#connect').click();
  await expect(page.locator('#connecting')).toBeVisible();
  await page.evaluate(() => { const button = document.getElementById('cancelConnect'); button.inert = false; button.click(); });
  await expect(page.locator('#setup')).toBeVisible();
  await page.locator('#back').click();
  await expect(page.locator('#provision')).toBeVisible();
});

test('the provider guide wraps Tab to its ends after a click on plain text', async ({ page }) => {
  await macSetup(page);
  await page.locator('#start').click();
  await page.locator('#chooseNew').click();
  await page.locator('#guideOpen').click();
  // A click on text that cannot take focus leaves focus on the page itself.
  await page.locator('#guideTitle').click();
  await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(true);
  await page.keyboard.press('Shift+Tab');
  await expect(page.locator('#guideClose')).toBeFocused();
  await page.locator('#guideTitle').click();
  await page.keyboard.press('Tab');
  await expect(page.locator('#providerChips [aria-selected=true]')).toBeFocused();
});

test.describe('with motion', () => {
  test.use({ reducedMotion: 'no-preference' });

  test('Back after a failed connect also works while pages fade, without page errors', async ({ page }) => {
    const errors = [];
    page.on('pageerror', error => errors.push(String(error)));
    await macSetup(page);
    await page.locator('#start').click();
    await page.locator('#chooseExisting').click();
    await page.locator('#sshAlias').click();
    await page.locator('#target').fill('name@203.0.113.10');
    await page.locator('#connect').click();
    await expect(page.locator('#targetHint')).toContainText('antwortet nicht');
    await expect(page.locator('#setup')).toBeVisible();
    await page.locator('#back').click();
    await expect(page.locator('#provision')).toBeVisible();
    expect(errors).toEqual([]);
  });
});

test('a saved server that stays down: after Retry one click on Back reaches the choice', async ({ page }) => {
  await macSetup(page, { status: { settings: { target: 'name@203.0.113.10', remotePort: 7420, kind: 'own' } }, start: '#offline' });
  await page.locator('#retry').click();
  await expect(page.locator('#offline')).toBeVisible();
  await expect(page.locator('#offlineReason')).toContainText('antwortet nicht');
  await page.locator('#back').click();
  await expect(page.locator('#choose')).toBeVisible();
});

const onThisMac = { settings: { target: 'this-mac', remotePort: 7430, kind: 'native' }, nativeAvailable: true };

test('OrbitBot on this Mac leaves the address of a server empty, and Retry still finds it', async ({ page }) => {
  await macSetup(page, { status: onThisMac, start: '#offline', fail: 'OrbitBot wurde verschoben. Öffne es neu.' });
  await expect(page.locator('#offlineReason')).toHaveText('OrbitBot wurde verschoben. Öffne es neu.');
  await expect(page.locator('#target')).toHaveValue('');
  await expect(page.locator('#port')).toHaveValue('7420');
  await page.evaluate(() => { delete window.connectedTo; });
  await page.locator('#retry').click();
  await expect.poll(() => page.evaluate(() => window.connectedTo)).toEqual({ target: 'this-mac', remotePort: 7430 });
});

test('while the last server still ends, the loader says so', async ({ page }) => {
  await macSetup(page, { status: onThisMac, start: '#offline' });
  await page.evaluate(() => { window.connectHangs = true; });
  await page.locator('#retry').click();
  await expect(page.locator('#connecting')).toBeVisible();
  await page.evaluate(() => window.renderPhase('ending'));
  await expect(page.locator('#connectingTarget')).toHaveClass(/shown/);
  await expect(page.locator('#connectingTarget')).toContainText('beendet noch die letzte Arbeit');
});

test('in the light theme the done green reads on white (WCAG 1.4.11, at least 3:1)', async ({ page }) => {
  await macSetup(page);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  const green = await page.evaluate(() => {
    const probe = document.createElement('i');
    probe.style.color = 'var(--success)';
    document.body.append(probe);
    const value = getComputedStyle(probe).color;
    probe.remove();
    return value;
  });
  expect(green).toBe('rgb(22, 114, 58)');
});

// macOS draws no frame for a window nobody can see, and the window starts hidden: an app that waits for one never shows
// itself and never connects (opened at login, behind a full-screen app).
test('the app shows its window and connects even when no frame is ever drawn', async ({ page }) => {
  const base = 'http://localhost:7433';
  await page.route(`${base}/**`, route => {
    const path = new URL(route.request().url()).pathname;
    if (path === '/connected') return route.fulfill({ contentType: 'text/html', body: '<title>server</title>' });
    return route.fulfill({ path: fileURLToPath(new URL(`../../../apps/macos/ui/${path.slice(1)}`, import.meta.url)) });
  });
  const shown = [];
  await page.exposeFunction('windowShown', () => shown.push(true));
  await page.addInitScript(() => {
    window.requestAnimationFrame = () => 0;
    window.__TAURI__ = { core: { invoke: async command => {
      if (command === 'connection_status') return { settings: { kind: 'own', target: 'root@server.example', remotePort: 7420 } };
      if (command === 'connect') return '/connected';
      if (command === 'get_app_theme') return 'light';
      return {};
    } }, window: { getCurrentWindow: () => ({ show: async () => { window.windowShown(); } }) }, event: { listen: async () => () => {} } };
  });
  await page.goto(`${base}/index.html`);
  await page.waitForURL(`${base}/connected`, { timeout: 10_000 });
  expect(shown).toHaveLength(1);
});

// ---------------------------------------------------------------- straight on this Mac (kind "native", ADR 38)

async function toNative(page) {
  await page.locator('#start').click();
  await page.locator('#chooseLocal').click();
  await expect(page.locator('#local .pick button')).toHaveText([/Direkt auf diesem Mac\s*Neu/, /Mit eigenem Computer für deine Orbis \(30\sGB\)/]);
  await page.locator('#chooseNative').click();
  await expect(page.locator('#nativeStart')).toBeInViewport({ ratio: 1 });
}

test('straight on this Mac: four short facts, the rest behind "Was ist anders?"', async ({ page }) => {
  await macSetup(page);
  await toNative(page);
  await expect(page.locator('#native .facts li')).toHaveCount(4);
  await page.locator('#differencesOpen').click();
  const sheet = page.getByRole('dialog', { name: 'Was ist anders?' });
  await expect(sheet).toContainText('1Password');
  await expect(page.locator('#differencesClose')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.locator('#differencesClose')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet).toBeHidden();
  await expect(page.locator('#differencesOpen')).toBeFocused();
  await page.locator('#back').click();
  await expect(page.locator('#chooseNative')).toBeVisible();
});

test('straight on this Mac: the setup asks for no server, shows its steps and ends in the app', async ({ page }) => {
  await macSetup(page);
  // The page keeps the bridge it found at load, so the answers are set before the next load.
  await page.addInitScript(() => {
    window.asked = [];
    window.__TAURI__.event.listen = async (name, run) => { if (name === 'server-setup') window.progress = payload => run({ payload }); return () => {}; };
    const { invoke } = window.__TAURI__.core;
    window.__TAURI__.core.invoke = async (command, args) => {
      if (command !== 'setup_server') return invoke(command, args);
      window.asked.push(args.request);
      return new Promise((_, reject) => { window.failSetup = reject; });
    };
  });
  await page.reload();
  await toNative(page);
  await page.locator('#nativeStart').click();
  await expect(page.locator('#installing h2')).toHaveText('OrbitBot auf diesem Mac einrichten');
  expect(await page.evaluate(() => window.asked)).toEqual([{ host: '', sshPort: 22, user: 'root', password: '', kind: 'native' }]);
  await expect(page.locator('#installSteps li.now')).toHaveText('Mac vorbereiten');
  // The events of apps/macos/src/host.rs; nothing is copied to another computer, so that step is not listed.
  await expect(page.locator('#installSteps li:visible')).toHaveText(['Mac vorbereiten', 'OrbitBot installieren', 'OrbitBot starten']);
  await page.evaluate(() => window.progress({ phase: 'connect', text: 'Dein Mac wird geprüft.' }));
  await expect(page.locator('#installText')).toHaveText('Dein Mac wird vorbereitet.');
  await page.evaluate(() => window.progress({ phase: 'install', step: 1, total: 3, text: 'OrbitBot wird eingerichtet.' }));
  await expect(page.locator('#installSteps li.now')).toHaveText('OrbitBot installieren');
  await page.evaluate(() => window.progress({ phase: 'install', step: 3, total: 3, text: 'OrbitBot wird gestartet.' }));
  await expect(page.locator('#installSteps li.now')).toHaveText('OrbitBot starten');
  await page.evaluate(() => window.progress({ phase: 'connect-app', text: 'App mit dem Server verbinden' }));
  await expect(page.locator('#installText')).toHaveText('OrbitBot startet auf deinem Mac.');
  await page.evaluate(() => window.failSetup('Dafür müssen auf deinem Mac 3 GB frei sein.'));
  await expect(page.locator('#offlineReason')).toHaveText('Dafür müssen auf deinem Mac 3 GB frei sein.');
  // "Nochmal versuchen" starts the same way again, not the virtual machine.
  await page.locator('#retry').click();
  await expect(page.locator('#installing')).toBeVisible();
  expect(await page.evaluate(() => window.asked.map(request => request.kind))).toEqual(['native', 'native']);
});

test('with a computer of their own: a download shows how much is there', async ({ page }) => {
  await macSetup(page, { status: { nativeAvailable: false } });
  await page.addInitScript(() => {
    window.__TAURI__.event.listen = async (name, run) => { if (name === 'server-setup') window.progress = payload => run({ payload }); return () => {}; };
    const { invoke } = window.__TAURI__.core;
    window.__TAURI__.core.invoke = async (command, args) => command === 'setup_server' ? new Promise(() => {}) : invoke(command, args);
  });
  await page.reload();
  await page.locator('#start').click();
  await page.locator('#chooseLocal').click();
  await page.locator('#localStart').click();
  await expect(page.locator('#installing')).toBeVisible();
  await page.evaluate(() => window.progress({ phase: 'connect', text: 'Lima wird geladen (12 MB).' }));
  await expect(page.locator('#installText')).toHaveText('Lima wird geladen (12 MB).');
  await page.evaluate(() => window.progress({ phase: 'connect', text: 'Ubuntu wird geladen (340 MB).' }));
  await expect(page.locator('#installText')).toHaveText('Ubuntu wird geladen (340 MB).');
  await page.evaluate(() => window.progress({ phase: 'connect', text: 'Ubuntu wird gestartet.' }));
  await expect(page.locator('#installText')).toHaveText('Der geschützte Bereich startet. Beim ersten Mal lädt er einige GB.');
});

test('a saved server on this Mac that does not start says so in Mac words, once', async ({ page }) => {
  await macSetup(page, { fail: 'OrbitBot konnte auf diesem Mac nicht starten.', status: { settings: { kind: 'native', target: 'this-mac', remotePort: 7420 }, nativeAvailable: true }, start: '#offline' });
  await expect(page.locator('#offlineTitle')).toHaveText('OrbitBot konnte auf diesem Mac nicht starten');
  await expect(page.locator('#offlineReason')).toHaveText('Versuche es erneut. Klappt es wieder nicht, starte deinen Mac neu.');
});

test('an app without the server for this Mac only offers the way with a computer of their own', async ({ page }) => {
  await macSetup(page, { status: { nativeAvailable: false } });
  await page.locator('#start').click();
  await page.locator('#chooseLocal').click();
  await expect(page.locator('#localStart')).toBeVisible();
  await expect(page.locator('#local')).toBeHidden();
  await page.locator('#back').click();
  await expect(page.locator('#choose')).toBeVisible();
});

// After a failed update "Erneut versuchen" goes on with the server of the update.
const serverA = { target: 'root@203.0.113.10', remotePort: 7420, kind: 'own' };
const serverB = { target: 'root@198.51.100.20', remotePort: 7420, kind: 'own' };

/** Chooses server B, whose update then fails: before the installer ran, or `after` it, at the connection. */
async function failedUpdate(page, after) {
  await page.evaluate(([pending, after]) => {
    window.answers = {
      setup_server: ({ request }) => {
        if (request.kind === 'local') throw 'Lima meldet keinen SSH-Port.';
        window.pending = pending;
        throw 'Server aktualisieren';
      },
      update_server: () => {
        if (!after) throw 'Das Hochladen hat nicht geklappt (Broken pipe).';
        window.pending = null; // `connect_checked` clears it before the tunnel starts
        throw 'SSH-Verbindung fehlgeschlagen: Broken pipe';
      },
      connection_status: () => ({ settings: null, pendingUpdate: window.pending }),
    };
  }, [serverB, after]);
  await page.locator('#chooseExisting').click();
  await page.locator('#host').fill('198.51.100.20');
  await page.locator('#provisionButton').click();
  await page.locator('#updateServer').click();
  await expect(page.locator('#retry')).toBeVisible();
  await page.evaluate(() => { window.calls = []; });
  await page.locator('#retry').click();
  await expect(page.locator('#offline')).toBeVisible();
}

for (const [name, status, before] of [
  ['with another server saved', { settings: serverA }, async page => { await page.locator('#other').click(); }],
  ['with no server saved', {}, async page => { await page.locator('#start').click(); }],
  ['after a try on this Mac', {}, async page => {
    await page.locator('#start').click();
    await page.locator('#chooseLocal').click();
    await page.locator('#chooseVm').click();
    await page.locator('#localStart').click();
    await page.locator('#other').click();
  }],
]) for (const after of [false, true]) {
  test(`Retry stays with the server whose ${after ? 'connection after the update' : 'update'} failed, ${name}`, async ({ page }) => {
    await macSetup(page, { status, start: status.settings ? '#offline' : '#welcome' });
    await before(page);
    await failedUpdate(page, after);
    expect(await page.evaluate(() => window.calls)).toEqual([['connect', { target: serverB.target, remotePort: 7420 }]]);
  });
}

const changedKey = `SSH-Verbindung fehlgeschlagen: @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@
@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @
IT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!
Host key verification failed.`;
const unknownKey = 'SSH-Verbindung fehlgeschlagen: No ED25519 host key is known for srv and you have requested strict checking.\nHost key verification failed.';
for (const [locale, changed, unknown] of [
  ['de-DE', /^Der Server hat sich verändert\. .*„Neuer Server“.*„Mein Server“/, /^Dein Mac kennt diesen Server noch nicht\. .*„Mein Server“/],
  ['en-US', /^The server has changed\. .*“New server”.*“My server”/, /^Your Mac does not know this server yet\. .*“My server”/],
]) test.describe(locale, () => {
  test.use({ locale });
  for (const [name, fail, text] of [['changed', changedKey, changed], ['is still unknown', unknownKey, unknown]]) {
    test(`a host key that ${name} is explained with a way out`, async ({ page }) => {
      await macSetup(page, { status: { settings: serverA }, start: '#offline', fail });
      await expect(page.locator('#offlineReason')).toHaveText(text);
    });
  }
});

// The same rule as in the app's screens: the second click of a double click presses nothing that just came in.
test('a double click goes one step: a screen that just came in takes no click', async ({ page }) => {
  await macSetup(page);
  await page.locator('#start').click();
  await page.locator('#chooseExisting').click();
  await page.locator('#sshAlias').click();
  await page.locator('#target').fill('name@203.0.113.10');
  await page.evaluate(() => { window.calls = []; });
  // Back to the choice, with the second click where "Mein Server" comes in.
  const target = await page.locator('#back').boundingBox();
  await page.evaluate(() => {
    document.querySelector('#back').addEventListener('click', () => {
      const button = document.createElement('button');
      button.id = 'late';
      button.textContent = 'x';
      const box = document.querySelector('#back').getBoundingClientRect();
      button.style.cssText = `position:fixed;left:${box.left}px;top:${box.top}px;width:${box.width}px;height:${box.height}px;z-index:99`;
      button.addEventListener('click', () => { window.lateClicked = true; });
      document.body.append(button);
    }, { once: true });
  });
  await page.mouse.dblclick(target.x + target.width / 2, target.y + target.height / 2);
  await expect(page.locator('#late')).toBeVisible();
  expect(await page.evaluate(() => window.lateClicked)).toBeUndefined();
  await page.locator('#late').click();
  expect(await page.evaluate(() => window.lateClicked)).toBe(true);
});

const SAVED = { settings: { target: 'name@203.0.113.10', remotePort: 7420, kind: 'own' } };
const NO_NETWORK = 'SSH-Verbindung fehlgeschlagen: ssh: Could not resolve hostname server: nodename nor servname provided, or not known';
const connects = page => page.evaluate(() => window.calls.filter(([command]) => command === 'connect').length);

async function withoutNetwork(page, fail = NO_NETWORK) {
  await page.addInitScript(() => { window.calls = []; });
  await macSetup(page, { fail, status: SAVED, start: '#offline' });
}

test('a Mac that starts without a network connects by itself once the server is there', async ({ page }) => {
  await withoutNetwork(page);
  await expect(page.locator('#offlineReason')).toContainText('von selbst');
  expect(await connects(page)).toBe(1);
  await page.evaluate(url => { window.answers = { connect: async () => url }; }, `${base}/mac/i18n.js`);
  await page.waitForURL('**/i18n.js', { timeout: 6000 });
});

test('the network comes back: the app does not wait for its next try', async ({ page }) => {
  await withoutNetwork(page);
  // Later tries have longer waits.
  await expect.poll(() => connects(page), { timeout: 6000 }).toBe(2);
  await expect(page.locator('#offline')).toBeVisible();
  await page.evaluate(url => { window.answers = { connect: async () => url }; window.dispatchEvent(new Event('online')); }, `${base}/mac/i18n.js`);
  await page.waitForURL('**/i18n.js', { timeout: 2000 });
});

test('a server that refuses the app is not asked again and again', async ({ page }) => {
  await withoutNetwork(page, 'SSH-Verbindung fehlgeschlagen: name@203.0.113.10: Permission denied (publickey).');
  await expect(page.locator('#offlineReason')).not.toContainText('von selbst');
  await page.waitForTimeout(2600);
  expect(await connects(page)).toBe(1);
});

test('who chooses another way is not connected behind their back', async ({ page }) => {
  await withoutNetwork(page);
  await page.locator('#other').click();
  await expect(page.locator('#choose')).toBeVisible();
  await page.waitForTimeout(2600);
  expect(await connects(page)).toBe(1);
});

test('a newer version of the app can be installed without a server, and every answer is told', async ({ page }) => {
  await macSetup(page);
  const bar = page.locator('#updateBar');
  await expect(bar).toBeHidden();
  await page.evaluate(() => {
    window.answers = { app_update_check: () => ({ state: 'none' }), app_update_status: () => window.known, app_update_install: () => { window.installed = true; throw 'Das Update ist noch nicht bereit.'; } };
    dispatchEvent(new CustomEvent('orbit:check-updates'));
  });
  await expect(bar).toContainText('OrbitBot ist auf dem neuesten Stand.');
  await expect(page.locator('#updateApp')).toBeHidden();
  await page.evaluate(() => { window.known = { state: 'ready', version: '0.5.99' }; });
  await expect(bar).toContainText('Version 0.5.99 ist bereit.', { timeout: 8000 });
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/update-startseite.png` });
  await page.locator('#updateApp').click();
  await expect(bar).toContainText('Das Update ist noch nicht bereit.');
  await page.waitForTimeout(5500); // the next look does not wipe the reason away
  await expect(bar).toContainText('Das Update ist noch nicht bereit.');
  await expect(page.locator('#updateApp')).toBeVisible();
  expect(await page.evaluate(() => window.installed)).toBe(true);
});

test('an update of the server that begins behind "no connection" is shown', async ({ page }) => {
  await macSetup(page, { fail: 'Der Server antwortet nicht', status: { settings: { target: 'root@203.0.113.10', remotePort: 7420, kind: 'own' } }, start: '#offline' });
  await page.evaluate(() => { window.connectHangs = true; });
  await page.waitForFunction(() => window.connectedTo); // the app tries again by itself
  await page.waitForTimeout(2500);
  await page.evaluate(() => window.setupProgress({ payload: { phase: 'install', step: 1, total: 3, text: 'OrbitBot installieren', final: true } }));
  await expect(page.locator('#connecting')).toBeVisible();
  await expect(page.locator('#connectingTarget')).toContainText('Das Update läuft jetzt bis zum Ende');
});
