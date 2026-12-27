import { expect, test } from '@playwright/test';
import { openRoutines } from './helpers.js';

// Every menu, select list, picker and small window that folds out of a button grows in and fades out. Each one is opened
// and closed with a real pointer, and the movement must be there to see: an animation of real length, half way through it
// half opaque. A menu added without it fails here (or in tests/web/unit/structure.test.js, if it is built by hand).

const POPUPS = '.popover, .chat-mentions, .command__container';
let bots = [];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test', reduceMotion: 'system' } });
  bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova', 'Romy', 'Ada']) {
    if (bots.length >= 4) break;
    if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
    bots = await (await request.get('/api/bots')).json();
  }
});

/** Records every popup from the next action on, frame by frame, then reports the one that opened or closed. */
async function watch(page, action, { closing = false } = {}) {
  await page.evaluate(({ selector, closing }) => {
    const before = new Set([...document.querySelectorAll(selector)].filter(el => !el.hidden));
    const seen = new Map();
    window.__acted = 0;
    window.__motion = new Promise(done => {
      const note = () => {
        for (const el of document.querySelectorAll(selector)) {
          if (el.hidden && !seen.has(el)) continue;
          const what = seen.get(el) || { el, old: before.has(el), frames: 0, mid: 0, duration: 0, names: [], exiting: false };
          seen.set(el, what);
          what.frames += 1;
          const exiting = el.dataset.exiting === 'true';
          what.exiting ||= exiting;
          const opacity = Number(getComputedStyle(el).opacity);
          if (el.isConnected && !el.hidden && opacity > .02 && opacity < .98) what.mid += 1;
          for (const animation of el.getAnimations()) {
            const { duration, delay } = animation.effect.getComputedTiming();
            if (duration <= what.duration || (closing && !exiting)) continue;
            // Half way through it, read what is on screen then: a frame the machine may not paint in time.
            const now = animation.currentTime;
            animation.currentTime = delay + duration / 2;
            what.half = Number(getComputedStyle(el).opacity);
            animation.currentTime = now;
            what.duration = duration;
            what.names.push(animation.animationName || 'script');
            what.origin = getComputedStyle(el).transformOrigin;
            what.instant = el.dataset.instant !== undefined;
          }
        }
      };
      // Read the moment a popup appears or starts to leave, not only when a frame is painted: a busy machine paints too
      // few of them to catch a tenth of a second.
      const observer = new MutationObserver(note);
      observer.observe(document.documentElement, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-entering', 'data-exiting', 'hidden'] });
      const read = () => {
        note();
        // Until well after the action: a slow machine takes its time to click.
        if (!window.__acted || performance.now() - window.__acted < 700) { requestAnimationFrame(read); return; }
        observer.disconnect();
        done([...seen.values()].map(({ el, ...what }) => ({ ...what, kind: el.className, gone: !el.isConnected || el.hidden })));
      };
      requestAnimationFrame(read);
    });
  }, { selector: POPUPS, closing });
  await action();
  await page.evaluate(() => { window.__acted = performance.now(); });
  const notes = await page.evaluate(() => window.__motion);
  return notes.filter(note => closing ? note.old : !note.old).at(-1);
}

const report = [];
/** Opens with `open`, closes with `close`, and both times something must move. */
async function moves(page, name, open, close) {
  const opened = await watch(page, open);
  expect(opened, `${name}: nothing opened`).toBeTruthy();
  const closed = close ? await watch(page, close, { closing: true }) : null;
  const line = note => note && `${Math.round(note.duration)} ms ${note.names[0] || '-'} mid=${note.half ?? '-'} frames=${note.mid} origin=${note.origin || '-'}${note.instant ? ' instant' : ''}`;
  report.push(`${name} | open ${line(opened)} | close ${line(closed) || '-'}`);
  expect.soft(opened.duration, `${name}: opens without motion`).toBeGreaterThanOrEqual(100);
  expect.soft(opened.half, `${name}: opens without a visible fade`).toBeLessThan(.99);
  if (!close) return;
  expect.soft(closed, `${name}: did not close`).toBeTruthy();
  expect.soft(closed?.duration, `${name}: closes without motion`).toBeGreaterThanOrEqual(80);
  expect.soft(closed?.half, `${name}: closes without a visible fade`).toBeLessThan(.99);
}

const escapeLess = page => page.mouse.click(1000, 6); // an outside press: closing by pointer, not by key
const clickOn = locator => () => locator.click({ timeout: 30_000 });

async function start(page) {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/, { timeout: 60_000 });
  await expect(page.locator('#chatInput')).toBeEnabled();
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);

