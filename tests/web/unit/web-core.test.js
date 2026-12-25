import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { closeAllPopovers, openPopover } from '../../../crates/server/assets/core/popover.js';
import { openContextMenu } from '../../../crates/server/assets/core/context-menu.js';

const key = (target, k, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init }));
const live = selector => [...document.querySelectorAll(selector)].filter(p => !p.dataset.exiting && p.isConnected);

beforeAll(() => {
  document.documentElement.dataset.motion = 'reduce';
  const style = document.createElement('style');
  style.textContent = '.popover{position:fixed;width:220px}';
  document.head.append(style);
});
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; });

describe('popover Tab', () => {
  it('Tab out of a popover puts focus back on its trigger before the browser moves on', () => {
    const trigger = document.createElement('button');
    trigger.textContent = 'Open';
    document.body.append(trigger);
    trigger.focus();
    const entry = openPopover('<button type="button" class="inner">Inside</button>', trigger, { role: 'dialog' });
    const inner = entry.el.querySelector('.inner');
    inner.focus();
    key(inner, 'Tab');
    expect(live('.popover').length).toBe(0);
    // Without this the focus stays in the removed popover and ends on <body>: the keyboard user loses their place.
    expect(document.activeElement).toBe(trigger);
  });

  it('Tab out of a popover opened at a point returns focus to what had it before', () => {
    const before = document.createElement('button');
    before.textContent = 'Before';
    document.body.append(before);
    before.focus();
    const entry = openPopover('<button type="button" class="inner">Inside</button>', { x: 20, y: 20 }, { role: 'dialog' });
    entry.el.querySelector('.inner').focus();
    key(entry.el.querySelector('.inner'), 'Tab');
    expect(document.activeElement).toBe(before);
  });

  it('Tab in a submenu closes the whole context menu and returns focus to the trigger', () => {
    const trigger = document.createElement('button');
    trigger.textContent = 'Menu';
    document.body.append(trigger);
    trigger.focus();
    openContextMenu(trigger, { items: [{ id: 'share', label: 'Share', items: [{ id: 'mail', label: 'Mail' }] }] });
    const row = live('.context-menu__popover')[0].querySelector('[data-key="share"]');
    row.focus();
    key(row, 'ArrowRight');
    expect(live('.context-menu__popover').length).toBe(2);
    const subRow = live('.context-menu__popover')[1].querySelector('[data-key="mail"]');
    expect(document.activeElement).toBe(subRow);
    key(subRow, 'Tab');
    expect(live('.context-menu__popover').length).toBe(0);
    expect(document.activeElement).toBe(trigger);
  });
});

