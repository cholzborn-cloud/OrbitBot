// Plays a real person in the web UI of a separate TEST instance with real models: opens the app, clicks in
// the sidebar, types letter by letter, clicks through question cards. The API is only read, to check the result.
//
//   ORBITBOT_TEST_URL=http://127.0.0.1:7421 node my-scenario.mjs   (import { start } from './user.mjs')
import { mkdirSync } from 'node:fs';
import { chromium } from '@playwright/test';

const url = process.env.ORBITBOT_TEST_URL;
if (!url || url.includes(':7420')) throw new Error('Set ORBITBOT_TEST_URL to a test instance, never port 7420 (the real OrbitBot).');
// The instance's AUTH_PASSWORD or its login key (DATA_DIR/login.key).
const password = process.env.ORBITBOT_TEST_PASSWORD || '';
const headers = { authorization: `Basic ${Buffer.from(`orbi:${password}`).toString('base64')}` };
const out = process.env.OUT || './live-user';
mkdirSync(out, { recursive: true });

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
/** Reads the API. An SSH tunnel may drop for a moment: try for a minute. */
export async function get(path) {
  for (let tries = 0; ; tries++) {
    try { return await (await fetch(`${url}/api/${path}`, { headers })).json(); } catch (error) { if (tries > 20) throw error; await sleep(3000); }
  }
}

export async function start() {
  const browser = await chromium.launch({ args: ['--mute-audio'] });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, locale: 'de-DE', httpCredentials: { username: 'orbi', password } });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => message.type() === 'error' && errors.push(message.text()));
  await page.goto(url);
  await page.waitForTimeout(1500);
  const shot = name => page.screenshot({ path: `${out}/${name}.png` });

  /** Opens a direct or group chat by a click on its name in the sidebar. */
  async function open(name) {
    const row = page.locator('#sbPins [data-flip-text], #sbPins .sb-name, #sbList .sb-txt b').filter({ hasText: new RegExp(`^${name}$`) }).first();
    await row.click({ timeout: 10000 });
    await page.locator('#chatName', { hasText: name }).waitFor({ timeout: 10000 });
  }
  /** Types like a person and sends with Enter. `@Name` picks stay plain text: people type them, too. */
  async function say(text) {
    await page.locator('#chatInput').click();
    const lines = text.split('\n');
    for (const [n, line] of lines.entries()) {
      if (n) await page.keyboard.press('Shift+Enter');
      await page.keyboard.type(line, { delay: 12 });
    }
    await page.keyboard.press('Escape'); // closes an open @ list
    await page.locator('#chatSend').click();
  }
  /** Clicks through the open question card: the first option, or `pick(title, options)` → index or text. */
  async function answerCards(pick = () => 0) {
    const cards = page.locator('#chatFeed .approval-card[data-approval-card]:not([data-sent])');
    const log = [];
    for (let guard = 0; guard < 30 && await cards.count(); guard++) {
      const card = cards.last();
      const title = (await card.locator('.approval-card__title').textContent()).trim();
      const options = await card.locator('.approval-card__option-label').allInnerTexts();
      const choice = pick(title, options);
      log.push({ title, options, choice });
      if (typeof choice === 'string') {
        await card.locator('.approval-card__custom-input').click();
        await page.keyboard.type(choice, { delay: 12 });
      } else if (options.length) await card.locator('.approval-card__option-content').nth(choice).click();
      await card.locator('.approval-card__continue').click();
      await page.waitForTimeout(700);
    }
    return log;
  }
  return { page, browser, errors, shot, open, say, answerCards };
}

/** Waits until no Orbi works, no turn waits in a group and no delegation is open. Seconds, or -1 after `limit`. */
export async function settle(limit = 900, names = null) {
  const begin = Date.now();
  let quiet = 0;
  while (Date.now() - begin < limit * 1000) {
    const [bots, groups, jobs] = await Promise.all([get('bots'), get('groups'), get('delegations?limit=1000')]);
    const mine = bots.filter(bot => !names || names.includes(bot.name)), ids = new Set(mine.map(bot => bot.id));
    const busy = mine.some(bot => bot.working)
      || groups.some(group => group.waiting?.some(item => ids.has(item.id ?? item)))
      || jobs.some(job => ['queued', 'running'].includes(job.status) && (ids.has(job.fromBot) || ids.has(job.toBot)));
    quiet = busy ? 0 : quiet + 1;
    if (quiet >= 3) return Math.round((Date.now() - begin) / 1000);
    await sleep(3000);
  }
  return -1;
}

const PATH_ONLY = /\.(pdf|docx|xlsx|pptx|png|jpg|svg|gif|mp4|csv|html)\b/i;
/** What a person would complain about in the bubbles of the Orbis. */
export function faults(messages) {
  const bubbles = messages.filter(message => (message.role ? message.role === 'bot' : message.sender) && message.text && !message.card);
  const found = [];
  for (const [n, { id, text }] of bubbles.entries()) {
    const prose = text.replace(/```[\s\S]*?```|`[^`]*`|\[[^\]]*\]\([^)]*\)|https?:\S+/g, '');
    if (/\?\s*$/.test(prose.trim())) found.push([id, 'question outside a card']);
    if (/^\s*\[[^\]]{1,30}\]:/.test(text)) found.push([id, '[Name]: prefix']);
    if (/botctl|tool_use|check-tool|exit code|Traceback|\bstderr\b/i.test(text)) found.push([id, 'tool talk']);
    if (/<message_|<untrusted|function_call|<tool/i.test(text)) found.push([id, 'raw markup']);
    if (bubbles[n - 1]?.text === text) found.push([id, 'same bubble twice']);
    if (PATH_ONLY.test(text) && /datei:/.test(text) && !messages.some(message => message.attachments?.length)) found.push([id, 'file named but never sent']);
  }
  return found;
}
