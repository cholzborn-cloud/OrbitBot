import { mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';

/** One invented chat with everything an Orbi can show, on a phone, a small and a normal window, light and dark: nothing is cut off
 *  without a sign, and every text can be read. LOOK_SHOTS=<folder> also writes the pictures. */
const SHOTS = process.env.LOOK_SHOTS;
const SIZES = [390, 1024, 1280];
const media = (name, type) => ({ name, type, data: readFileSync(new URL(`../fixtures/media/${name}`, import.meta.url)) });
const COPY = 'Hey, spülst du bitte heute noch dein Geschirr? Ich brauch die Küche auch. Danke! Und wenn du schon dabei bist: Der Müll müsste auch noch runter.';
const COMMAND = 'python3 -m venv venv && venv/bin/python -m pip install pygame-ce && venv/bin/python spiel.py --fenster --ohne-ton';
const PLAN = { kind: 'block', v: 1, type: 'grid', columns: ['Wann', 'Du', 'Deine Eltern', 'Vermieter'], rows: [
  ['Bis Ende Januar', 'Möbel auf Papier einzeichnen: Was kommt mit?', 'Transporter mit Fahrer oder Umzugsfirma festmachen', 'Termin zur Übergabe nennen'],
  ['So 28. Februar', 'Fahrt nach Köln. Zuerst das Bett aufbauen', 'Wohnungsgeberbescheinigung vom Vermieter geben lassen', 'Zählerstände in beiden Wohnungen fotografieren']] };
const TEXT = '## Überschrift\n\nDazu **fett**, *kursiv*, ~~durch~~, `Code im Satz`, die Datei `docs/plan.md` und ein [Link zu GitHub](https://github.com/example/x).\n\n*Puella**e** in horto rosas carp**unt**.* Die Mädchen pflücken Rosen.\n\n> Ein Zitat mit etwas Text.\n\n- Punkt\n  - Unterpunkt\n\n1. Eins\n2. Zwei\n\n- [x] erledigt\n- [ ] offen';
const TABLE = '| Tag | Drehort | Im Bild | Im Video |\n| --- | --- | --- | --- |\n| Montag | Küche | Hände am Schneidebrett | Musik ohne Gesang, ruhiger Schnitt |\n| Dienstag | Schulweg | Schuhe auf dem Gehweg | Wohnungsgeberbescheinigung |';
const CODE = '```python\neingabe = input("Temperatur in °C: ")  # Eingabe\nfor i in range(3):\n    celsius = float(eingabe.replace(",", "."))\n    print(f"{celsius:g} °C sind {celsius * 9 / 5 + 32:.1f} °F und {celsius + 273.15:.2f} K, stimmt das ungefähr?")\nprint("fertig")\nprint(1)\n```';

let bot, other, group;
test.use({ reducedMotion: 'reduce' });
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de' } });
  for (const name of ['Hella', 'Nachtigall']) { const made = await (await request.post('/api/bots', { data: { name } })).json(); if (bot) other = made; else bot = made; }
  group = await (await request.post('/api/groups', { data: { name: 'Umzug', members: [bot.id, other.id] } })).json();
});
test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'dark', dictationOn: 'server' } });
  if (group) await request.delete(`/api/groups/${group.id}`);
  for (const one of [bot, other]) if (one) await request.delete(`/api/bots/${one.id}`);
});

