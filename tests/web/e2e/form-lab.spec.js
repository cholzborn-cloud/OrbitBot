import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { startLab } from '../fixtures/form-lab.mjs';

// The script the server runs in an Orbi's browser (`browser_form/forms.js`) against the form lab: does
// it find the right fields, and only those? Typing and sending is the server's part; its test with the
// real agent-browser is `browser_form/lab.rs`.
const FORMS = readFileSync(new URL('../../../crates/server/src/browser_form/forms.js', import.meta.url), 'utf8');
const ask = (frame, call) => frame.evaluate(`(() => { ${FORMS}\nreturn ${call}; })()`);

let lab;
test.beforeAll(async () => { lab = await startLab(); });
test.afterAll(async () => { await lab?.stop(); });

/** What every frame of the page answers. */
const all = (page, call) => Promise.all(page.frames().map(frame => ask(frame, call).catch(() => null))).then(list => list.filter(Boolean));

const LOGINS = {
  'one-page': { user: true, password: true, submit: true },
  'two-step': { user: true, password: false, submit: true },
  'two-step?step=2': { user: false, password: true, submit: true },
  'two-step-late': { user: true, password: false, submit: true },
  'no-hints': { user: true, password: true, submit: true },
  labels: { user: true, password: true, submit: true },
  shadow: { user: true, password: true, submit: true },
  'frame-same': { user: true, password: true, submit: true },
  'frame-cross': { user: true, password: true, submit: true },
  controlled: { user: true, password: true, submit: true, busy: true },
  cookies: { user: true, password: true, cookie: true },
  toggle: { user: true, password: true, submit: true },
  wrong: { user: true, password: true, error: false },
  'wrong?bad=1': { user: true, password: true, error: true },
  code: { user: true, password: true, otp: 0 },
  'code?step=2': { user: false, password: false, otp: 1, submit: true },
  'code-boxes?step=2': { user: false, password: false, otp: 6, submit: true },
  popup: { user: false, password: false, entry: true },
  'new-tab': { user: false, password: false, entry: true },
  badge: { user: true, password: true, captcha: false },
  captcha: { user: true, password: true, captcha: true },
  passkey: { user: false, password: false, passkey: true, entry: false },
  register: { user: true, password: true, submit: true },
};

test('every login shape is recognised', async ({ page }) => {
  for (const [shape, want] of Object.entries(LOGINS)) {
    await page.goto(`${lab.site}/login/${shape}`);
    const seen = await all(page, 'orbitForms.login()');
    const form = seen.find(look => look.user || look.password || look.otp) || seen[0];
    expect(Object.fromEntries(Object.keys(want).map(key => [key, form[key]])), shape).toEqual(want);
  }
});

test('a page behind the login has no form: neither its search nor its newsletter is one', async ({ page }) => {
  await page.goto(`${lab.site}/home/x`);
  const look = await ask(page.mainFrame(), 'orbitForms.login()');
  expect(look).toMatchObject({ user: false, password: false, otp: 0, signedIn: true });
});

test('the marked fields are the right ones, and a field gives no value away', async ({ page }) => {
  await page.goto(`${lab.site}/login/register`);
  await ask(page.mainFrame(), 'orbitForms.login()');
  await expect(page.locator('[data-orbitbot="user"]')).toHaveAttribute('autocomplete', 'username');
  await expect(page.locator('[data-orbitbot="password"]')).toHaveAttribute('autocomplete', 'current-password');
  await page.goto(`${lab.site}/login/toggle`);
  await ask(page.mainFrame(), 'orbitForms.login()');
  await expect(page.locator('[data-orbitbot="submit"]')).toHaveText('Anmelden');
  await page.goto(`${lab.site}/login/no-hints`);
  await ask(page.mainFrame(), 'orbitForms.login()');
  await expect(page.locator('[data-orbitbot="submit"]')).toHaveText('Einloggen');
  await page.locator('[data-orbitbot="password"]').fill('streng-geheim');
  expect(JSON.stringify(await ask(page.mainFrame(), 'orbitForms.login()'))).not.toContain('streng-geheim');
  await expect(ask(page.mainFrame(), 'orbitForms.focus("password", "https://boese.example")')).rejects.toThrow(/other page/);
});

