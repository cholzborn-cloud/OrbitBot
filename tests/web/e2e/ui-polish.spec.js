import { expect, test } from '@playwright/test';

// The 0.3.2 chat polish, mocked messages in a real chat: quiet handoff lines with the asker's sentence above,
// the login row with its dialog, the "Du bist dran" card, soft path and link chips, and the formatting inside a bubble.
// With UI_SHOTS set the spec saves a screenshot of each state in light and dark.
const SHOTS = process.env.UI_SHOTS;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Bea', 'Nova', 'Lio']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

async function open(page, build) {
  const bots = await (await page.request.get('/api/bots')).json();
  const by = name => bots.find(bot => bot.name === name);
  const me = by('Orbi'), bea = by('Bea'), nova = by('Nova'), lio = by('Lio');
  const now = Date.now(), at = n => now - n * 60000;
  const messages = build({ me, bea, nova, lio, at });
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('#chatColumn .chat-entry, #chatColumn .hl-line, #chatColumn .chat-card').first()).toBeVisible();
  return { me, bea, nova, lio, at };
}
const row = (me, id, at, extra) => ({ id, botId: me.id, at, status: 'done', ...extra });
const hand = (me, bea, id, extra = {}) => ({ id, rootId: 'r1', fromBot: me.id, toBot: bea.id, say: 'Das ist Schulkram, also geb ich es an @Bea weiter.', brief: 'Prüfe den Bericht.', reply: null, state: 'asked', reason: null, createdAt: Date.now() - 4 * 60000, finishedAt: null, ...extra });
const shoot = async (page, name, theme) => { if (SHOTS) { await page.waitForTimeout(450); await page.screenshot({ path: `${SHOTS}/${name}-${theme}.png` }); } };