const row = (id, extra) => ({ id, botId: bot.id, at: Date.now() - (100 - id) * 1000, status: 'done', role: 'bot', msgKind: 'final', text: '', ...extra });
const card = (id, value) => row(id, { role: 'card', card: value });
async function open(page, theme, width, messages, { height = 900, hash = `#bot=${bot.id}`, path = `/api/bots/${bot.id}/messages` } = {}) {
  await page.request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
  await page.setViewportSize({ width, height });
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === path && !url.search, route => (route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue()));
  await page.goto(`/${hash}`);
  await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
  // The earlier pictures "in light" were dark: the ground itself says which one it is.
  const ground = await page.evaluate(() => { const c = document.createElement('canvas').getContext('2d'); c.fillStyle = getComputedStyle(document.body).backgroundColor; c.fillRect(0, 0, 1, 1); return c.getImageData(0, 0, 1, 1).data[0]; });
  expect(ground > 200, `ground ${ground}`).toBe(theme === 'light');
}
async function shoot(page, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.waitForTimeout(400);
  await page.screenshot({ path: join(SHOTS, `${name}.png`) });
}
/** Texts whose colour stands out too little from the surface below them (WCAG: 4.5, large 3), with everything on the way mixed in. */
const faint = page => page.evaluate(() => {
  const c = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
  const rgba = value => { c.clearRect(0, 0, 1, 1); c.fillStyle = value; c.fillRect(0, 0, 1, 1); const [r, g, b, a] = c.getImageData(0, 0, 1, 1).data; return [r, g, b, a / 255]; };
  const over = (top, below) => [0, 1, 2].map(i => top[i] * top[3] + below[i] * (1 - top[3])).concat(1);
  const lum = v => v.slice(0, 3).map(x => x / 255).map(x => (x <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4)).reduce((s, x, i) => s + x * [.2126, .7152, .0722][i], 0);
  const found = new Map(), walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    const el = walk.currentNode.parentElement, text = walk.currentNode.data.trim();
    if (!text || !el?.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || el.closest('svg, math, .text-shimmer, [inert], [aria-hidden="true"], :disabled, [aria-disabled="true"], .sr-only, .visually-hidden')) continue;
    const box = el.getBoundingClientRect(), s = getComputedStyle(el);
    if (box.width < 3 || box.height < 3 || box.right < 0 || box.left > innerWidth || box.bottom < 0 || box.top > innerHeight) continue;
    const chain = []; let picture = false, alpha = 1;
    for (let at = el; at; at = at.parentElement) { const own = getComputedStyle(at); if (/url\(|gradient/.test(own.backgroundImage)) picture = true; const bg = rgba(own.backgroundColor); alpha *= Number(own.opacity); chain.push(bg); if (bg[3] === 1) break; if (own.position === 'absolute' || own.position === 'fixed') picture ||= !!at.previousElementSibling?.matches?.('img, .prod-ph'); }
    if (picture) continue;
    const ground = chain.reduceRight((below, top) => over(top, below), [255, 255, 255, 1]), ink = rgba(s.color); ink[3] *= alpha;
    const [low, high] = [lum(ground), lum(over(ink, ground))].sort((a, b) => a - b), ratio = (high + .05) / (low + .05), size = parseFloat(s.fontSize);
    if (ratio < (size >= 24 || size >= 18.66 && s.fontWeight >= 700 ? 3 : 4.5)) { const name = `${el.tagName.toLowerCase()}.${[...el.classList].join('.')}`; if (!found.has(name)) found.set(name, `${name} ${ratio.toFixed(2)} "${text.slice(0, 40)}"`); }
  }
  return [...found.values()];
});
const upload = async (page, { name, type, data }) => (await page.request.post(`/api/bots/${bot.id}/attachments?name=${encodeURIComponent(name)}`, { data, headers: { 'Content-Type': type } })).json();
const check = async (page, name) => { await shoot(page, name); const found = await faint(page); expect.soft(found, name).toEqual([]); };

