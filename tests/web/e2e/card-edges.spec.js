import { expect, test } from '@playwright/test';

/** What lines up: the parts of the cards in a chat, the settings on a narrow window, the bar of the setup. */
const NAME = `${'Donaudampfschifffahrtsgesellschaftskapitän'.repeat(3)}.pdf`;
const file = (id, name, mediaType) => ({ id, name, mediaType, size: 1200 });
const approval = (id, status) => ({ kind: 'approval', approvalId: id, reason: 'nachricht', label: 'Nachricht senden', status, text: 'Schickt Anna eine Nachricht.' });
const box = locator => locator.evaluate(node => { const { left, right, top } = node.getBoundingClientRect(); return { left, right, top }; });
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);

test.use({ locale: 'de-DE', reducedMotion: 'reduce' });
test.beforeEach(async ({ request }) => { await request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de', theme: 'light' } }); });

async function chat(page, messages) {
  const [bot] = await (await page.request.get('/api/bots')).json();
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => (route.request().method() === 'GET'
    ? route.fulfill({ json: messages.map((message, at) => ({ id: at + 1, botId: bot.id, role: 'bot', text: '', status: 'done', createdAt: Date.now() - 60_000, ...message })) })
    : route.continue()));
  await page.route(/\/api\/attachments\//, route => route.fulfill({ status: 404, json: { error: 'not found' } }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

test('file cards: the download button stays inside, pictures stand in one line, a file that says nothing shows its kind', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 900 });
  await chat(page, [{ text: 'Hier.', attachments: [file('a', NAME, 'application/pdf'), file('b', 'liste.csv', 'text/csv'), file('c', 'musik.mp3', 'audio/mpeg')] }]);
  const lines = page.locator('.chat-doc-line');
  await expect(lines).toHaveCount(2);
  for (const line of await lines.all()) {
    const card = await box(line.locator('.chat-card')), save = await box(line.locator('.chat-doc-save'));
    expect(card.right - save.right).toBeCloseTo(12, 0);
  }
  const document = await box(lines.last().locator('.chat-doc-preview')), audio = await box(page.locator('.chat-player.audio .cp-head > :first-child'));
  expect(audio.left).toBeCloseTo(document.left, 0);
  await expect(lines.last().locator('pre[data-snippet]')).toBeHidden();
  await expect(lines.last().locator('.fp-card-icon')).toBeVisible();
});

test('a decided approval ends where the buttons of an open one end', async ({ page }) => {
  await chat(page, [{ card: approval(1, 'pending'), role: 'card' }, { card: approval(2, 'allowed'), role: 'card' }]);
  const open = page.locator('.chat-approval:not(.done)'), done = page.locator('.chat-approval.done');
  const edge = async (card, part) => (await box(card)).right - (await box(card.locator(part).last())).right;
  const padding = await done.locator('.chat-result').evaluate(node => parseFloat(getComputedStyle(node).paddingRight));
  expect(await edge(done, '.chat-result') + padding).toBeCloseTo(await edge(open, '.approval-card__footer button'), 0);
});

test('Nutzung: every heading starts at the same edge and keeps its distance', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  await page.route(/\/api\/usage\?/, async route => {
    const response = await route.fetch();
    return route.fulfill({ response, json: { ...await response.json(), runs: [{ botId: bot.id, harness: 'codex', startedAt: Date.now(), costUsd: null }] } });
  });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await settings(page, 'usage');
  await expect(page.locator('#settingsContent [data-anchor="limits"]')).toBeVisible();
  const sections = await page.locator('#settingsContent > .st-section').evaluateAll(all => all.map(node => {
    const { top, bottom } = node.getBoundingClientRect(), heading = node.querySelector('h2');
    return { top, bottom, left: heading && heading.getBoundingClientRect().left + parseFloat(getComputedStyle(heading).paddingLeft) };
  }));
  expect(new Set(sections.map(section => section.left).filter(left => left !== null)).size).toBe(1);
  for (const [at, section] of sections.entries()) if (at) expect(section.top - sections[at - 1].bottom).toBeGreaterThanOrEqual(20);
});

test('Profil on a narrow window: the fields reach from edge to edge like the text above them', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await settings(page, 'profile');
  const row = page.locator('#settingsContent .st-row', { has: page.locator('.st-end > .field') }).first();
  await expect(row).toBeVisible();
  const words = await box(row.locator('.st-text')), field = await box(row.locator('.field'));
  expect(field.top).toBeGreaterThan(words.top);
  expect(field.left).toBeCloseTo(words.left, 0);
  await expect(row.locator('.field')).toHaveCSS('text-align', 'start');
});