const CARD = {
  plain: ['number', 'expiry MM/YY', 'cvc', 'holder'],
  'long-year': ['number', 'expiry MM/YYYY', 'cvc', 'holder'],
  'no-slash': ['number', 'expiry MMYY', 'cvc', 'holder'],
  selects: ['number', 'month list', 'year list', 'cvc', 'holder'],
  'two-fields': ['number', 'month', 'year', 'cvc', 'holder'],
  split: ['number0', 'number1', 'number2', 'number3', 'expiry MM/YY', 'cvc', 'holder'],
  format: ['number', 'expiry MM/YY', 'cvc', 'holder'],
  stripe: ['number', 'expiry MM/YY', 'cvc', 'holder'],
  'stripe-one': ['number', 'expiry MM/YY', 'cvc', 'holder', 'zip'],
  adyen: ['number', 'expiry MM/YY', 'cvc', 'holder'],
  mollie: ['number', 'expiry MM/YY', 'cvc', 'holder'],
  address: ['number', 'expiry MM/YY', 'cvc', 'holder', 'zip', 'city', 'street'],
};

test('every card form is recognised, with its total and its one pay button', async ({ page }) => {
  for (const [shape, want] of Object.entries(CARD)) {
    await page.goto(`${lab.site}/kasse/${shape}`);
    const seen = await all(page, 'orbitForms.pay()');
    const fields = seen.flatMap(look => look.fields).map(f => `${f.key}${f.select ? ' list' : ''}${f.format && f.key === 'expiry' ? ` ${f.format}` : ''}`);
    expect(fields.sort(), shape).toEqual([...want].sort());
    const main = seen.find(look => look.top);
    expect({ total: main.total?.replace(/[^\d,.]/g, '').replace('.', ','), currency: main.currency, submit: main.submit, unclear: main.unclear, threeDs: main.threeDs, captcha: main.captcha }, shape)
      .toEqual({ total: '12,90', currency: '€', submit: true, unclear: false, threeDs: false, captcha: false });
  }
});

test('the total comes with its currency, before or after the number', async ({ page }) => {
  await page.goto(`${lab.site}/kasse/plain`);
  for (const [text, currency] of [['Gesamtsumme: CHF 12.90', 'CHF'], ['Gesamtsumme: 12,90 CHF', 'CHF'], ['Order total: $12.90', '$'], ['Gesamtsumme: 12,90', null]]) {
    await page.evaluate(line => { document.body.innerHTML = `<p>${line}</p><button>Jetzt bezahlen</button>`; }, text);
    expect(await ask(page.mainFrame(), 'orbitForms.pay()'), text).toMatchObject({ currency });
  }
});

test('a card behind a choice, and boxes that must be ticked', async ({ page }) => {
  await page.goto(`${lab.site}/kasse/method`);
  expect(await ask(page.mainFrame(), 'orbitForms.pay()')).toMatchObject({ fields: [], method: true });
  await ask(page.mainFrame(), `orbitForms.hit("method", "${lab.site}")`);
  await expect.poll(async () => (await ask(page.mainFrame(), 'orbitForms.pay()')).fields.length).toBe(4);
  await page.goto(`${lab.site}/kasse/terms`);
  await ask(page.mainFrame(), 'orbitForms.pay()');
  expect(await ask(page.mainFrame(), 'orbitForms.blocked()')).toBe(true);
  await page.locator('[name=terms]').check();
  expect(await ask(page.mainFrame(), 'orbitForms.blocked()')).toBe(false);
});