describe('serverText gaps', () => {
  let english;
  beforeAll(async () => {
    const { vi } = await import('vitest');
    const { inEnglish } = await import('./language.js');
    vi.resetModules();
    english = await inEnglish(() => import('../../../crates/server/assets/core/i18n.js?opus-en'));
  });

  it('translates the singular memory card line of learn_api.rs ("1 neuer Eintrag")', () => {
    expect(english.serverText('1 neuer Eintrag')).toBe('1 new entry');
    expect(english.serverText('3 neue Einträge')).toBe('3 new entries');
  });

  it('translates the status lines of the mail routines (mail/mod.rs, mail/ingest.rs) and the empty cart (shop/cart.rs)', () => {
    const cases = {
      'Anderes Postfach': 'Other mailbox',
      'Die Routine liest jetzt name@example.com.': 'The routine now reads name@example.com.',
      'Ältere Mails übersprungen': 'Older emails skipped',
      '3 Mails aus der Zeit ohne Verbindung.': '3 emails from the time without a connection.',
      'Postfach getrennt': 'Mailbox disconnected',
      'Verbinde dein Postfach in den Einstellungen neu, dann geht die Routine weiter.': 'Connect your mailbox again in Settings, then the routine continues.',
      'Neue Mail': 'New mail',
      'Mails übersprungen': 'Emails skipped',
      'Schul-Mails: Zu viele Mails auf einmal. Einige werden nicht bearbeitet.': 'Schul-Mails: Too many emails at once. Some will not be handled.',
      'Warenkorb': 'Cart',
      'Der Warenkorb ist leer.': 'The cart is empty.',
      // shop/watch.rs, shop/pay_b.rs, shop/pay_own.rs, shop/grant.rs
      'Beobachtung läuft': 'Watch running',
      'Treffer': 'Hit',
      'Bitte selbst bezahlen': 'Please pay yourself',
      'Bitte bei der Bank bestätigen': 'Please confirm with your bank',
      'Nicht bezahlt': 'Not paid',
      'Unklar, ob bezahlt': 'Unclear whether paid',
      'shop.de hat die Karte abgelehnt. Nimm eine andere Karte in der neuen Bezahlkarte.': 'shop.de declined the card. Use another card in the new pay card.',
      'Die Bank oder der Shop will eine Bestätigung, oder die Seite war unklar. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'The bank or the shop wants a confirmation, or the page was unclear. Please check your bank or the order mail. Nothing is ordered again.',
      'Die Kasse blieb nach dem Klick stehen. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'The checkout stopped after the click. Please check your bank or the order mail. Nothing is ordered again.',
      'Die Karte ist eingetragen. Deine Bank will die Zahlung bestätigen lassen: mach das auf dem Live-Bildschirm und tippe danach auf Erledigt.': 'The card is filled in. Your bank wants to confirm the payment: do that on the live screen, then tap Done.',
      'Kaufen widerrufen': 'Buying revoked',
      'Die Routine „Kaffee“ darf nicht mehr selbst kaufen.': 'The routine “Kaffee” may no longer buy on its own.',
      // shop/watch.rs: the goal of a watch after its name
      'Kopfhörer: bei 12,90 oder weniger (Währung des Shops)': 'Kopfhörer: at 12,90 or less (currency of the shop)',
      'Kopfhörer: bei 12,90 € oder weniger': 'Kopfhörer: at 12,90 € or less',
      'Seite nicht lesbar': 'Page not readable',
      'Kopfhörer: Der Server kann auf der Seite nicht lesen, worauf die Beobachtung wartet (Preis oder Vorrat). So kommt kein Hinweis.': 'Kopfhörer: The server cannot read on the page what the watch waits for (price or stock). You will get no hint this way.',
      'Kopfhörer: wenn wieder da': 'Kopfhörer: when back in stock',
      // The confirmation of a new watch: article, shop, today's price, limit.
      'Kopfhörer bei shop.de: heute 51,77 GBP, Meldung bei 30,00 GBP oder weniger': 'Kopfhörer at shop.de: today 51,77 GBP, told at 30,00 GBP or less',
      'Kopfhörer bei shop.de: heute 50,00 €, Meldung unter 50,00 €': 'Kopfhörer at shop.de: today 50,00 €, told below 50,00 €',
      'Kopfhörer bei shop.de: heute 50,00 €, Grenze 60,00 € schon erreicht, Meldung erst, wenn es billiger wird': 'Kopfhörer at shop.de: today 50,00 €, limit 60,00 € already reached, told only when it gets cheaper',
      'Kopfhörer bei shop.de: Preis heute unbekannt, Meldung bei 30,00 (Währung des Shops) oder weniger': 'Kopfhörer at shop.de: price today unknown, told at 30,00 (currency of the shop) or less',
      'Kopfhörer bei shop.de: Preis heute unbekannt, Meldung, wenn wieder da': 'Kopfhörer at shop.de: price today unknown, told when back in stock',
    };
    for (const [german, text] of Object.entries(cases)) expect(english.serverText(german), german).toBe(text);
  });
});

describe('planTime German "am"', () => {
  it('reads "um 12 am Freitag" as noon: after "um" the word "am" means "on", not a.m.', async () => {
    const { planTime } = await import('../../../crates/server/assets/core/plan-time.js');
    expect(planTime('jeden Freitag um 12 am Mittag Pizza bestellen')).toBe('12:00');
    expect(planTime('um 9 am Montag Mails lesen')).toBe('09:00');
    // English a.m. stays a.m.
    expect(planTime('every day at 12 am')).toBe('00:00');
    expect(planTime('every Monday at 7 am')).toBe('07:00');
  });

  it('moves "am Abend" / "heute Abend" / "am Nachmittag" to the afternoon, like "abends"', async () => {
    const { planTime } = await import('../../../crates/server/assets/core/plan-time.js');
    expect(planTime('jeden Tag am Abend um 8 Mails zusammenfassen')).toBe('20:00');
    expect(planTime('heute Abend um 7 erinnern')).toBe('19:00');
    expect(planTime('am Nachmittag um 3 Wetter')).toBe('15:00');
    expect(planTime('um 7 am Abend')).toBe('19:00');
    // a word that only starts with "Abend" is no evening
    expect(planTime('um 7 Uhr Abendessen kochen')).toBe('07:00');
    // an evening that is only what the task is about, not when it runs, moves nothing
    expect(planTime('jeden Morgen um 7 die Mails von gestern Abend zusammenfassen')).toBe('07:00');
    expect(planTime('um 8 Uhr die Notizen vom Nachmittag schicken')).toBe('08:00');
    expect(planTime('morgens um 7 die Termine für den Abend zeigen')).toBe('07:00');
  });
});

