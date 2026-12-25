import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// The batch approval card (ADR 34) against the real server: one card, answered once, by keyboard,
// on a phone width, in two windows, in German and English.

test.describe.configure({ mode: 'serial' });

let bot, before;
test.beforeAll(async ({ request }) => {
  before = await (await request.get('/api/settings')).json();
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  [bot] = await (await request.get('/api/bots')).json();
  expect((await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: 'ask' } })).ok()).toBe(true);
});
test.afterAll(async ({ request }) => {
  await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: 'auto' } });
  await request.put('/api/settings', { data: { language: before.language || 'de' } });
});

const script = body => `${orbiCall('approve/batch', body)}\necho END`;
const open = async page => {
  await page.setViewportSize({ width: 375, height: 760 });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
};
const lastCard = page => page.locator('#chatColumn .batch-card').last();
/** The card stays inside the phone's width, with nothing cut off to the side. */
const fits = page => lastCard(page).evaluate(card => {
  const box = card.getBoundingClientRect();
  return box.left >= 0 && box.right <= window.innerWidth + 0.5 && card.scrollWidth <= card.clientWidth + 1;
});

const items = [
  { approve: { reason: 'loeschen', text: 'Den Ordner ~/Projekte/ein-sehr-langer-ordnername-zum-umbrechen/alt endgültig löschen' }, why: 'Der Ordner ist doppelt.' },
  { approve: { reason: 'veroeffentlichen', text: 'Die Seite für alle veröffentlichen' } },
  { shell: 'rm -rf alte-exporte-vom-letzten-jahr', cwd: '/srv/daten', why: 'Die Exporte sind alt.' },
];
const questions = [{ question: 'Welcher Tag?', options: ['Montag', 'Dienstag'], allowSkip: false }];

/** Dark screenshots at both widths, only when BATCH_SHOTS names a folder. */
async function shot(page, info, name) {
  if (!process.env.BATCH_SHOTS) return;
  await page.emulateMedia({ colorScheme: 'dark' });
  for (const [width, size] of [[375, '375'], [1280, 'wide']]) {
    await page.setViewportSize({ width, height: 760 });
    await lastCard(page).scrollIntoViewIfNeeded();
    await page.screenshot({ path: `${process.env.BATCH_SHOTS}/${info.project.name}-${name}-${size}.png` });
  }
  await page.setViewportSize({ width: 375, height: 760 });
}

test('German, 375 px, keyboard only: one card, ticks, a question, one answer, both windows', async ({ page, context, request }, info) => {
  const run = runAsOrbi(request, script({ items, questions }));
  await open(page);
  const card = lastCard(page);
  await expect(card.locator('[data-bc="allow"]')).toBeDisabled({ timeout: 25000 }); // a required question is open
  await expect(card.locator('[data-bc="item"]')).toHaveCount(3);
  await expect(card.locator('[data-bc="allow"]')).toHaveText('Noch 1 Frage offen');
  expect(await fits(page)).toBe(true);
  const other = await context.newPage();
  await open(other);
  await expect(lastCard(other).locator('[data-bc="allow"]')).toBeVisible();

  const tick = card.locator('[data-bc="item"]').nth(1);
  await tick.focus();
  await page.keyboard.press('Space');
  await expect(tick).not.toBeChecked();
  await expect(tick).toBeFocused();
  const day = card.locator('[data-bc="pick"]').first();
  await day.focus();
  await page.keyboard.press('Space');
  await expect(day).toBeChecked();
  const allow = card.locator('[data-bc="allow"]');
  await expect(allow).toHaveText('2 von 3 erlauben');
  await expect(card.locator('.batch-card__item').nth(2)).toContainText('Ordner: /srv/daten');
  await expect(card.locator('.batch-card__code').first()).toBeVisible(); // what deletes is unfolded
  expect(await fits(page)).toBe(true);
  await page.screenshot({ path: info.outputPath('open-de-375.png') });
  await shot(page, info, 'open-de');
  await allow.focus();
  await page.keyboard.press('Enter'); // Enter never sends
  await page.waitForTimeout(500);
  await expect(allow).toBeEnabled();
  await page.keyboard.press('Space');
  for (const window of [page, other]) {
    await expect(lastCard(window).locator('.batch-card__result')).toHaveText('2 von 3 erlaubt');
    await expect(lastCard(window).locator('[data-bc="allow"]')).toHaveCount(0);
  }
  expect(await fits(page)).toBe(true);
  await shot(page, info, 'decided-de');
  const out = await run;
  expect(out).toContain('"status":"partly"');
  expect(out).toContain('Montag');
  await page.reload();
  await expect(lastCard(page).locator('.batch-card__result')).toHaveText('2 von 3 erlaubt');
  await other.close();
});