test.afterAll(({ browserName }) => { if (report.length) console.log(`\n[${browserName}]\n${report.join('\n')}`); });

test.beforeEach(async ({ page }) => {
  test.setTimeout(120_000);
  if (process.env.MENU_ASSETS) await page.route(/\/assets\//, route => route.fulfill({ path: `${process.env.MENU_ASSETS}/${new URL(route.request().url()).pathname.replace(/^\/assets\//, '')}` }));
  if (process.env.MENU_THROTTLE && page.context().browser().browserType().name() === 'chromium') {
    await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: Number(process.env.MENU_THROTTLE) });
  }
});

test('sidebar: new, profile and its submenu, archive, right-click', async ({ page, request }) => {
  await request.put('/api/settings', { data: { archived: { [`bot:${bots[3].id}`]: Date.now() + 60_000 } } });
  await start(page);
  await moves(page, 'Neu', clickOn(page.locator('#sbNew')), clickOn(page.locator('#sbNew')));
  await moves(page, 'Profil', clickOn(page.locator('#sbProfile')), clickOn(page.locator('#sbProfile')));
  await page.locator('#sbProfile').click();
  await moves(page, 'Profil > Mehr (Untermenü, Zeiger)', () => page.locator('#sbProfileMenu [data-key="more"]').hover(), () => page.locator('#sbProfileMenu [data-key="general"]').hover());
  await escapeLess(page);

  // Opened by key, then on with the pointer: what the pointer opens next moves again.
  await page.locator('#sbProfile').focus();
  await page.keyboard.press('Enter');
  await moves(page, 'Untermenü mit Zeiger, Menü per Taste geöffnet', () => page.locator('#sbProfileMenu [data-key="more"]').hover(), () => page.locator('#sbProfileMenu [data-key="general"]').hover());
  await escapeLess(page);
  if (await page.locator('#sbArchive').isVisible()) await moves(page, 'Archiv', clickOn(page.locator('#sbArchive')), clickOn(page.locator('#sbArchive')));
  else report.push('Archiv | nicht gemessen: kein archivierter Chat');
  const row = page.locator('#sidebar button[data-key^="bot:"]').first();
  const right = () => row.click({ button: 'right' });
  await moves(page, 'Seitenleiste Rechtsklick', right, right);
});

test('chat: header menu, composer menus, model picker, mentions, message menu', async ({ page }) => {
  await start(page);
  await moves(page, 'Orbi-Menü ⋯', clickOn(page.locator('#chatMore')), () => escapeLess(page));
  await moves(page, 'Plus im Eingabefeld', clickOn(page.locator('#chatAttach')), clickOn(page.locator('#chatAttach')));
  if (!await page.locator('#chatMode').isVisible()) report.push('Freigabemodus | nicht gemessen: Knopf nicht sichtbar');
  else await moves(page, 'Freigabemodus', clickOn(page.locator('#chatMode')), clickOn(page.locator('#chatMode')));
  await moves(page, 'Modellwahl', clickOn(page.locator('#chatModel')), () => escapeLess(page));
  await page.locator('#chatAttach').click();
  await moves(page, 'Erwähnungsliste (über Plus)', clickOn(page.locator('.context-menu__popover:not([data-exiting]) [data-key="mention"]')), () => page.locator('#chatMentions [data-mention]').first().click());

  // Typed first, then the pointer: what a key left behind must not make the next menu jump.
  await page.locator('#chatInput').fill('');
  await page.locator('#chatInput').pressSequentially('hallo');
  await page.locator('#chatMore').hover();
  await moves(page, 'Orbi-Menü nach Tippen', clickOn(page.locator('#chatMore')), () => escapeLess(page));
  await page.locator('#chatInput').fill('Hallo');
  await page.locator('#chatInput').press('Enter');
  const bubble = page.locator('#chatColumn [data-message-id]').first();
  await expect(bubble).toBeVisible();
  await moves(page, 'Nachricht Rechtsklick', () => bubble.click({ button: 'right' }), () => escapeLess(page));
  await bubble.click({ button: 'right' });
  await moves(page, 'Emoji-Auswahl', clickOn(page.locator('#chatMessageMenu [data-more-emoji]')), () => escapeLess(page));
});

test('search opens and closes moving', async ({ page }) => {
  await start(page);
  await moves(page, 'Suche', clickOn(page.locator('#openSearch')), () => page.mouse.click(20, 880));
});