test('a hit in an area of an Orbi names the area whole on a narrow window, and every title starts at the same edge', async ({ page, request }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const bot = await (await request.post('/api/bots', { data: { name: 'Orbi mit einem sehr langen Namen 40 Zeichen' } })).json();
  try {
    await page.goto('/');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.locator('#openSearch').click();
    await page.locator('.command__container input').fill('orbi mit einem');
    const areas = page.locator('.search-area');
    await expect(areas.first()).toBeVisible();
    // In one look: the list is drawn anew while its hits come in.
    expect(await areas.evaluateAll(all => all.map(area => {
      const last = area.lastElementChild;
      return last.scrollWidth <= last.clientWidth + 1 && last.getBoundingClientRect().right <= area.closest('.command__container').getBoundingClientRect().right;
    }))).not.toContain(false);
    const lefts = await page.locator('.search-hit-copy').evaluateAll(all => all.map(node => Math.round(node.getBoundingClientRect().left)));
    expect(lefts.length).toBeGreaterThan(1);
    expect(new Set(lefts).size).toBe(1);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('the empty field of a chat with a long name shows its hint whole on a narrow window', async ({ page, request }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const bot = await (await request.post('/api/bots', { data: { name: 'Orbi mit einem sehr langen Namen 40 Zeichen' } })).json();
  try {
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('#chatInput')).toHaveAttribute('placeholder', /^Nachricht an Orbi.*…$/);
    const { words, room } = await page.locator('#chatInput').evaluate(field => {
      const style = getComputedStyle(field), pen = document.createElement('canvas').getContext('2d');
      pen.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
      return { words: pen.measureText(field.placeholder).width, room: field.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) };
    });
    expect(words).toBeLessThanOrEqual(room);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('a PDF that is gone says so, instead of showing the answer of the server', async ({ page }) => {
  await chat(page, [{ text: 'Hier.', attachments: [file('weg', 'vertrag.pdf', 'application/pdf')] }]);
  await page.locator('.chat-doc-line .chat-card').click();
  await expect(page.getByText('Die Datei wurde nicht geladen.')).toBeVisible();
  await expect(page.locator('.chat-preview iframe')).toHaveCount(0);
});

test('nothing scrolls the window sideways to the closed panel', async ({ page }) => {
  await chat(page, [{ text: 'Hier.' }]);
  await page.locator('.app').evaluate(node => { node.scrollLeft = 300; });
  await expect.poll(() => page.locator('.app').evaluate(node => node.scrollLeft)).toBe(0);
});

test('the tick of the picked entry is easy to see on the dark menu', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.request.put('/api/settings', { data: { theme: 'dark' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await settings(page, 'general');
  await page.locator('#settingsContent button[aria-haspopup="listbox"]').first().click();
  const tick = page.locator('.popover .list-box-item__indicator').filter({ visible: true }).first();
  await expect(tick).toBeVisible();
  const contrast = await tick.evaluate(node => {
    const pen = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
    const light = colour => {
      pen.fillStyle = colour; pen.fillRect(0, 0, 1, 1);
      return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3).map(c => c / 255).map(c => (c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4)).reduce((sum, c, at) => sum + c * [.2126, .7152, .0722][at], 0);
    };
    return (light(getComputedStyle(node).color) + .05) / (light(getComputedStyle(node.closest('.popover')).backgroundColor) + .05);
  });
  expect(contrast).toBeGreaterThanOrEqual(4.5);
});

test('the window of a place: its picture has the same rim on three sides, the X stays in reach', async ({ page }) => {
  const place = name => ({ name, image: 'attachment:bild', open: true, kind: 'Essen & Trinken', address: 'Calçada do Forte 22', rating: 4.8 });
  await chat(page, [{ text: 'Zwei Orte.', card: { kind: 'block', v: 1, rev: 1, type: 'places', items: [place('Taberna Sal Grosso'), place('Miradouro da Graça')] } }]);
  await page.route(/\/api\/attachments\/bild/, route => route.fulfill({ contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"><rect width="600" height="400" fill="teal"/></svg>' }));
  await page.reload();
  await page.locator('.blk-place').first().click();
  const dialog = page.locator('.modal.open .dialog'), stage = dialog.locator('.blk-gal__stage'), close = dialog.locator('.dialog-header .x');
  await expect(stage).toBeVisible();
  const frame = await box(dialog), picture = await box(stage);
  expect(picture.left - frame.left).toBeCloseTo(picture.top - frame.top, 0);
  expect(frame.right - picture.right).toBeCloseTo(picture.top - frame.top, 0);
  await page.setViewportSize({ width: 1024, height: 360 });
  await dialog.evaluate(node => { node.scrollTop = 150; });
  await expect(close).toBeInViewport({ ratio: 1 });
});

test('a draft for a messenger is titled with its name, and a sum never loses its € to the next line', async ({ page }) => {
  await chat(page, [
    { role: 'card', card: { kind: 'draft', status: 'draft', channel: 'whatsapp', recipients: ['Anna'], subject: '', body: 'Bis morgen!' } },
    { role: 'card', card: { ...approval(3, 'pending'), reason: 'geld', label: 'Kaufen', text: 'Kauft Laufschuhe für 109,95 €.' } },
  ]);
  await expect(page.locator('#chatColumn [data-message-id]').first()).toContainText('WhatsApp');
  expect(await page.locator('.chat-approval .fg-what').textContent()).toContain('109,95\u00a0€');
});

test('the open settings page stands out in the light list', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await settings(page, 'general');
  const entry = page.locator('.st-nav button[aria-current="page"]');
  await expect(entry).toHaveCSS('background-color', /^(rgb\(255, 255, 255\)|lab\(100 0 0\))$/);
});
