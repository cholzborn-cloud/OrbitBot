import { expect, test } from '@playwright/test';

// The second click of a double click must never act on a button that was not there for the first one:
// a card that redraws itself, or a dialog that opens, puts a new button under the pointer.

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  bot = await (await request.post('/api/bots', { data: { name: 'Doppel', harness: 'claude' } })).json();
});
test.afterAll(async ({ request }) => { if (bot) await request.delete(`/api/bots/${bot.id}`); });

const at = id => ({ id, botId: bot.id, role: 'bot', text: '', error: false, attachments: [], reactions: [], createdAt: Date.now() - 100000 + id });
const question = (id, text, options) => ({ ...at(id), card: { kind: 'question', question: text, options, allowSkip: true } });

test('question card: a double click on "Weiter" goes one step, the yes/no question stays open', async ({ page }) => {
  const history = Array.from({ length: 40 }, (_, i) => ({ ...at(930000 + i), text: `Zeile ${i}` }));
  const messages = [...history, question(930101, 'Welcher Tag?', ['Montag', 'Dienstag']), question(930102, 'Welche Zeit?', ['Früh', 'Spät']), question(930103, 'Wirklich stornieren?', [])];
  const sent = [];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    if (route.request().method() !== 'POST') return route.fulfill({ json: messages });
    sent.push(route.request().postDataJSON());
    return route.fulfill({ json: { ...at(930200), role: 'user', text: 'ok' } });
  });
  await page.goto(`/#bot=${bot.id}`);
  const card = page.locator('#chatColumn [data-question-group]');
  await card.getByRole('radio', { name: 'Montag' }).click();
  await card.getByRole('button', { name: 'Weiter' }).click();
  await card.getByRole('radio', { name: 'Früh' }).click();
  await page.waitForTimeout(700); // the pick is not part of the double click
  // Near its right end: there "Ja" stands once the next question is drawn.
  const go = card.getByRole('button', { name: 'Weiter' }), box = await go.boundingBox();
  await go.dblclick({ position: { x: box.width - 12, y: box.height / 2 } });
  await expect(card).toContainText('Wirklich stornieren?');
  await page.waitForTimeout(500);
  expect(sent).toEqual([]);
  await expect(card.getByRole('button', { name: 'Ja' })).toBeVisible();
  await card.getByRole('button', { name: 'Ja' }).click(); // an own click answers it
  await expect.poll(() => sent.length).toBe(1);
});

test('dialog and replaced buttons: the second click does nothing, a held Enter neither', async ({ page }) => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  // Stand-ins built from the shared pieces: a button that a click replaces by the next one, and one that opens a question.
  await page.evaluate(async () => {
    const { button, confirmDialog } = await import('/assets/core/ui.js');
    const host = document.createElement('div');
    host.id = 'stand';
    host.style.cssText = 'position:fixed;inset:auto;left:50%;top:50%;transform:translate(-50%,-50%);z-index:50';
    window.taken = [];
    const next = step => host.replaceChildren(button({ text: `Schritt ${step}`, onClick: () => { window.taken.push(step); next(step + 1); } }));
    next(1);
    document.body.append(host);
    window.ask = () => host.replaceChildren(button({ text: 'Löschen', onClick: () => confirmDialog({ title: 'Löschen?', confirm: 'Ja, löschen', danger: true }).then(yes => window.taken.push(yes)) }));
  });
  await page.getByRole('button', { name: 'Schritt 1' }).dblclick();
  await expect(page.getByRole('button', { name: 'Schritt 2' })).toBeVisible();
  expect(await page.evaluate(() => window.taken)).toEqual([1]);

  await page.getByRole('button', { name: 'Schritt 2' }).focus();
  await page.evaluate(() => {
    const host = document.querySelector('#stand');
    new MutationObserver(() => host.querySelector('button')?.focus()).observe(host, { childList: true });
  });
  await page.keyboard.down('Enter');
  await page.keyboard.down('Enter'); // the key repeats while it is held
  await page.keyboard.up('Enter');
  expect(await page.evaluate(() => window.taken)).toEqual([1, 2]);

  // Put the dialog's confirm button right under the opener, then double click.
  await page.evaluate(() => { window.taken = []; window.ask(); });
  await page.getByRole('button', { name: 'Löschen' }).click();
  const yes = await page.getByRole('button', { name: 'Ja, löschen' }).boundingBox();
  await page.keyboard.press('Escape');
  await page.evaluate(({ x, y }) => {
    window.taken = [];
    Object.assign(document.querySelector('#stand').style, { left: `${x}px`, top: `${y}px` });
  }, { x: yes.x + yes.width / 2, y: yes.y + yes.height / 2 });
  await page.waitForTimeout(700);
  await page.mouse.dblclick(yes.x + yes.width / 2, yes.y + yes.height / 2);
  await expect(page.getByRole('alertdialog')).toBeVisible();
  await page.waitForTimeout(300);
  expect(await page.evaluate(() => window.taken)).toEqual([]);
  await page.getByRole('button', { name: 'Ja, löschen' }).click();
  await expect.poll(() => page.evaluate(() => window.taken)).toEqual([true]);
});