for (const theme of ['light', 'dark']) for (const width of SIZES) {
  const at = `${theme}-${width}`;
  test(`${at}: text, code and tables`, async ({ page }) => {
    await open(page, theme, width, [
      row(1, { role: 'user', text: `Mach mal **alles**.\n\n${COMMAND}` }), row(2, { text: TEXT }), row(3, { text: `Zum Kopieren:\n\n\`\`\`\n${COPY}\n\`\`\`` }), row(4, { text: `Im Terminal:\n\n\`\`\`bash\n${COMMAND}\n\`\`\`` }),
      row(5, { text: CODE }), row(6, { text: `Der Plan:\n\n${TABLE}` }), row(7, { text: TABLE }), card(8, PLAN), row(9, { text: 'Fertig.' }),
    ], { height: 2500 });
    const column = page.locator('#chatColumn');
    await expect(column.locator('.code-block')).toHaveCount(3);
    await page.waitForLoadState('networkidle');
    await expect(column.locator('[data-message-id="2"]')).not.toContainText('*');
    expect(await column.locator('.chat-bubble.user [data-slot="markdown-path"] > svg').evaluate(el => getComputedStyle(el).color === getComputedStyle(el.closest('.chat-bubble')).color)).toBe(true);
    // Words to copy wrap, and what is copied stays one line.
    const copy = column.locator('[data-message-id="3"] .code-block__code');
    expect(await copy.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    expect(await copy.locator('code').textContent()).toBe(COPY);
    // What is wider than its place fades out there, and a table has an arrow to it that really brings the last column.
    for (const box of await column.locator('.code-block__code, [data-slot="markdown-table"], .blk-table').all()) {
      const rest = await box.evaluate(el => el.scrollWidth - el.clientWidth), table = await box.evaluate(el => !el.matches('.code-block__code'));
      expect(await box.evaluate(el => getComputedStyle(el).maskImage !== 'none')).toBe(rest >= 8);
      const next = box.locator('xpath=..').locator(':scope > .scroll-go.prod-go--next');
      if (rest < 8 || !table) { await expect(next).toHaveCount(0); continue; }
      await expect(next).toBeVisible();
    }
    await check(page, `${at}-text`);
    for (const box of await column.locator('[data-slot="markdown-table"], .blk-table').all()) {
      const next = box.locator('xpath=..').locator(':scope > .scroll-go.prod-go--next');
      for (let n = 0; n < 6 && await next.isVisible(); n++) { await next.click(); await page.waitForTimeout(100); }
      expect(await box.evaluate(el => el.scrollWidth - el.clientWidth - el.scrollLeft)).toBeLessThan(8);
    }
  });

  test(`${at}: cards, files, pictures and the line of a working Orbi`, async ({ page }) => {
    const files = [];
    for (const one of [media('bild.png', 'image/png'), media('bericht.pdf', 'application/pdf'), { name: 'notiz.md', type: 'text/markdown', data: Buffer.from(`# Notiz\n\n${TEXT}`) }]) files.push(await upload(page, one));
    await open(page, theme, width, [
      row(1, { role: 'user', text: 'Zeig mir Schuhe.', attachments: [files[0]] }), card(2, { kind: 'block', v: 1, type: 'products', items: ['Reebok Court Advance', 'Tommy Hilfiger Capsule', 'PUMA Rebound'].map((name, i) => ({ name, shop: i ? 'Zalando' : 'Otto', price: `${60 + i},00 €`, rating: 4.2, note: 'Leder, Größe 43 da', image: `attachment:${files[0].id}`, url: `https://www.otto.de/p/${i}` })) }), card(10, { kind: 'block', v: 1, ...CARDS.products }),
      card(4, { kind: 'approval', approvalId: 1, reason: 'befehl', label: 'Befehl ausführen', alwaysAllow: true, status: 'pending', origin: 'user', text: COMMAND, detail: `Befehl:\n${COMMAND}`, why: 'Damit das Spiel startet.' }),
      card(5, { kind: 'approval', approvalId: 2, reason: 'nachricht', label: 'Nachricht senden', status: 'allowed', text: 'Schickt Anna eine Nachricht.' }),
      row(6, { text: 'Hier sind die Dateien.', attachments: files }), card(7, { kind: 'block', v: 1, ...CARDS.weather }), card(8, { kind: 'block', v: 1, ...CARDS.parcel }),
      row(9, { role: 'user', text: 'Und weiter?' }),
    ], { height: 2700 });
    await expect(page.locator('.chat-approval').first()).toBeVisible();
    await page.waitForLoadState('networkidle');
    const status = 'Ich vergleiche leise kabellose Mäuse für Linkshänder in mehreren Shops und prüfe, ob sie gerade lieferbar sind und was der Versand kostet';
    await page.evaluate(({ id, status }) => window.__stream.onmessage({ data: JSON.stringify({ type: 'status', botId: id, working: true, status }) }), { id: bot.id, status });
    const line = page.locator('.chat-live .text-shimmer__text');
    await expect(line).toContainText('Linkshänder');
    // The box that is cut is the one with the "…", and none around it cuts first.
    const cut = await line.evaluate(el => ({ dots: getComputedStyle(el).textOverflow, own: el.scrollWidth - el.clientWidth, around: el.closest('.chat-live-text').scrollWidth - el.closest('.chat-live-text').clientWidth }));
    expect(cut.dots).toBe('ellipsis'); expect(cut.around).toBeLessThanOrEqual(0);
    if (width === 390) expect(cut.own).toBeGreaterThan(0);
    await check(page, `${at}-karten`);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await page.goto('about:blank');
    await open(page, theme, width, [row(1, { role: 'user', text: 'Was trinken wir?' }), card(3, { kind: 'question', question: 'Tee oder Kaffee?', options: ['Tee', 'Kaffee mit sehr viel Milch'], allowSkip: true })]);
    await expect(page.getByText('Kaffee mit sehr viel Milch')).toBeVisible();
    await check(page, `${at}-frage`);
    if (!await page.locator('body.panel').count()) await page.locator('#pill').click();
    await expect(page.locator('.right')).toBeVisible();
    await check(page, `${at}-leiste-aktivitaet`);
    await page.getByRole('tab', { name: 'Bibliothek' }).click();
    await expect(page.locator('#orbFiles .oo-file-name').first()).toBeVisible();
    await check(page, `${at}-leiste-bibliothek`);
  });

  test(`${at}: a group and the previews`, async ({ page }) => {
    const words = [bot, other];
    await open(page, theme, width, [
      { id: 1, groupId: group.id, sender: null, text: 'Wer packt was?', attachments: [], reactions: [], at: Date.now() - 9000 },
      { id: 2, groupId: group.id, sender: words[0].id, text: 'Ich nehme die **Küche**.', replyTo: 1, attachments: [], reactions: [], at: Date.now() - 8000 },
      { id: 3, groupId: group.id, sender: words[1].id, text: TABLE, attachments: [], reactions: [], at: Date.now() - 7000 },
    ], { hash: `#group=${group.id}`, path: `/api/groups/${group.id}/messages` });
    await expect(page.locator('#chatColumn')).toContainText('Küche');
    await check(page, `${at}-gruppe`);
    const files = [];
    for (const one of [{ name: 'notiz.md', type: 'text/markdown', data: Buffer.from(`${TEXT}\n\n${TABLE}\n\n${CODE}`) }, { name: 'spiel.py', type: 'text/x-python', data: Buffer.from(CODE.replace(/```\w*\n?/g, '')) }, { name: 'nachricht.txt', type: 'text/plain', data: Buffer.from(COPY) }, { name: 'liste.csv', type: 'text/csv', data: Buffer.from(`Name;Preis;Ort\nZelt;59,99 €;Keller\n`) }, media('bild.png', 'image/png')]) files.push(await upload(page, one));
    await page.goto('about:blank');
    for (const [n, name] of ['md', 'py', 'txt', 'csv', 'bild'].entries()) {
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await open(page, theme, width, [row(1, { text: 'Hier.', attachments: [files[n]] })]);
      await page.reload();
      await page.locator('#chatColumn :is(.chat-doc, .chat-media)').first().click();
      await expect(page.locator('.fp-dialog')).toBeVisible();
      await page.waitForLoadState('networkidle');
      await check(page, `${at}-vorschau-${name}`);
    }
  });

  test(`${at}: settings`, async ({ page }) => {
    await page.addInitScript(() => { window.__TAURI__ = { core: { invoke: async command => {
      if (command === 'dictation_state') return { supported: true, state: 'ready', progress: null, error: null, apple: { state: 'ready', error: null, active: false }, models: [
        { id: 'a', name: 'Parakeet Ultra', by: 'Moondream', base: 'NVIDIA', size: 740363168, languages: '25 Sprachen', text: 'Schnell und genau.', recommended: true, license: 'CC BY 4.0', licenseUrl: 'https://x.invalid', url: 'https://x.invalid', state: 'ready', loaded: 0, free: 48e9, fits: true, active: true, error: null },
        { id: 'b', name: 'Canary 180M Flash', by: 'NVIDIA', size: 218447648, languages: 'Deutsch und Englisch', text: 'Klein und sehr schnell.', license: 'CC BY 4.0', licenseUrl: 'https://x.invalid', url: 'https://x.invalid', state: 'loading', loaded: 9e7, free: 48e9, fits: true, active: false, error: null },
        { id: 'c', name: 'Cohere Transcribe', by: 'Cohere', size: 2352361856, languages: '14 Sprachen', text: 'Am genauesten.', license: 'Apache 2.0', licenseUrl: 'https://x.invalid', url: 'https://x.invalid', state: 'absent', loaded: 0, free: 1e9, fits: false, active: false, error: null }] };
      if (command === 'permission_status') return { screen: true, input: true };
      return null; } } }; });
    await page.request.put('/api/settings', { data: { dictationOn: 'mac' } });
    await open(page, theme, width, [row(1, { text: 'Hallo.' })], { height: 1100 });
    for (const name of ['general', 'profile', 'knowledge', 'skills', 'programs', 'providers', 'usage', 'workspace', 'dictation', 'security', 'vault']) {
      await page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);
      await expect(page.locator('#settingsContent')).toBeVisible();
      await page.waitForTimeout(500);
      await check(page, `${at}-einstellungen-${name}`);
      if (name === 'workspace') await expect(page.locator('#settingsContent .st-text > b').first()).toHaveCSS('hyphens', 'auto');
    }
  });
}