test('a redraw keeps each item\'s own details and the caret of a half-typed answer', async ({ page, request }) => {
  const run = runAsOrbi(request, script({
    items: [{ shell: 'rm -rf bilder-alt', cwd: '/srv/daten', why: 'Die Bilder sind alt.' }, { shell: 'rm -rf texte-alt', cwd: '/srv/daten', why: 'Die Texte sind alt.' }],
    questions: [{ question: 'Welcher Tag?', options: ['Montag', 'Dienstag'] }],
  }));
  await open(page);
  const card = lastCard(page), codes = card.locator('.batch-card__code');
  await expect(codes).toHaveCount(2, { timeout: 25000 });
  await card.locator('.batch-card__details > summary').first().click();
  await expect(codes.nth(0)).toBeHidden();
  const answer = card.locator('[data-bc="custom"]');
  await answer.pressSequentially('am Sonntag');
  for (let i = 0; i < 7; i++) await page.keyboard.press('ArrowLeft');
  // Something else in the app redraws the chat.
  await answer.evaluate(element => { element.dataset.old = '1'; });
  const { name } = bot;
  await request.patch(`/api/bots/${bot.id}`, { data: { name: `${name} neu` } });
  await expect(card.locator('[data-bc="custom"]:not([data-old])')).toBeFocused();
  await page.keyboard.type('X');
  await expect(answer).toHaveValue('am XSonntag');
  await expect(codes.nth(0)).toBeHidden();
  await expect(codes.nth(1)).toBeVisible(); // the command of the other deletion stays in sight
  await request.patch(`/api/bots/${bot.id}`, { data: { name } });
  await card.locator('[data-bc="deny"]').click();
  await run;
});

test('English: deny with the keyboard, the second window shows it', async ({ page, context, request }, info) => {
  await request.put('/api/settings', { data: { language: 'en' } });
  const run = runAsOrbi(request, script({ items: [
    { approve: { reason: 'loeschen', text: 'Delete the old copy of the page' }, why: 'A newer one exists.' },
    { approve: { reason: 'veroeffentlichen', text: 'Publish the page' } },
  ] }));
  await open(page);
  const card = lastCard(page);
  await expect(card.locator('[data-bc="allow"]')).toHaveText('Allow all 2', { timeout: 25000 });
  await expect(card.locator('.approval-card__title')).toContainText('needs your okay for 2 things');
  expect(await fits(page)).toBe(true);
  await shot(page, info, 'open-en');
  const other = await context.newPage();
  await open(other);
  await card.locator('[data-bc="deny"]').focus();
  await page.keyboard.press('Space');
  for (const window of [page, other]) await expect(lastCard(window).locator('.batch-card__result')).toHaveText('Denied');
  expect(await run).toContain('"status":"denied"');
  await other.close();
});

// A chosen answer of the card must not be taken for the answer of a question card: "Ablehnen" stays free.
test('after a chosen answer the card can still be denied', async ({ page, request }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await request.put('/api/settings', { data: { language: 'de' } });
  const run = runAsOrbi(request, script({ items: [{ approve: { reason: 'veroeffentlichen', text: 'Die Liste veröffentlichen' } }], questions }));
  await open(page);
  const card = lastCard(page), deny = card.locator('[data-bc="deny"]');
  await expect(card.locator('[data-bc="pick"]').first()).toBeVisible({ timeout: 25000 });
  await card.locator('.batch-card__choice').first().click();
  await expect(card.locator('[data-bc="pick"]').first()).toBeChecked();
  await expect(deny).toBeEnabled();
  expect(errors).toEqual([]);
  await deny.click();
  await expect(card.locator('.batch-card__result')).toHaveText('Abgelehnt');
  expect(await run).toContain('"status":"denied"');
});