test('month and year are picked from lists however the entries look', async ({ page }) => {
  await page.goto(`${lab.site}/kasse/selects`);
  await ask(page.mainFrame(), 'orbitForms.pay()');
  expect(await ask(page.mainFrame(), `orbitForms.choose("month", "${lab.site}", "03")`)).toBe(true);
  expect(await ask(page.mainFrame(), `orbitForms.choose("year", "${lab.site}", "30")`)).toBe(true);
  await expect(page.locator('[name=m]')).toHaveValue('3');
  await expect(page.locator('[name=y]')).toHaveValue('2030');
});

test('a field that ignores a set value takes it the second way, and is empty after the clean-up', async ({ page }) => {
  await page.goto(`${lab.site}/kasse/format`);
  await ask(page.mainFrame(), 'orbitForms.pay()');
  await ask(page.mainFrame(), `orbitForms.put("number", "${lab.site}", "4242424242424242")`);
  await expect(page.locator('#n')).toHaveValue('4242 4242 4242 4242');
  expect(await ask(page.mainFrame(), 'orbitForms.check("number", { digits: [16] })')).toEqual({ ok: true });
  expect((await ask(page.mainFrame(), 'orbitForms.pay()')).filled).toBe(true);
  await ask(page.mainFrame(), 'orbitForms.clear(["number", "expiry", "cvc"])');
  await expect(page.locator('#n')).toHaveValue('');
  expect((await ask(page.mainFrame(), 'orbitForms.pay()')).filled).toBe(false);
});

test('card values and a shown password are covered on the screen before they are typed', async ({ page }) => {
  const covered = name => page.locator(`[data-orbitbot="${name}"]`).evaluate(e => getComputedStyle(e).webkitTextSecurity === 'disc' || getComputedStyle(e).color === 'rgba(0, 0, 0, 0)');
  for (const [shape, names] of [['plain', ['number', 'expiry', 'cvc']], ['split', ['number0', 'number3', 'cvc']], ['selects', ['number', 'month', 'year']]]) {
    await page.goto(`${lab.site}/kasse/${shape}`);
    await ask(page.mainFrame(), 'orbitForms.pay()');
    for (const name of names) {
      expect(await covered(name)).toBe(false);
      await ask(page.mainFrame(), `orbitForms.focus("${name}", "${lab.site}")`);
      expect(await covered(name), `${shape} ${name}`).toBe(true);
    }
    // Whoever types there afterwards sees the own digits again.
    await ask(page.mainFrame(), `orbitForms.clear(${JSON.stringify(names)})`);
    for (const name of names) expect(await covered(name), `${shape} ${name} cleared`).toBe(false);
  }
  await page.goto(`${lab.site}/login/toggle`);
  await ask(page.mainFrame(), 'orbitForms.login()');
  await ask(page.mainFrame(), `orbitForms.focus("password", "${lab.site}")`);
  expect(await covered('password')).toBe(true);
});

test('a year field saying JJJJ wants four digits, and an expiry box is no number box', async ({ page }) => {
  await page.goto(`${lab.site}/kasse/plain`);
  await page.setContent(`<form>
    <div><input aria-label="Kartennummer 1" maxlength="4"><input aria-label="Kartennummer 2" maxlength="4"><input aria-label="Kartennummer 3" maxlength="4"><input aria-label="Kartennummer 4" maxlength="4"></div>
    <input aria-label="Gültig bis" placeholder="MM/JJ" maxlength="4">
    <button>Jetzt bezahlen</button></form>`);
  const boxes = await ask(page.mainFrame(), 'orbitForms.pay()');
  expect(boxes.fields.map(field => field.key)).toEqual(['number0', 'number1', 'number2', 'number3', 'expiry']);
  await page.setContent(`<form><input autocomplete="cc-number"><input autocomplete="cc-exp-month"><input autocomplete="cc-exp-year" placeholder="JJJJ"><input autocomplete="cc-csc"><button>Jetzt bezahlen</button></form>`);
  const year = (await ask(page.mainFrame(), 'orbitForms.pay()')).fields.find(field => field.key === 'year');
  expect(year.format).toBe('YYYY');
});