test('every select list and picker in every settings page', async ({ page }) => {
  test.setTimeout(120_000);
  await start(page);
  let found = 0;
  for (const name of ['general', 'profile', 'knowledge', 'skills', 'usage', 'workspace', 'security', 'vault', 'providers']) {
    await settings(page, name);
    await expect(page.locator('#settingsContent h1')).toBeVisible();
    await page.waitForTimeout(400); // the page's own loading redraws it once
    const triggers = page.locator('#settingsContent :is(.select__trigger, .model-selector__trigger):visible');
    for (let index = 0, count = await triggers.count(); index < count; index += 1) {
      const trigger = triggers.nth(index);
      await trigger.scrollIntoViewIfNeeded();
      const label = await trigger.evaluate(el => el.closest('[id]')?.id || el.textContent.trim().slice(0, 30));
      await moves(page, `Einstellungen ${name}: ${label}`, clickOn(trigger), () => page.locator('#settingsContent h1').click({ force: true }));
      found += 1;
    }
  }
  expect(found).toBeGreaterThan(2);
});

test('editors: routine (the Orbi and group editors have no list)', async ({ page, request }) => {
  test.setTimeout(240_000);
  const bot = bots[0];
  for (const routine of await (await request.get(`/api/bots/${bot.id}/routines`)).json()) await request.delete(`/api/routines/${routine.id}`);
  await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Blumen', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } });
  await start(page);
  const all = async where => {
    const triggers = page.locator('.modal.open :is(.select__trigger, .model-selector__trigger):visible');
    for (let index = 0, count = await triggers.count(); index < count; index += 1) {
      const trigger = triggers.nth(index);
      await trigger.scrollIntoViewIfNeeded();
      const label = await trigger.evaluate(el => el.closest('[id]')?.id || el.textContent.trim().slice(0, 30));
      // Closed by a press on the dialog's heading: the list may lie over its own trigger.
      await moves(page, `${where}: ${label}`, clickOn(trigger), () => page.locator('.modal.open :is(h1, h2, h3)').first().click({ force: true }));
    }
  };
  await openRoutines(page);
  const row = page.locator('#rtAll [data-routine]').first();
  await row.locator('.rt-row-text').click();
  await row.locator('[data-change]').click();
  await page.locator('#rtMore > summary').click();
  expect(await page.locator('#rtMore').evaluate(el => el.getAnimations({ subtree: true }).length), 'details: opens without motion').toBeGreaterThan(0);
  await all('Routine');
});

test('a category heading, the vault form, and from one open menu straight to the next', async ({ page }) => {
  await start(page);
  await moves(page, 'Neu, dann direkt Profil', clickOn(page.locator('#sbNew')), null);
  await moves(page, 'Profil, während Neu offen ist', clickOn(page.locator('#sbProfile')), clickOn(page.locator('#sbProfile')));

  await page.locator('#sbNew').click();
  await page.locator('#sbNewMenu [data-key="category"]').click();
  await page.locator('.modal.open input').fill('Arbeit');
  await page.locator('.modal.open input').press('Enter');
  const heading = page.locator('#sidebar button.sb-cat:not(.sb-cat-rest)').first();
  await expect(heading).toBeVisible();
  const right = () => heading.click({ button: 'right' });
  await moves(page, 'Kategorie Rechtsklick', right, right);

  await settings(page, 'vault');
  await page.locator('[data-vault-new="payment_card"]').click();
  const triggers = page.locator('.modal.open .select__trigger:visible');
  await expect(triggers.first()).toBeVisible();
  for (let index = 0, count = await triggers.count(); index < count; index += 1) {
    const trigger = triggers.nth(index);
    await trigger.scrollIntoViewIfNeeded();
    await moves(page, `Tresor: Auswahl ${index + 1}`, clickOn(trigger), () => page.locator('.modal.open :is(h1, h2, h3)').first().click({ force: true }));
  }
});

test('reduced motion: the app setting and the system both still the menus', async ({ page, request }) => {
  await start(page);
  for (const [name, set, unset] of [
    ['App-Einstellung', () => request.put('/api/settings', { data: { reduceMotion: 'on' } }), () => request.put('/api/settings', { data: { reduceMotion: 'system' } })],
    ['System', () => page.emulateMedia({ reducedMotion: 'reduce' }), () => page.emulateMedia({ reducedMotion: null })],
  ]) {
    await set();
    await expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--orbit-tempo').trim()), { message: name }).toBe('0');
    const opened = await watch(page, clickOn(page.locator('#sbNew')));
    expect(opened.duration, name).toBeLessThanOrEqual(1);
    await page.locator('#sbNew').click();
    await unset();
  }
});
