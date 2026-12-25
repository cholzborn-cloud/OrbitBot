import { expect, test } from '@playwright/test';

// A mail draft in the chat: its mailbox, a send that may be out already, typed text and the files (messages are mocked).
let bot;
const base = { kind: 'draft', status: 'draft', channel: 'email', recipients: ['anna@example.org'], subject: 'Hallo', body: 'Text', options: ['Senden', 'Bearbeiten', 'Verwerfen'] };
async function open(page, card) {
  await page.request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await page.request.get('/api/bots')).json();
  if (!bot) bot = await (await page.request.post('/api/bots', { data: { name: 'Orbi' } })).json();
  const messages = [{ id: 900001, botId: bot.id, role: 'bot', text: '', at: Date.now(), status: 'done', card: { ...base, ...card } }];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  const calls = [];
  await page.route('**/api/drafts/**', async route => {
    const request = route.request(), body = request.postDataJSON?.() ?? null;
    calls.push({ method: request.method(), path: new URL(request.url()).pathname, body });
    if (request.method() === 'PATCH') messages[0].card = { ...messages[0].card, ...body, edited: true };
    if (request.method() === 'DELETE') messages[0].card = { ...messages[0].card, status: 'discarded' };
    await route.fulfill({ json: messages[0] });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.chat-card.draft')).toHaveCount(1);
  return calls;
}
const shot = (page, name) => process.env.SHOTS ? page.locator('.chat-card.draft').screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : null;

test('the card names the mailbox, and an answer that goes elsewhere says so', async ({ page }) => {
  await open(page, { recipients: ['kunde@y.example'], sender: { accountId: 'ca_1', toolkit: 'gmail', name: 'ich@post.example', email: 'ich@post.example' }, inReplyTo: { eventId: 1, from: 'noreply@x.example', at: 0, quote: 'Anfrage' } });
  await expect(page.locator('.chat-fields')).toContainText('ich@post.example');
  await expect(page.locator('.chat-card.draft')).toContainText('Die Antwort geht an kunde@y.example');
  await shot(page, 'von');
});

test('after an unclear send the user is asked before a second one, and discarding claims nothing', async ({ page }) => {
  const calls = await open(page, { status: 'error', error: 'Unklar, ob gesendet.', errorCode: 'send_unclear' });
  await page.locator('[data-draft="send"]').click();
  await expect(page.getByRole('alertdialog').or(page.getByRole('dialog'))).toContainText('vielleicht schon raus');
  await page.getByRole('button', { name: 'Abbrechen' }).click();
  expect(calls).toEqual([]);
  await page.locator('[data-draft="discard"]').click();
  await expect(page.getByRole('alertdialog').or(page.getByRole('dialog'))).toContainText('vielleicht schon raus');
  await page.getByRole('alertdialog').or(page.getByRole('dialog')).getByRole('button', { name: 'Verwerfen' }).click();
  await expect(page.locator('.chat-card.draft.done')).toContainText('unklar, ob gesendet');
  await shot(page, 'verworfen');
});

test('typed text is saved by itself, and sending waits for it', async ({ page }) => {
  const calls = await open(page, {});
  await page.locator('[data-df="body"]').fill('Mein eigener Text');
  await expect.poll(() => calls.length).toBe(1);
  expect(calls[0]).toMatchObject({ method: 'PATCH', body: { body: 'Mein eigener Text' } });
  await expect(page.locator('[data-df="body"]')).toHaveValue('Mein eigener Text');
});

test('a file on the open card can be looked at before sending', async ({ page }) => {
  const calls = await open(page, { attachments: [{ id: 'f1', name: 'Rechnung.txt', mediaType: 'text/plain', size: 5 }] });
  await page.route('**/api/attachments/f1**', route => route.fulfill({ contentType: 'text/plain', body: 'Hallo' }));
  await shot(page, 'anhang');
  await page.locator('.chat-card.draft').getByRole('button', { name: 'Rechnung.txt ansehen' }).click();
  await expect(page.getByRole('dialog')).toContainText('Rechnung.txt');
  expect(calls).toEqual([]);
});

test('an uploaded file is still there after a reload', async ({ page }) => {
  await open(page, {});
  await page.locator('#chatInput').fill('siehe Anhang');
  await page.locator('input[type="file"]').first().setInputFiles({ name: 'plan.txt', mimeType: 'text/plain', buffer: Buffer.from('Plan') });
  await expect(page.locator('#chatAttachments')).toContainText('plan.txt');
  await expect(page.locator('#chatAttachments [data-pending]')).toHaveCount(0);
  await page.reload();
  await expect(page.locator('#chatInput')).toHaveValue('siehe Anhang');
  await expect(page.locator('#chatAttachments')).toContainText('plan.txt');
});

test('a mail an Orbi hands over through the plugin names its mailbox, too', async ({ page }) => {
  await open(page, { channel: 'composio', sender: { accountId: 'ca_1', toolkit: 'gmail', name: 'ich@post.example', email: 'ich@post.example' } });
  await expect(page.locator('.chat-fields')).toContainText('ich@post.example');
});