for (const theme of ['light', 'dark']) {
  test.describe(theme, () => {
    test.beforeEach(async ({ request, page }) => { await request.put('/api/settings', { data: { theme } }); await page.emulateMedia({ colorScheme: theme }); });
    test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'dark' } }); });

    test(`handoff lines are quiet: sentence bubble, then the centred line, the answer as its own line (${theme})`, async ({ page }) => {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await open(page, ({ me, bea, nova, at }) => [
        row(me, 1, at(9), { role: 'user', text: 'Kannst du den Bericht prüfen lassen?' }),
        row(me, 2, at(8), { role: 'sent', fromBot: bea.id, text: 'roh', delegationId: 7, handoff: hand(me, bea, 7, { state: 'replied', reply: 'Der Bericht stimmt, nur Seite 3 hat einen Zahlendreher.' }) }),
        row(me, 3, at(5), { role: 'reply', fromBot: bea.id, text: 'roh', delegationId: 7, handoff: hand(me, bea, 7, { state: 'replied', reply: 'Der Bericht stimmt, nur Seite 3 hat einen Zahlendreher.' }) }),
        row(me, 4, at(4), { role: 'bot', text: 'Bea hat geantwortet: **Seite 3** hat einen Zahlendreher.', msgKind: 'final' }),
        row(me, 5, at(3), { role: 'sent', fromBot: bea.id, text: 'roh', delegationId: 8, handoff: hand(me, bea, 8, { rootId: 'r2', say: 'Ich frag @Bea und @Nova.' }) }),
        row(me, 6, at(3), { role: 'sent', fromBot: nova.id, text: 'roh', delegationId: 9, handoff: hand(me, nova, 9, { rootId: 'r2', say: 'zweiter Satz' }) }),
      ]);
      const lines = page.locator('.hl-line');
      await expect(lines).toHaveCount(3);
      await expect(lines.nth(0).locator('.hl-button')).toHaveText(/^\s*Nachricht gesendet\s*B?\s*Bea\s*$/);
      await expect(lines.nth(1).locator('.hl-button')).toHaveText(/^\s*Nachricht von\s*B?\s*Bea\s*$/);
      await expect(lines.nth(2).locator('.hl-button')).toHaveText(/Nachricht gesendet.*Bea.*und.*Nova/s);
      await expect(page.locator('.hl-chev, .hl-wait')).toHaveCount(0);
      const says = page.locator('[data-handoff-say]');
      await expect(says).toHaveCount(2); // one per root, the fan-out says its sentence once
      await expect(says.first()).toContainText('Das ist Schulkram');
      await expect(says.first().locator('.chat-brand')).toContainText('Bea'); // the mention is the orb and the name, no "@"
      await expect(says.first()).not.toContainText('@');
      await shoot(page, 'handoff-lines', theme);
      await expect(page.locator('.hl-panel')).toHaveCount(0); // nothing unfolds: the line opens the pair page
      await lines.nth(0).locator('.hl-button').click();
      await expect(page.locator('#pairView')).toBeVisible();
      await shoot(page, 'handoff-line-open', theme);
      expect(errors).toEqual([]);
    });

    test(`the whole handoff flow reads calmly: inline name, quiet lines, fan-out stack, answers in any order, no red (${theme})`, async ({ page }) => {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await open(page, ({ me, bea, nova, lio, at }) => [
        row(me, 1, at(30), { role: 'user', text: 'Kannst du dich bei moodle anmelden und mir die Geo-Einträge holen?' }),
        row(me, 2, at(29), { role: 'sent', fromBot: bea.id, text: 'roh', delegationId: 7, handoff: hand(me, bea, 7, { say: 'Das ist Schulkram, also geb ich es an Bea weiter.', state: 'replied', reply: 'Geo-Einträge geholt.' }) }),
        row(me, 3, at(29), { role: 'bot', text: 'Ist bei Bea angekommen. Die Einträge kriegst du gleich. 📄', msgKind: 'final' }),
        row(me, 4, at(27), { role: 'reply', fromBot: bea.id, text: 'roh', delegationId: 7, handoff: hand(me, bea, 7, { state: 'replied', reply: 'Geo-Einträge geholt.' }) }),
        row(me, 5, at(26), { role: 'bot', text: 'Bea hat geantwortet: **3 neue Einträge** in Geo.', msgKind: 'final' }),
        row(me, 6, at(20), { role: 'user', text: 'Frag alle, wer morgen Zeit hat.' }),
        row(me, 7, at(19), { role: 'sent', fromBot: bea.id, text: 'roh', delegationId: 8, handoff: hand(me, bea, 8, { rootId: 'r3', say: 'Ich frag Bea, Nova und Lio.', state: 'replied', reply: 'Ja.' }) }),
        row(me, 8, at(19), { role: 'sent', fromBot: nova.id, text: 'roh', delegationId: 9, handoff: hand(me, nova, 9, { rootId: 'r3', state: 'replied', reply: 'Nein.' }) }),
        row(me, 9, at(19), { role: 'sent', fromBot: lio.id, text: 'roh', delegationId: 10, handoff: hand(me, lio, 10, { rootId: 'r3', state: 'failed', reason: 'Lio war zu lange dran und hat aufgehört.' }) }),
        row(me, 10, at(15), { role: 'reply', fromBot: nova.id, text: 'roh', delegationId: 9, handoff: hand(me, nova, 9, { rootId: 'r3', state: 'replied', reply: 'Nein.' }) }),
        row(me, 11, at(15), { role: 'reply', fromBot: bea.id, text: 'roh', delegationId: 8, handoff: hand(me, bea, 8, { rootId: 'r3', state: 'replied', reply: 'Ja.' }) }),
        row(me, 12, at(12), { role: 'reply', fromBot: lio.id, text: 'Übergabe #10 ist fehlgeschlagen', delegationId: 10, handoff: hand(me, lio, 10, { rootId: 'r3', state: 'failed', reason: 'Lio war zu lange dran und hat aufgehört.' }) }),
        row(me, 13, at(11), { role: 'bot', text: 'Bea hat morgen Zeit, Nova nicht. Lio hat sich nicht gemeldet, ich frag später nochmal. 👍', msgKind: 'final' }),
      ]);
      const lines = page.locator('.hl-line'), button = n => lines.nth(n).locator('.hl-button');
      await expect(lines).toHaveCount(5);
      await expect(button(0)).toHaveText(/^\s*Nachricht gesendet\s*B?\s*Bea\s*$/);
      await expect(button(1)).toHaveText(/^\s*Nachricht von\s*B?\s*Bea\s*$/);
      await expect(button(2)).toHaveText(/Nachricht gesendet\s*3 Orbis/); // fan-out: avatar stack and a count
      await expect(lines.nth(2).locator('.hl-stack > *')).toHaveCount(3);
      await expect(button(3)).toHaveText(/Nachricht von\s*N?\s*Nova\s*und\s*B?\s*Bea/); // two answers right after each other, in the order they came
      await expect(button(4)).toHaveText(/^\s*Keine Antwort von\s*L?\s*Lio\s*$/);
      await expect(page.locator('#chatColumn')).not.toContainText('Übergabe #');
      // The asker's sentence names the asked Orbi inline (orb and coloured name, no "@"), even when the Orbi wrote the plain name.
      const says = page.locator('[data-handoff-say]');
      await expect(says).toHaveCount(2);
      await expect(says.first().locator('.chat-brand')).toHaveText('Bea');
      await expect(says.nth(1).locator('.chat-brand')).toHaveText(['Bea', 'Nova', 'Lio']);
      await expect(says.first()).not.toContainText('@');
      // Quiet and equal: every line has the same grey, the failed one too (no red), and nothing is bold.
      const look = locator => locator.evaluate(node => { const s = getComputedStyle(node); return `${s.color}|${s.fontSize}|${s.fontWeight}`; });
      const first = await look(button(0).locator('.hl-text'));
      for (let n = 1; n < 5; n++) expect(await look(button(n).locator('.hl-text'))).toBe(first);
      const chip = await says.first().locator('.chat-brand').evaluate(node => Number(getComputedStyle(node).fontWeight));
      expect(chip).toBeLessThan(600);
      await shoot(page, 'chat-flow', theme);
      await button(4).click(); // the friendly reason sits on the pair page behind the quiet button
      await expect(page.locator('#pairView')).toBeVisible();
      await shoot(page, 'chat-flow-failed-open', theme);
      expect(errors).toEqual([]);
    });

    test(`a handoff stopped by the person stays a quiet line (${theme})`, async ({ page }) => {
      await open(page, ({ me, bea, at }) => [
        row(me, 1, at(6), { role: 'user', text: 'Lass Bea den Bericht prüfen.' }),
        row(me, 2, at(5), { role: 'sent', fromBot: bea.id, text: 'roh', delegationId: 21, handoff: hand(me, bea, 21, { rootId: 'r9', state: 'stopped', reason: 'Bea wurde gestoppt.' }) }),
        row(me, 3, at(4), { role: 'bot', text: 'Okay, ich hab gestoppt.', error: true }),
        row(me, 4, at(4), { role: 'reply', fromBot: bea.id, text: 'roh', delegationId: 21, handoff: hand(me, bea, 21, { rootId: 'r9', state: 'stopped', reason: 'Bea wurde gestoppt.' }) }),
      ]);
      const lines = page.locator('.hl-line');
      await expect(lines).toHaveCount(2);
      await expect(lines.nth(0).locator('.hl-button')).toHaveText(/^\s*Nachricht gesendet\s*B?\s*Bea\s*$/);
      await expect(lines.nth(1).locator('.hl-button')).toHaveText(/^\s*Angehalten:\s*B?\s*Bea\s*$/);
      await expect(page.locator('#chatColumn').getByText(/angehalten/i)).toHaveCount(1);
      await shoot(page, 'chat-stopped', theme);
    });

    test(`a stop stands in the chat once (${theme})`, async ({ page }) => {
      const ended = Date.now() - 4 * 60_000;
      await open(page, ({ me, bea, at }) => [
        row(me, 1, at(6), { role: 'user', text: 'Lass Bea den Bericht prüfen.' }),
        row(me, 2, at(5), { role: 'sent', fromBot: bea.id, text: 'roh', delegationId: 21, handoff: hand(me, bea, 21, { rootId: 'r9', state: 'stopped', finishedAt: ended }) }),
        row(me, 3, ended + 30, { role: 'status', text: 'Angehalten', msgKind: 'stopped' }),
        row(me, 4, at(3), { role: 'user', text: 'Zähl bis tausend.' }),
        row(me, 5, at(2), { role: 'status', text: 'Angehalten', msgKind: 'stopped' }),
      ]);
      await expect(page.locator('.hl-line')).toHaveText(/Nachricht gesendet.*Bea · angehalten/);
      await expect(page.locator('[data-stopped]')).toHaveCount(1); // only the work without a handoff has its own line
      await expect(page.locator('#chatColumn [data-message-id="5"]')).toHaveText('Angehalten');
    });

    test(`the login row opens a dialog with only the listed fields and shows Gespeichert afterwards (${theme})`, async ({ page }) => {
      let saved = false;
      const { me } = await open(page, ({ me, at }) => [
        row(me, 1, at(3), { role: 'user', text: 'Logg dich bei moodle ein.' }),
        row(me, 2, at(2), { role: 'bot', text: 'Für moodle hab ich noch keine Zugangsdaten. Trag sie bitte gleich ein.', msgKind: 'final' }),
        row(me, 3, at(1), { role: 'bot', text: '', card: { kind: 'secureForm', secretName: 'moodle', secretKind: 'login', fields: ['username', 'password'], status: 'pending' } }),
      ]);
      let refuse = true; // the first try fails
      await page.route(url => url.pathname === '/api/secure-forms/3', route => {
        if (refuse) { refuse = false; return route.fulfill({ status: 500, json: { error: 'boom' } }); }
        saved = true;
        route.fulfill({ json: row(me, 3, Date.now() - 60000, { role: 'bot', text: '', card: { kind: 'secureForm', secretName: 'moodle', secretKind: 'login', fields: ['username', 'password'], status: 'saved' } }) });
      });
      const card = page.locator('.chat-secure');
      await expect(card.locator('.chat-texts b')).toHaveText('Bei moodle anmelden');
      await expect(card.locator('small')).toHaveCount(0); // the title and the button say it all
      await shoot(page, 'login-row', theme);
      await card.getByRole('button', { name: 'Öffnen' }).click();
      const dialog = page.getByRole('dialog', { name: 'Bei moodle anmelden' });
      await expect(dialog).toBeVisible();
      await expect(dialog.locator('[data-secret]')).toHaveCount(2);
      await expect(dialog.locator('[data-secret="username"]')).toBeFocused();
      await expect(dialog).toContainText('Dein Orbi sieht das Passwort nie.');
      const save = dialog.getByRole('button', { name: 'Speichern' });
      await expect(save).toBeDisabled();
      await dialog.locator('[data-secret="username"]').fill('schueler@example.org');
      await dialog.locator('[data-secret="password"]').fill('geheim-1234');
      await expect(dialog.locator('[data-secret="password"]')).toHaveAttribute('type', 'password');
      await dialog.getByRole('button', { name: 'Passwort anzeigen' }).click();
      await expect(dialog.locator('[data-secret="password"]')).toHaveAttribute('type', 'text');
      await shoot(page, 'login-dialog', theme);
      await dialog.getByRole('button', { name: 'Passwort verbergen' }).click();
      await save.click();
      await expect(dialog.getByRole('alert')).toBeVisible();
      await expect(dialog.getByRole('alert')).not.toBeEmpty(); // nothing was saved, and the form says so
      await save.click();
      await expect(dialog).toHaveCount(0);
      expect(saved).toBe(true);
      await expect(card.locator('.chat-result')).toHaveText('Gespeichert');
      await shoot(page, 'login-row-saved', theme);
    });

    test(`Escape closes the dialog and the row stays (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [row(me, 1, at(1), { role: 'bot', text: '', card: { kind: 'secureForm', secretName: 'moodle', secretKind: 'login', fields: ['username', 'password', 'url'], status: 'pending', site: 'https://moodle.schulportal.example', alsoSites: ['auth.schulportal.example'] } })]);
      await expect(page.locator('.chat-secure small')).toHaveText('moodle.schulportal.example');
      await page.getByRole('button', { name: 'Öffnen', exact: true }).click();
      await expect(page.locator('.chat-secure-dialog [data-secret]')).toHaveCount(3); // an old card lists url: it is rendered as listed
      await expect(page.locator('.chat-secure-dialog [data-secure-site]')).toHaveText('Wird nur auf moodle.schulportal.example eingetragen.'); // the bound site is shown before the user types
      await shoot(page, 'login-dialog-site', theme);
      await page.keyboard.press('Escape');
      await expect(page.locator('.chat-secure-dialog')).toHaveCount(0);
      await expect(page.locator('.chat-secure [data-secure-open]')).toBeFocused();
    });

    test(`address and card rows use the same pattern (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(3), { role: 'bot', text: '', card: { kind: 'secureForm', secretName: 'Zuhause', secretKind: 'address', shop: 'Otto', fields: ['name', 'street', 'zip', 'city', 'country'], status: 'pending' } }),
        row(me, 2, at(2), { role: 'bot', text: '', card: { kind: 'secureForm', secretName: 'Visa', secretKind: 'payment_card', fields: ['number', 'holder', 'expiry', 'cvc'], status: 'pending' } }),
      ]);
      await expect(page.locator('.chat-secure .chat-texts b').nth(0)).toHaveText('Lieferadresse für Otto');
      await expect(page.locator('.chat-secure .chat-texts b').nth(1)).toHaveText('Karte Visa');
      await shoot(page, 'address-card-rows', theme);
      await page.locator('.chat-secure [data-secure-open]').nth(1).click();
      await expect(page.locator('.chat-secure-dialog [data-secret]')).toHaveCount(4); // the security code is kept with the card (encrypted in the vault)
      await expect(page.locator('.chat-secure-dialog [data-secret="cvc"]')).toHaveAttribute('type', 'password');
      await expect(page.locator('.chat-secure-dialog label', { has: page.locator('[data-secret="cvc"]') })).toContainText('Prüfnummer, wird gespeichert (optional)');
      await shoot(page, 'card-dialog', theme);
    });

    test(`the screen handoff card is plain and the answer bubble says what was clicked (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(3), { role: 'user', text: 'Melde dich bei der Bank an.' }),
        row(me, 2, at(2), { role: 'bot', text: '', card: { kind: 'handoff', question: 'Gib bitte den Code aus der SMS ein.', options: ['Erledigt', 'Gerade nicht'], screen: true } }),
      ]);
      const card = page.locator('.chat-handoff');
      await expect(card.locator('.approval-card__title')).toHaveText('Gib bitte den Code aus der SMS ein.');
      await expect(card.getByRole('button')).toHaveText(['Erledigt', 'Bildschirm öffnen']);
      await shoot(page, 'screen-handoff-card', theme);
      await open(page, ({ me, at }) => [
        row(me, 2, at(2), { role: 'bot', text: '', card: { kind: 'handoff', question: 'Gib bitte den Code aus der SMS ein.', options: ['Erledigt', 'Gerade nicht'], screen: true, picked: 0 } }),
      ]);
      await expect(page.locator('.chat-bubble.user')).toHaveText('Erledigt');
    });

    test(`paths are soft chips; links are the site name or the link text in the text colour (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(2), { role: 'bot', msgKind: 'final', text: 'Die Datei liegt in `/orbitbot/workspace/berichte/bericht-2026.pdf`, dazu `src/main.rs:12` und [der Plan](datei:docs/plan.md).\n\nMehr dazu bei [Wikipedia](https://de.wikipedia.org/wiki/Orbit) oder direkt https://example.com/docs/index.html.' }),
      ]);
      const chips = page.locator('#chatColumn [data-slot="markdown-path"]');
      await expect(chips).toHaveCount(3);
      await expect(chips.nth(0)).toHaveText('bericht-2026.pdf');
      await expect(chips.nth(0)).toHaveAttribute('title', '/orbitbot/workspace/berichte/bericht-2026.pdf');
      await expect(chips.nth(1)).toHaveText('main.rs:12');
      await expect(chips.nth(2)).toHaveText('der Plan');
      expect(await chips.nth(0).evaluate(el => getComputedStyle(el).fontFamily)).not.toMatch(/mono/i);
      const links = page.locator('#chatColumn a.markdown__link');
      await expect(links).toHaveText(['Wikipedia', 'Example']);
      await expect(page.locator('#chatColumn .chat-source')).toHaveCount(0);
      const [linkColor, textColor] = await Promise.all([links.first().evaluate(el => getComputedStyle(el).color), page.locator('#chatColumn .markdown p').last().evaluate(el => getComputedStyle(el).color)]);
      expect(linkColor).toBe(textColor); // A link has the text colour, its icon and underline mark it
      await shoot(page, 'chips', theme);
    });

    test(`a chat link is readable in every Orbi colour and in a group, and underlined, not only coloured (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(2), { role: 'bot', msgKind: 'final', text: 'Gefunden bei https://www.amazon.de/dp/B0 und noch mehr Text.' }),
      ]);
      const link = page.locator('#chatColumn a.markdown__link');
      await expect(link).toHaveText('Amazon');
      const colours = ['pink', 'blau', 'gruen', 'orange', 'violett', 'himmel', 'gelborange', 'tuerkis', 'weiss', 'braun', 'rot', 'limette', 'indigo', 'fuchsia', 'grau', 'group'];
      const results = await page.evaluate(list => {
        const view = document.querySelector('#chatView'), a = document.querySelector('#chatColumn a.markdown__link');
        const ctx = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
        const rgb = colour => { ctx.clearRect(0, 0, 1, 1); ctx.fillStyle = '#000'; ctx.fillStyle = colour; ctx.fillRect(0, 0, 1, 1); return [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3); };
        const lum = c => { const [r, g, b] = c.map(v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
        const ratio = (x, y) => { const [l1, l2] = [lum(x), lum(y)].sort((p, q) => q - p); return (l1 + 0.05) / (l2 + 0.05); };
        const backdrop = el => { for (let node = el; node; node = node.parentElement) { const bg = getComputedStyle(node).backgroundColor; if (bg && !/rgba\(0, 0, 0, 0\)|transparent/.test(bg)) return bg; } return getComputedStyle(document.body).backgroundColor; };
        return list.map(colour => {
          if (colour === 'group') { view.removeAttribute('data-color'); view.dataset.group = ''; } else { view.removeAttribute('data-group'); view.dataset.color = colour; }
          const style = getComputedStyle(a);
          return { colour, bg: ratio(rgb(style.color), rgb(backdrop(a))), underline: style.textDecorationLine.includes('underline') };
        });
      }, colours);
      for (const result of results) {
        expect(result.bg, `${result.colour}: link against its bubble`).toBeGreaterThanOrEqual(4.5);
        expect(result.underline, `${result.colour}: underlined`).toBe(true);
      }
    });

    test(`formatting in a bubble: headings a step larger (h2 18 px), tight lists, table, quote, code (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(2), { role: 'bot', msgKind: 'final', text: '## Plan für heute\nDas Wichtigste zuerst:\n\n- **Mathe** wiederholen\n- Latein: Vokabeln lernen, damit der Zeilenumbruch einer langen Zeile sichtbar wird und die Einrückung stimmt\n  - Unterpunkt\n\n1. Erst lesen\n2. Dann üben\n\n| Fach | Note |\n| --- | --- |\n| Mathe | 2 |\n\n> Ein Zitat\n\n```js\nconsole.log(1)\n```\n\nFertig.' }),
      ]);
      const h = page.locator('#chatColumn .markdown h2');
      const [heading, body] = await Promise.all([h.evaluate(el => getComputedStyle(el).fontSize), page.locator('#chatColumn .markdown p').first().evaluate(el => getComputedStyle(el).fontSize)]);
      expect([heading, body]).toEqual(['18px', '15px']);
      expect(await h.evaluate(el => Number(getComputedStyle(el).fontWeight))).toBeGreaterThanOrEqual(600);
      await expect(page.locator('#chatColumn .markdown table')).toBeVisible();
      await shoot(page, 'formatting', theme);
    });

    test(`question card: letter badges, one list, an answered card keeps its pick (${theme})`, async ({ page }) => {
      const q = extra => ({ kind: 'question', question: 'Wie soll ich die Zusammenfassung schreiben?', options: ['Kurz in Stichpunkten', 'Ausführlich mit Beispielen', 'Als Tabelle'], recommended: 0, allowCustom: true, allowSkip: true, ...extra });
      await open(page, ({ me, at }) => [
        row(me, 1, at(6), { role: 'bot', text: 'Kurz vorher eine Frage:', card: q({}) }),
        row(me, 2, at(5), { role: 'bot', text: 'Für den Lernplan:', card: q({ question: 'Welche Fächer sollen rein?', options: ['Mathe', 'Englisch', 'Physik'], recommended: null, multi: true }) }),
        row(me, 3, at(4), { role: 'bot', text: 'Zum Abendessen:', card: q({ question: 'Was kochen wir heute Abend?', options: ['Gemüse-Curry', 'Pasta', 'Pizza'], picked: 1 }) }),
      ]);
      const keys = page.locator('.approval-card__option-key');
      await expect(keys.nth(0)).toHaveText('A');
      await expect(keys.nth(2)).toHaveText('C');
      await shoot(page, 'question-card', theme);
      await page.locator('.approval-card').nth(1).getByRole('checkbox').first().click();
      await shoot(page, 'question-card-multi-picked', theme);
      const sent = page.locator('.approval-card[data-sent]');
      await expect(sent).toHaveCount(1);
      expect(await sent.locator('.approval-card__option:not([data-selected])').first().evaluate(el => getComputedStyle(el).opacity)).not.toBe('1');
      expect(await sent.locator('.approval-card__option[data-selected]').evaluate(el => getComputedStyle(el).opacity)).toBe('1');
    });

    test(`cards under a bubble sit the same distance away and share title weight (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(9), { role: 'bot', msgKind: 'final', text: 'Soll ich so reservieren?', card: { kind: 'block', v: 1, rev: 1, type: 'table', place: 'Taberna Sal Grosso', people: 2, when: 'Mi., 9. Dez. · 19:00', hint: 'z. B. Fensterplatz' } }),
        row(me, 2, at(8), { role: 'bot', msgKind: 'final', text: 'Eine Frage:', card: { kind: 'question', question: 'Wie lang?', options: ['5 Minuten', '10 Minuten'], allowCustom: true, allowSkip: true } }),
        row(me, 3, at(7), { role: 'bot', text: 'Hier ist der Entwurf.', card: { kind: 'draft', status: 'draft', channel: 'gmail', recipients: ['frau.weber@schule.example'], subject: 'Elternabend', body: 'Hallo Frau Weber,\n\nich komme gern.', attachments: [{ id: 'f1', name: 'Rückmeldung-Elternabend.pdf', mediaType: 'application/pdf', size: 143360 }] } }),
        row(me, 4, at(6), { role: 'bot', text: 'Hier sind die Unterlagen.', attachments: [{ id: 'f2', name: 'Haushaltsbuch-2026.xlsx', mediaType: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', size: 23000 }] }),
      ]);
      const gaps = await page.evaluate(() => [...document.querySelectorAll('#chatColumn > [data-card-run]')].map(run => {
        const prev = run.previousElementSibling; const card = run.firstElementChild;
        return prev ? Math.round(card.getBoundingClientRect().top - prev.getBoundingClientRect().bottom) : null;
      }));
      expect(new Set(gaps.filter(g => g != null)).size).toBe(1);
      const weight = locator => locator.first().evaluate(el => getComputedStyle(el).fontWeight);
      // Result cards and the cards where the user acts share one title weight, medium.
      expect(await weight(page.locator('.blk-who b'))).toBe('500');
      expect(await weight(page.locator('.chat-card.draft .chat-subject'))).toBe('500');
      expect(await weight(page.locator('.approval-card__title'))).toBe('500');
      const radius = locator => locator.first().evaluate(el => getComputedStyle(el).borderTopLeftRadius);
      expect(await radius(page.locator('.blk-card'))).toBe(await radius(page.locator('.chat-card.draft')));
      await shoot(page, 'cards-spacing', theme);
    });

    test(`markdown: table is one soft box, quote is quiet, long words break (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(2), { role: 'bot', msgKind: 'final', text: '**Wichtig:** Diese Woche\n\n1. Erst lesen\n2. Dann üben 🙂\n\n| Fach | Note |\n| --- | --- |\n| Mathe | 2 |\n| Latein | 3 |\n\n> Ein Zitat, das auch länger sein darf.\n\nLink: https://example.com/ein/sehr/langer/pfad/der/nicht/umbrechen/will/und/immer/weiter/geht/1234567890/abcdefghijklmnopqrstuvwxyz und `inline code` im Satz.\n\n```sh\nls -la\n```' }),
        row(me, 2, at(1), { role: 'user', text: 'Danke! Und Supercalifragilisticexpialidocious_Supercalifragilisticexpialidocious_Supercalifragilisticexpialidocious' }),
      ]);
      const table = page.locator('#chatColumn .markdown [data-slot="markdown-table"]');
      await expect(table).toBeVisible();
      expect(await page.locator('#chatColumn .markdown td').first().evaluate(el => getComputedStyle(el).borderLeftWidth)).toBe('0px');
      const bubbles = page.locator('#chatColumn .chat-bubble');
      for (let i = 0; i < await bubbles.count(); i++) expect(await bubbles.nth(i).evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      await shoot(page, 'markdown-blocks', theme);
    });

    test(`cards share one radius and one button shape; only an answer wears the Orbi's colour (${theme})`, async ({ page }) => {
      await open(page, ({ me, at }) => [
        row(me, 1, at(2), { role: 'bot', text: '', card: { kind: 'handoff', question: 'Bitte melde dich an.', options: ['Erledigt', 'Gerade nicht'] } }),
        row(me, 2, at(1), { role: 'bot', text: '', card: { kind: 'secureForm', secretName: 'moodle', secretKind: 'login', fields: ['username', 'password'], status: 'pending' } }),
      ]);
      const style = locator => locator.evaluate(el => { const c = getComputedStyle(el); return { bg: c.backgroundColor, radius: c.borderTopLeftRadius }; });
      // A row that only opens something has one quiet pill; the Orbi's colour is for the answer it waits for.
      const primary = await style(page.locator('.chat-handoff [data-option="0"]')), quiet = await style(page.locator('.chat-secure [data-secure-open]'));
      expect(quiet.bg).not.toBe(primary.bg);
      expect(quiet.radius).toBe(primary.radius);
      expect((await style(page.locator('.chat-handoff'))).radius).toBe((await style(page.locator('.chat-secure'))).radius);
    });
  });
}
