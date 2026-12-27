import { expect, test } from '@playwright/test';

// Maintainer, 2026-12-03: "in der fragekarte soll stehen auf einfacher sprache wieso er löschen will".
test('deletion card: says why in plain words first, then what is affected', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Warumka', harness: 'claude' } })).json();
  const why = 'Die alte Klassenliste ist doppelt, die neue liegt daneben.';
  const card = { kind: 'approval', approvalId: 1, reason: 'loeschen', label: 'Endgültig löschen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, text: 'Löscht endgültig: ~/Downloads/alt.xlsx', detail: null, why };
  const message = { id: 900001, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() };
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: [message] }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const box = page.locator('.chat-approval');
    await expect(box.locator('.fg-why')).toHaveText(`Warum: ${why}`);
    await expect(box.locator('.fg-what')).toContainText('alt.xlsx');
    await expect(box.locator('[data-approval="always"]')).toHaveCount(0);
    // Typed text never allows: the open card says so before anybody tries.
    await expect(box.locator('.fg-tap')).toHaveText('Nur ein Tipp auf den Knopf zählt, keine Antwort im Chat.');
    await page.waitForTimeout(500);
    await box.screenshot({ path: 'test-results/delete-card.png' });
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

// Nutzertest step 8 (M1): a replaced file said "will etwas endgültig löschen", and "Details" only
// repeated the line above it.
test('overwrite card: own title, the whole line once, no empty details', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Schreibka', harness: 'claude' } })).json();
  const text = 'Überschreibt eine vorhandene Datei: /Users/beispiel/Desktop/OrbitBot-Test-Zusammenfassung-mit-langem-Namen.txt';
  // Over 240 characters: cut to two lines, the whole text once under Details.
  const long = `Überschreibt eine vorhandene Datei: ${'/Users/beispiel/Schule/Projekte/Abschlussarbeit/'.repeat(6)}fassung.txt`;
  const base = { kind: 'approval', reason: 'loeschen', label: 'Endgültig löschen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, detail: null, why: 'Es soll nur noch ein Satz drinstehen.' };
  const message = (id, card) => ({ id, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() + id });
  const messages = [
    message(900011, { ...base, approvalId: 11, overwrite: true, text }),
    message(900012, { ...base, approvalId: 12, text: 'Löscht endgültig: ~/Downloads/alt.xlsx', detail: 'Teilaktionen:\nEndgültig löschen: alt.xlsx' }),
    message(900013, { ...base, approvalId: 13, overwrite: true, text: long }),
  ];
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: messages }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const overwrite = page.locator('.chat-approval[data-message-id="900011"]');
    // The title says what happens; the kind of step is the first line of the details (maintainer, 2026-12-18: fewer texts).
    await expect(overwrite.locator('.chat-details .fg-kind')).toHaveText('Überschreiben');
    await expect(overwrite.locator('.fg-what')).toHaveText(text);
    await expect(overwrite.locator('.fg-what')).toHaveClass(/\bfull\b/);
    // Details hold only the why: the line is not repeated there.
    await expect(overwrite.locator('.chat-details .fg-why')).toHaveCount(1);
    await expect(overwrite.locator('.chat-details .chat-code-row')).toHaveCount(0);
    await expect(overwrite.locator('[data-approval="always"]')).toHaveCount(0);
    // A real deletion keeps its title, and its details still show what they add.
    const deletion = page.locator('.chat-approval[data-message-id="900012"]');
    await expect(deletion.locator('.chat-details .fg-kind')).toHaveText('Endgültig löschen');
    await expect(deletion.locator('.chat-details .chat-code-row')).toHaveCount(1);
    const cut = page.locator('.chat-approval[data-message-id="900013"]');
    await expect(cut.locator('.fg-what')).toHaveText(long);
    await expect(cut.locator('.fg-what')).not.toHaveClass(/\bfull\b/);
    expect(await cut.locator('.fg-what').evaluate(el => el.scrollHeight > el.clientHeight)).toBe(true);
    await expect(cut.locator('.chat-details .chat-code-row')).toHaveText(long);
    await page.waitForTimeout(500);
    await overwrite.screenshot({ path: 'test-results/overwrite-card.png' });
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

// Straight on a Mac (ADR 38) a way out of the sandbox gets a card; its line and its details were German in English.
test('sandbox card in English: the line and the details', async ({ page, request }) => {
  const before = await (await request.get('/api/settings')).json();
  await request.put('/api/settings', { data: { setupDone: true, language: 'en' } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Mackay', harness: 'claude' } })).json();
  const text = 'Startet ein Programm oder Skript auf deinem Mac. Das läuft ohne den Schutz von OrbitBot und kann an alle deine Daten: open ~/start.command';
  const english = 'Starts an app or a script on your Mac. This runs without OrbitBot’s protection and can reach all your data: open ~/start.command';
  const base = { kind: 'approval', reason: 'system', label: 'Systemeingriff', status: 'pending', origin: 'user', expiresAt: null, why: null };
  const message = (id, card, said = '') => ({ id, botId: bot.id, role: 'bot', text: said, card, error: false, attachments: [], reactions: [], createdAt: Date.now() + id });
  const item = { n: 1, reason: 'system', text, detail: null, status: 'pending' };
  const messages = [
    message(900021, { ...base, approvalId: 21, alwaysAllow: false, text, detail: 'open ~/start.command\n\nTeilaktionen:\nSystemeingriff: [["~/start.command"]]' }),
    message(900022, { ...base, approvalId: 22, alwaysAllow: true, text: 'Steuert Musik auf deinem Mac: osascript x', detail: null }),
    message(900023, { kind: 'batch', batchId: 23, status: 'pending', origin: 'user', expiresAt: null, items: [item], questions: [] }),
  ];
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: messages }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const strict = page.locator('.chat-approval[data-message-id="900021"]');
    await expect(strict.locator('.fg-what')).toHaveText(english);
    await expect(strict.locator('.chat-details .chat-code-row')).toContainText('System change:');
    await expect(strict.locator('.chat-details .chat-code-row')).not.toContainText('Systemeingriff');
    await expect(page.locator('.chat-approval[data-message-id="900022"] .fg-what')).toHaveText('Controls Music on your Mac: osascript x');
    await expect(page.locator('.batch-card__text').first()).toHaveText(english);
    await page.waitForTimeout(500);
    await page.screenshot({ path: 'test-results/sandbox-card-en.png' });
  } finally {
    await request.delete(`/api/bots/${bot.id}`);
    await request.put('/api/settings', { data: { language: before.language || 'de' } });
  }
});

// "Details" grew the card until the buttons lay behind the message box.
test('approval card: the buttons stay in sight after opening the details', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Tiefka', harness: 'claude' } })).json();
  const card = { kind: 'approval', approvalId: 41, reason: 'loeschen', label: 'Endgültig löschen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, text: 'Löscht etwas endgültig', detail: Array.from({ length: 12 }, (_, i) => `Zeile ${i}`).join('\n'), why: 'Aufräumen.' };
  const message = { id: 900041, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() };
  const before = Array.from({ length: 20 }, (_, i) => ({ ...message, id: 900050 + i, card: null, text: `Nachricht ${i}`, createdAt: message.createdAt - 100 + i }));
  before.sort((a, b) => a.id - b.id);
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: [...before, { ...message, id: 900099 }] }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const box = page.locator('.chat-approval');
    await expect(box.locator('[data-approval="allow"]')).toBeInViewport();
    await page.waitForTimeout(800);
    await box.locator('.chat-details > summary').click();
    await page.waitForTimeout(800);
    await expect.poll(async () => {
      const button = await box.locator('[data-approval="allow"]').boundingBox(), composer = await page.locator('#chatComposer').boundingBox();
      return composer.y - (button.y + button.height);
    }).toBeGreaterThanOrEqual(0);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

// Two cards of one connected service read the same: what they hit stands on the card itself.
test('approval card: names what it hits, in German and English', async ({ page, request }) => {
  const before = await (await request.get('/api/settings')).json();
  const bot = await (await request.post('/api/bots', { data: { name: 'Zielka', harness: 'claude' } })).json();
  const base = { kind: 'approval', reason: 'loeschen', label: 'Endgültig löschen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, detail: null, why: null, text: 'Löscht etwas endgültig' };
  const message = (id, target) => ({ id, botId: bot.id, role: 'bot', text: '', card: { ...base, approvalId: id, target }, error: false, attachments: [], reactions: [], createdAt: Date.now() + id });
  const messages = [
    message(900031, [['owner', 'anna'], ['repo', 'alter-test']]),
    message(900032, [['folder', '~/Projekte/schule']]),
    message(900033, [['to', 'eve@x.example'], ['role', 'writer'], ['into.repo', 'b'], ['more', '3']]),
  ];
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: messages }));
  try {
    for (const [language, first, second, third] of [['de', 'Konto: anna · Repository: alter-test', 'Ordner: ~/Projekte/schule', 'An: eve@x.example · Rolle: writer · into.repo: b · +3 weitere'], ['en', 'Account: anna · Repository: alter-test', 'Folder: ~/Projekte/schule', 'To: eve@x.example · Role: writer · into.repo: b · +3 more']]) {
      // Away from the app first: an open page loads itself anew when the language changes, right into the next goto.
      await page.goto('about:blank');
      await request.put('/api/settings', { data: { setupDone: true, language } });
      await page.goto(`/#bot=${bot.id}`);
      await expect(page.locator('.chat-approval[data-message-id="900031"] .fg-target')).toHaveText(first);
      await expect(page.locator('.chat-approval[data-message-id="900032"] .fg-target')).toHaveText(second);
      await expect(page.locator('.chat-approval[data-message-id="900033"] .fg-target')).toHaveText(third);
      await page.waitForTimeout(500);
      await page.locator('.chat-approval[data-message-id="900031"]').screenshot({ path: `test-results/target-card-${language}.png` });
      await page.locator('.chat-approval[data-message-id="900033"]').screenshot({ path: `test-results/target-card-more-${language}.png` });
    }
  } finally {
    await request.delete(`/api/bots/${bot.id}`);
    await request.put('/api/settings', { data: { language: before.language } });
  }
});

// Two refunds of the same amount looked the same: the card names who gets the money, how much and what for.
test('money card: to whom, how much and what for', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Geldka', harness: 'claude' } })).json();
  const card = { kind: 'approval', approvalId: 21, reason: 'geld', label: 'Geld ausgeben', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, text: 'Gibt Geld aus', detail: null, target: [['to', 'anna@beispiel.de'], ['amount', '20.00 EUR'], ['purpose', 'Miete']] };
  const message = { id: 900021, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() };
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: [message] }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const box = page.locator('.chat-approval');
    await expect(box.locator('.fg-target')).toHaveText('An: anna@beispiel.de · Betrag: 20.00 EUR · Zweck: Miete');
    await page.waitForTimeout(500);
    await box.screenshot({ path: 'test-results/money-card.png' });
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

// Real Orbis, 2026-12-24: the card said only `cat > termine.json` and the address, not what went online.
test('publish card: what goes out, why, and that a long text is cut', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Sendka', harness: 'claude' } })).json();
  const url = 'https://verein.example/api/posts/5', why = 'Der Beitrag „Elternabend“ bekommt den neuen Termin.';
  const command = `cat > termine.json <<'E'\n{"title": "Elternabend", "text": "Montag 19 Uhr"}\nE\ncurl -X POST ${url} -d @termine.json`;
  const parts = `\n\nTeilaktionen:\nNachricht in deinem Namen: [["${url}","verein.example"]]`;
  const base = { kind: 'approval', reason: 'nachricht', label: 'Nachricht in deinem Namen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, text: `Schickt Daten nach außen an: ${url}` };
  const message = (id, card) => ({ id, botId: bot.id, role: 'bot', text: '', card: { ...base, ...card }, error: false, attachments: [], reactions: [], createdAt: Date.now() + id });
  const messages = [
    message(900031, { approvalId: 31, why, detail: command + parts }),
    message(900032, { approvalId: 32, detail: `[Gekürzt: In der Mitte fehlen 812 Zeichen]\n${command}${parts}` }),
  ];
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: messages }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const card = page.locator('.chat-approval[data-message-id="900031"]');
    await expect(card.locator('.fg-why')).toHaveText(`Warum: ${why}`);
    await expect(card.locator('.fg-why')).toBeVisible();
    await expect(card.locator('.chat-details .fg-why')).toHaveCount(0);
    await card.locator('.chat-details summary').click();
    await expect(card.locator('.chat-code-row')).toBeVisible();
    await expect(card.locator('.chat-code-row')).toContainText('"text": "Montag 19 Uhr"');
    const long = page.locator('.chat-approval[data-message-id="900032"]');
    await expect(long.getByText('Gekürzt: In der Mitte fehlen 812 Zeichen', { exact: true })).toBeVisible();
    await page.waitForTimeout(500);
    await card.screenshot({ path: 'test-results/publish-card.png' });
    await long.screenshot({ path: 'test-results/publish-card-long.png' });
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

// A command sent a file of 13.5 KB, and the card showed only the address and the command.
test('sending card: shows the file that goes out and says openly what it does not show', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Sendka', harness: 'claude' } })).json();
  const detail = 'curl -F a=@chronik.md -F b=@bild.png https://a.example\n\nInhalt aus Datei chronik.md (gekürzt: In der Mitte fehlen 7500 Zeichen):\n  Kapitel eins\n  […]\n  Ende\n\nInhalt aus Datei bild.png, hier nicht gezeigt\n\nTeilaktionen:\nNachricht in deinem Namen: [["https://a.example"]]';
  const card = { kind: 'approval', approvalId: 21, reason: 'nachricht', label: 'Nachricht in deinem Namen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, text: 'Schickt Daten nach außen an: https://a.example', detail, why: 'Du wolltest die Chronik dort haben.' };
  const message = { id: 900021, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() };
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: [message] }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const box = page.locator('.chat-approval');
    await expect(box.locator('.fg-target')).toHaveText(['Inhalt aus Datei chronik.md (gekürzt: In der Mitte fehlen 7500 Zeichen)', 'Inhalt aus Datei bild.png, hier nicht gezeigt']);
    await expect(box.locator('.fg-target').first()).toBeVisible();
    await box.locator('.chat-details summary').click();
    await expect(box.locator('.chat-code-row')).toContainText('Kapitel eins');
    await page.waitForTimeout(500);
    await box.screenshot({ path: 'test-results/sending-card.png' });
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

// 0.5.15: the title is the server's sentence; the command is under Details and the files stay in sight.
test('a card with a sentence: titled by it, files in sight, command under Details', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Satzka', harness: 'claude' } })).json();
  const sentence = { de: 'Satzka möchte auf deinem Mac etwas endgültig löschen', en: 'Satzka wants to delete something on your Mac for good' };
  const card = { kind: 'approval', approvalId: 1, reason: 'loeschen', label: 'Endgültig löschen', alwaysAllow: false, status: 'pending', origin: 'user', expiresAt: null, sentence, command: 'rm ~/Downloads/alt.xlsx', text: 'Löscht endgültig: rm ~/Downloads/alt.xlsx', detail: 'Teilaktionen:\nEndgültig löschen: [["~/Downloads/alt.xlsx"]]' };
  const message = { id: 900021, botId: bot.id, role: 'bot', text: 'Ich räume kurz auf.', card, error: false, attachments: [], reactions: [], createdAt: Date.now() };
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.fulfill({ json: [message] }));
  try {
    await page.goto(`/#bot=${bot.id}`);
    const box = page.locator('.chat-approval');
    await expect(box.locator('.fg-what')).toHaveText(sentence.de);
    await expect(box.locator('.fg-target')).toContainText('alt.xlsx');
    await box.locator('.chat-details summary').click();
    await expect(box.locator('.chat-code-row')).toContainText('rm ~/Downloads/alt.xlsx');
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});