describe('markdown links', () => {
  it('a bare URL inside link text does not become a second <a> nested in the link', async () => {
    const { inlineMarkdown } = await import('../../../crates/server/assets/core/markdown.js');
    const html = inlineMarkdown('[mehr auf https://example.com/docs](https://example.com/start)');
    const box = document.createElement('div');
    box.innerHTML = html;
    const links = [...box.querySelectorAll('a')];
    expect(links.length).toBe(1);
    expect(links[0].getAttribute('href')).toBe('https://example.com/start');
    expect(links[0].textContent).toBe('mehr auf https://example.com/docs');
  });
});

describe('router', () => {
  it('a broken "%" escape in the link opens no chat instead of throwing (boot() would stop before the first chat)', async () => {
    const { router } = await import('../../../crates/server/assets/core/app.js');
    expect(() => router.read('#bot=100%')).not.toThrow();
    expect(router.read('#bot=100%')).toEqual({ kind: 'chat' });
    expect(router.read('#group=a%20b')).toEqual({ kind: 'chat', type: 'group', id: 'a b' });
  });
});

describe('pillify', () => {
  it('a name with "&" or an apostrophe becomes the pill too (the text is matched escaped)', async () => {
    const { pillify } = await import('../../../crates/server/assets/core/mentions.js');
    const { esc } = await import('../../../crates/server/assets/core/ui.js');
    const botPill = bot => `<span class="pill">${esc(bot.name)}</span>`;
    const bots = [{ id: 'a', name: 'Tom & Co' }, { id: 'b', name: "Bea's Bot" }];
    const box = document.createElement('div');
    box.innerHTML = pillify(`<p>${esc("Frag @Tom & Co und @Bea's Bot")}</p>`, { bots, botPill });
    expect([...box.querySelectorAll('.pill')].map(pill => pill.textContent)).toEqual(['Tom & Co', "Bea's Bot"]);
    expect(box.textContent).toBe("Frag Tom & Co und Bea's Bot");
  });
});

describe('command palette', () => {
  it('opened again while it still fades out, it stays in the page', async () => {
    const { createCommand } = await import('../../../crates/server/assets/core/command.js');
    document.documentElement.dataset.motion = 'allow';
    try {
      const command = createCommand({ groups: [{ id: 'g', items: [{ id: 'a', label: 'Alpha' }] }] });
      command.open();
      command.close();
      command.open(); // ⌘K ⌘K ⌘K quickly
      await new Promise(resolve => setTimeout(resolve, 300));
      expect(command.isOpen()).toBe(true);
      expect(command.el.isConnected).toBe(true);
      expect(command.el.dataset.exiting).toBeUndefined();
      command.destroy();
    } finally { document.documentElement.dataset.motion = 'reduce'; }
  });
});

describe('popover Tab from a nested popover', () => {
  it('Tab in a child of a popover opened at a point returns focus to what had it before (emoji skin row in the chat "+")', () => {
    const before = document.createElement('button');
    before.textContent = 'Before';
    document.body.append(before);
    before.focus();
    const root = openPopover('<button type="button" class="skin">Skin</button>', { x: 20, y: 20 }, { role: 'dialog' });
    const skin = root.el.querySelector('.skin');
    skin.focus();
    const child = openPopover('<button type="button" class="tone">Tone</button>', skin, { role: '', keepOthers: true });
    const tone = child.el.querySelector('.tone');
    tone.focus();
    key(tone, 'Tab');
    expect(live('.popover').length).toBe(0);
    expect(document.activeElement).toBe(before);
  });
});
