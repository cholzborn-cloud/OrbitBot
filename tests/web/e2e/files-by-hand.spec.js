import { expect, test } from '@playwright/test';

// Files as an impatient person handles them: beside the chat, cancelled, deleted meanwhile, in a format no browser plays.
let bot;
test.beforeEach(async ({ request, page }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  bot = await (await request.post('/api/bots', { data: { name: 'Ablage', harness: 'claude' } })).json();
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
});
test.afterEach(async ({ request }) => { await request.delete(`/api/bots/${bot.id}`); });
const text = (name, content = name) => ({ name, mimeType: 'text/plain', buffer: Buffer.from(content) });
const chip = (page, name) => page.locator('#chatAttachments .chat-attachment', { hasText: name });
const stored = async request => (await (await request.get(`/api/bots/${bot.id}/attachments`)).json()).map(file => file.name);

test('a file let go beside the chat does not open in place of the app', async ({ page }) => {
  const taken = (selector, kind) => page.evaluate(([selector, kind]) => {
    const dataTransfer = new DataTransfer();
    if (kind === 'file') dataTransfer.items.add(new File(['x'], 'a.txt')); else dataTransfer.setData('text/plain', 'x');
    return ['dragover', 'drop'].map(type => !document.querySelector(selector).dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer })));
  }, [selector, kind]);
  expect(await taken('#sbList', 'file')).toEqual([true, true]);
  expect(await taken('body', 'file')).toEqual([true, true]);
  expect(await taken('#sbList', 'text')).toEqual([false, false]);
  await expect(page.locator('#chatAttachments .chat-attachment')).toHaveCount(0);
  expect(await taken('#chatFeed', 'file')).toEqual([true, true]);
  await expect(chip(page, 'a.txt')).toBeVisible();
});

test('a file with a very long name is attached under a shorter one', async ({ page, request }) => {
  await page.locator('#chatFile').setInputFiles(text(`${'Protokoll '.repeat(22)}.txt`));
  await expect(chip(page, 'Protokoll')).not.toHaveAttribute('data-pending', 'true');
  await expect(chip(page, 'Protokoll')).not.toHaveAttribute('data-invalid', 'true');
  expect((await stored(request))[0]).toMatch(/^Protokoll .*….txt$/);
});

test('a waiting file that was deleted elsewhere says so', async ({ page, request }) => {
  await page.locator('#chatFile').setInputFiles(text('weg.txt'));
  await expect(chip(page, 'weg.txt')).not.toHaveAttribute('data-pending', 'true');
  const [file] = await (await request.get(`/api/bots/${bot.id}/attachments`)).json();
  await request.delete(`/api/attachments/${file.id}`);
  await expect(chip(page, 'weg.txt')).toContainText('Die Datei gibt es nicht mehr.');
});

test('a video, sound and picture this browser cannot show are file cards; a gone picture says so', async ({ page, request }) => {
  const ids = [];
  for (const [name, type] of [['alt.avi', 'video/x-msvideo'], ['ton.wma', 'audio/x-ms-wma'], ['kaputt.png', 'image/png'], ['geloescht.png', 'image/png']]) {
    const answer = await request.post(`/api/bots/${bot.id}/attachments?name=${name}`, { data: Buffer.from('kein Bild und kein Film'), headers: { 'content-type': type } });
    ids.push((await answer.json()).id);
  }
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Alte Dateien', attachments: ids } });
  await request.delete(`/api/attachments/${ids[3]}`);
  await page.reload();
  for (const name of ['alt.avi', 'ton.wma', 'kaputt.png']) await expect(page.locator('#chatColumn a.chat-doc', { hasText: name })).toBeVisible();
  await expect(page.locator('#chatColumn .chat-media[data-missing]')).toHaveText('Datei nicht geladen');
  await page.locator('#chatColumn a.chat-doc', { hasText: 'alt.avi' }).click();
  await expect(page.locator('.fp-dialog')).toContainText('Die Datei lässt sich hier nicht abspielen.');
});

test('a file sent in one window leaves the composer of the other, and stays with its message', async ({ page, request }) => {
  await page.locator('#chatFile').setInputFiles([text('eins.txt'), text('zwei.txt')]);
  await expect(chip(page, 'zwei.txt')).not.toHaveAttribute('data-pending', 'true');
  const other = await page.context().newPage();
  await other.goto(`/#bot=${bot.id}`);
  await expect(chip(other, 'eins.txt')).toBeVisible();
  await page.locator('#chatInput').fill('Zwei Dateien');
  await page.locator('#chatSend').click();
  await expect(other.locator('#chatColumn .chat-bubble', { hasText: 'Zwei Dateien' })).toBeVisible();
  await expect(other.locator('#chatAttachments .chat-attachment')).toHaveCount(0);
  expect((await stored(request)).sort()).toEqual(['eins.txt', 'zwei.txt']);
});

test('a file attached in one window reaches the other, which keeps it on reply, attach and send', async ({ page, request }) => {
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Worauf geantwortet wird' } });
  const other = await page.context().newPage();
  await other.goto(`/#bot=${bot.id}`);
  const asked = other.locator('#chatColumn .chat-bubble.user', { hasText: 'Worauf geantwortet wird' });
  await expect(asked).toBeVisible();
  await page.locator('#chatFile').setInputFiles(text('eins.txt'));
  await expect(chip(other, 'eins.txt')).toBeVisible();
  await asked.click({ button: 'right' });
  await other.getByRole('menuitem', { name: 'Antworten' }).click();
  await expect(other.locator('#chatReply.on')).toBeVisible();
  await expect(chip(page, 'eins.txt')).toBeVisible();
  await other.locator('#chatFile').setInputFiles(text('zwei.txt'));
  for (const tab of [page, other]) for (const name of ['eins.txt', 'zwei.txt']) await expect(chip(tab, name)).toBeVisible();
  await expect(chip(other, 'zwei.txt')).not.toHaveAttribute('data-pending', 'true');
  await other.locator('#chatInput').fill('Beide Dateien');
  await other.locator('#chatSend').click();
  for (const tab of [page, other]) await expect(tab.locator('#chatAttachments .chat-attachment')).toHaveCount(0);
  const messages = await (await request.get(`/api/bots/${bot.id}/messages`)).json();
  expect(messages.find(message => message.text === 'Beide Dateien').attachments.map(file => file.name).sort()).toEqual(['eins.txt', 'zwei.txt']);
});

test('the keyboard stays with the files after one is removed, then in the message box', async ({ page }) => {
  await page.locator('#chatFile').setInputFiles([text('eins.txt'), text('zwei.txt')]);
  await expect(chip(page, 'zwei.txt')).not.toHaveAttribute('data-pending', 'true');
  await chip(page, 'eins.txt').getByRole('button').focus();
  await page.keyboard.press('Enter');
  await expect(chip(page, 'zwei.txt').getByRole('button')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.locator('#chatInput')).toBeFocused();
});
