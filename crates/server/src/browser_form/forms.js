// Runs inside the page of an Orbi's browser (`agent-browser eval`, over stdin): finds and marks the
// fields of a login or a card form and says what is there. It never returns a value of a field.
// `browser_form.rs` wraps it; tests/web/e2e/form-lab.spec.js runs the same file against the test pages.
const orbitForms = (() => {
  const MARK = 'data-orbitbot';
  const FRAME = 'data-orbitbot-frame';
  const SENT = 'data-orbitbot-sent';

  /** Every element, also inside open shadow roots, in document order. */
  const all = (root = document, out = []) => {
    for (const e of root.querySelectorAll('*')) { out.push(e); if (e.shadowRoot) all(e.shadowRoot, out); }
    return out;
  };
  const parentOf = e => e.parentElement || (e.getRootNode() instanceof ShadowRoot ? e.getRootNode().host : null);
  const up = (e, test, limit = 40) => { for (let n = e, i = 0; n && i < limit; n = parentOf(n), i++) if (test(n)) return n; return null; };
  const holds = (box, e) => !!up(e, n => n === box, 200);
  const shown = e => {
    const r = e.getBoundingClientRect(), s = getComputedStyle(e);
    if (r.width < 3 || r.height < 3 || s.visibility === 'hidden' || s.display === 'none') return false;
    if (e.checkVisibility && !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false;
    // Parked beside the page: a password field for later (Microsoft) or a trap for robots.
    return r.right + scrollX > 0 && r.bottom + scrollY > 0;
  };
  const clean = text => String(text || '').replace(/\s+/g, ' ').trim();
  const textOf = e => clean(e.innerText || e.textContent || e.value);
  const own = e => [e.id, e.name, e.getAttribute('autocomplete'), e.getAttribute('placeholder'), e.getAttribute('aria-label'), e.getAttribute('title'), e.getAttribute('data-fieldtype'), e.getAttribute('data-testid')];
  const byIds = (e, name) => (e.getAttribute(name) || '').split(/\s+/).filter(Boolean).map(id => e.getRootNode().getElementById?.(id)?.textContent);
  /** The label a person reads next to a field without a real <label>. */
  const near = e => {
    for (let n = e, i = 0; n && i < 3; n = parentOf(n), i++) {
      const before = n.previousElementSibling || (n.previousSibling?.nodeType === 3 && n.previousSibling);
      if (before) {
        const text = clean(before.textContent);
        if (text && text.length < 60 && !(before.querySelector && before.querySelector('input, select, button'))) return text;
        if (before.nodeType === 1 && (before.matches('input, select, button') || before.querySelector('input, select, button'))) return '';
      }
    }
    return '';
  };
  const words = e => {
    const labels = [...(e.labels || [])].map(l => l.textContent).concat(byIds(e, 'aria-labelledby'));
    const list = [...own(e), ...labels];
    if (!labels.some(l => clean(l)) && !e.getAttribute('aria-label') && !e.getAttribute('placeholder')) list.push(near(e));
    return clean(list.filter(Boolean).join(' ')).toLowerCase();
  };
  const auto = e => (e.getAttribute('autocomplete') || '').toLowerCase().split(/\s+/);
  const isText = e => e.localName === 'input' && ['text', 'email', 'tel', 'number', 'password', 'search', 'url'].includes(e.type);
  const usable = e => shown(e) && !e.disabled && e.getAttribute('aria-hidden') !== 'true';
  const mark = (e, name) => { if (e) e.setAttribute(MARK, name); };
  const wipe = () => { for (const e of all()) { e.removeAttribute(MARK); e.removeAttribute(FRAME); } };
  const find = name => all().find(e => e.getAttribute(MARK) === name) || null;
  /** This document's address. An empty or written frame has none of its own, but its owner's origin. */
  const address = () => (/^https?:/.test(location.href) ? location.href : `${window.origin}/`);
  const pageText = () => ((document.body && document.body.innerText) || '');

  /** The visible frames, numbered so that `frame [data-orbitbot-frame="n"]` can enter them. */
  const frames = () => all().filter(e => e.localName === 'iframe' && shown(e)).slice(0, 14).map((e, i) => {
    e.setAttribute(FRAME, String(i));
    let url = '';
    try { url = new URL(e.getAttribute('src') || 'about:blank', location.href).href; } catch { /* a broken address */ }
    const r = e.getBoundingClientRect();
    return { i, url: /^https?:/.test(url) ? url : location.href, width: Math.round(r.width), height: Math.round(r.height) };
  });
  /** A check a person has to do. The invisible kinds (a badge, a score in the background) are none. */
  const captcha = () => !all().some(e => /(captcha|turnstile)-response$/.test(e.getAttribute('name') || '') && e.value) && all().some(e => {
    if (e.localName === 'iframe') {
      const src = e.src || '';
      if (!/recaptcha|hcaptcha|turnstile|challenges\.cloudflare|arkoselabs|funcaptcha|captcha/i.test(src) || /size=invisible/i.test(src)) return false;
      const r = e.getBoundingClientRect();
      return shown(e) && r.width >= 200 && r.height >= 50 && !up(e, n => n.classList?.contains('grecaptcha-badge'));
    }
    if (e.matches('.cf-turnstile, .h-captcha, .g-recaptcha, .frc-captcha, [data-sitekey]')) {
      return e.getAttribute('data-size') !== 'invisible' && e.localName !== 'button' && shown(e) && e.getBoundingClientRect().height >= 40;
    }
    return e.localName === 'input' && usable(e) && /captcha|zeichen aus dem bild|characters (you see|in the image)/.test(words(e));
  });

  const CLICKABLE = 'button, input[type=submit], input[type=button], input[type=image], a[href], [role=button], [role=tab], [role=radio]';
  const clickables = () => all().filter(e => e.matches(CLICKABLE) && shown(e));
  const labelOf = e => clean(textOf(e) || e.getAttribute('aria-label') || e.getAttribute('title') || e.getAttribute('alt') || e.value);

  // ------------------------------------------------------------------ login

  const USER = /e-?mail|user|benutzer|nutzer|login|log-in|anmeldename|kennung|konto|account|kunden|mitglied|telefon|phone|handy|mobil|identifier/;
  const NOT_USER = /such|search|query|newsletter|gutschein|coupon|promo|captcha|firma|company|mandant|tenant|plz|zip|postal|betrag|amount|kommentar|comment|nachricht|message|einmal|\botp\b|vorname|nachname|first.?name|last.?name/;
  const PASS = /pass(wor[dt]|wd|phrase|code)?\b|kennwort|\bpwd\b|\bpin\b/;
  const NEW_PASS = /wiederhol|bestätig|repeat|confirm|retype|neues|new.?pass|choose|festlegen|erstellen/;
  const LOGIN = /log-?\s?in\b|sign-?\s?in\b|anmeld|einlogg|melde? dich an|dein konto|your account/i;
  const LOGOUT = /^(abmelden|ausloggen|log ?out|sign ?out|logout)$/i;
  const REGISTER = /registr|sign.?up|konto (erstellen|anlegen|eröffnen)|create.{0,12}account|neu hier|jetzt mitglied/i;
  const NOT_SUBMIT = /passkey|google|apple|facebook|github|microsoft|linkedin|amazon|paypal|\bsso\b|anzeigen|einblenden|ausblenden|show|hide|vergessen|forgot|registr|sign.?up|konto erstellen|create|abbrech|cancel|zurück|back|schlie|close|hilfe|help|qr|cookie|akzept|accept|ablehn|reject/i;
  const SUBMIT = /^(jetzt )?(anmelden|einloggen|log ?in|login|sign ?in|weiter|next|continue|fortfahren|bestätigen|confirm|verify|verifizieren|überprüfen|absenden|submit|senden|ok|los|go)\b/i;
  const ERROR = /falsch|ungültig|inkorrekt|nicht (korrekt|richtig|gefunden|erkannt)|stimm(t|en) nicht|unbekannt|fehlgeschlagen|incorrect|invalid|wrong|not (match|recogni[sz]ed|found|valid)|doesn.?t match|failed|unknown|try again|gesperrt|locked|zu viele|too many/i;

  const scopeOf = e => e.form || up(e, n => n.matches('form, [role=form], dialog, [role=dialog]')) || document.body;
  const before = (a, b) => all().indexOf(a) < all().indexOf(b);

  const errorShown = () => all().some(e => {
    if (!e.matches('[role=alert], [aria-live=assertive], [class*=error i], [id*=error i], [class*=alert i], [class*=fehler i], [class*=invalid i], [aria-invalid=true] ~ *')) return false;
    const text = textOf(e);
    return text.length > 0 && text.length < 300 && shown(e) && ERROR.test(text);
  });

  const otpFields = taken => {
    const bad = /zip|plz|postal|amount|betrag|iban|gutschein|coupon|promo|rabatt|cvc|cvv|prüfnummer|karte|card|vorwahl|country|land\b/;
    const inputs = all().filter(e => isText(e) && usable(e) && !e.readOnly && !taken.includes(e) && !bad.test(words(e)));
    const boxes = inputs.filter(e => e.maxLength === 1);
    if (boxes.length >= 4 && boxes.length <= 8) return boxes;
    const about = /zwei-?faktor|two-?factor|2fa|authenticator|bestätigungscode|sicherheitscode|einmal(code|passwort)|verification code|security code|one-?time|sms|per e-?mail gesendet|sent (you )?a code/i.test(pageText());
    const one = inputs.find(e => auto(e).includes('one-time-code')) || inputs.find(e => {
      const w = words(e);
      if (/\b(totp|otp|mfa|2fa)\b|einmal|bestätigungscode|sicherheitscode|verification|verifizierung|authenticator/.test(w)) return true;
      return /(^|[^a-z])(code|token|pin)([^a-z]|$)/.test(w) && (about || (e.maxLength > 0 && e.maxLength <= 8));
    });
    return one ? [one] : [];
  };

  /** Buttons that lead on from a page without a form: "Anmelden", "Mit Passwort anmelden". */
  const entryOf = () => {
    const list = clickables().map(e => [e, labelOf(e)]).filter(([, t]) => t && t.length < 45);
    const pick = re => list.find(([e, t]) => re.test(t) && !e.disabled)?.[0] || null;
    return pick(/^(stattdessen |lieber )?(mit |das |dein )?(passwort|kennwort) (verwenden|anmelden|nutzen|eingeben)|(use|with|enter) (your |a )?password/i)
      || pick(/^(mit|per|continue with|log ?in with|sign ?in with|use) (deiner |your )?e-?mail/i)
      || pick(/^(jetzt |hier |zum |zur )?(anmelden|einloggen|log ?in|login|sign ?in|anmeldung)$/i)
      || pick(/^(anmelden|einloggen|log ?in|sign ?in)\b(?!.*(google|apple|facebook|github|microsoft|passkey))/i);
  };

  /** The button that turns a cookie banner down. A banner without one is left alone. */
  const cookieOf = () => clickables().find(e => {
    const t = labelOf(e);
    if (t.length > 45 || !/^(alle(s)? )?(ablehnen|verweigern)|^nur (notwendige|erforderliche|essenzielle|technisch)|^(reject|decline|refuse|deny)( all| optional| cookies|$)|^(only |use )?(necessary|essential)( cookies)?( only)?|^(weiter|fortfahren) ohne|^continue without/i.test(t)) return false;
    const box = up(e, n => ['fixed', 'sticky'].includes(getComputedStyle(n).position) || n.matches('dialog, [role=dialog], [aria-modal=true], [id*=cookie i], [class*=cookie i], [id*=consent i], [class*=consent i]'));
    return !!box && /cookie|einwillig|consent|datenschutz|privacy|tracking/i.test(textOf(box) + box.id + box.className);
  }) || null;

  const submitOf = (field) => {
    const scope = scopeOf(field);
    // Without a form around the field, a button of another form (the search in the header) is none of its.
    const loose = scope === document.body;
    const list = clickables().filter(e => holds(scope, e) && !e.matches('a[href]') && !NOT_SUBMIT.test(labelOf(e)) && !(loose && (e.form || before(e, field))));
    return list.find(e => SUBMIT.test(labelOf(e)))
      || (!loose && list.find(e => e.type === 'submit' && !before(e, field)))
      || list.find(e => LOGIN.test(labelOf(e)) && !before(e, field)) || null;
  };

  const login = () => {
    wipe();
    const inputs = all().filter(e => isText(e) && usable(e));
    const passes = inputs.filter(e => (e.type === 'password' || (e.type === 'text' && PASS.test(words(e)) && !USER.test(words(e).replace(PASS, '')))) && !auto(e).includes('one-time-code'));
    const score = e => {
      const scope = scopeOf(e), inScope = passes.filter(p => scopeOf(p) === scope).length;
      const button = clickables().filter(b => holds(scope, b)).map(labelOf).join(' | ');
      return (auto(e).includes('current-password') ? 4 : 0) - (auto(e).includes('new-password') ? 6 : 0) - (NEW_PASS.test(words(e)) ? 4 : 0) - (inScope > 1 ? 3 : 0)
        + (LOGIN.test(button) ? 2 : 0) - (REGISTER.test(button) && !LOGIN.test(button) ? 3 : 0);
    };
    const pass = passes.map(e => [e, score(e)]).sort((a, b) => b[1] - a[1]).find(([, s]) => s > -3)?.[0] || null;

    const names = inputs.filter(e => e !== pass && !passes.includes(e) && ['text', 'email', 'tel', 'number'].includes(e.type) && !(e.readOnly && e.value) && !NOT_USER.test(words(e)) && !auto(e).includes('one-time-code'));
    const rank = e => (auto(e).includes('username') ? 6 : 0) + (auto(e).includes('email') ? 3 : 0) + (e.type === 'email' ? 3 : 0) + (USER.test(words(e)) ? 2 : 0);
    const best = list => list.map(e => [e, rank(e)]).sort((a, b) => b[1] - a[1])[0]?.[0] || null;
    let user = null;
    if (pass) {
      const scope = scopeOf(pass);
      const ahead = names.filter(e => before(e, pass));
      user = best(ahead.filter(e => holds(scope, e) && rank(e) > 0)) || ahead.filter(e => holds(scope, e)).pop() || best(ahead.filter(e => rank(e) > 0)) || null;
    } else {
      const out = clickables().some(e => LOGOUT.test(labelOf(e)));
      const heads = all().filter(e => /^h[1-3]$/.test(e.localName) && shown(e)).map(textOf).join(' ');
      const about = LOGIN.test(`${document.title} ${heads}`) || /(^|[./_-])(login|signin|sign-in|anmelden|auth|accounts?|sso|idp)([./_-]|$)/i.test(location.hostname + location.pathname);
      user = out ? null : best(names.filter(e => {
        const scope = scopeOf(e), body = scope === document.body;
        if (!body && /newsletter|abonnier|subscribe/i.test(textOf(scope))) return false;
        const button = submitOf(e);
        const strong = auto(e).includes('username') || (button && LOGIN.test(labelOf(button)));
        return rank(e) > 0 && (strong || about);
      }));
    }
    const otp = otpFields([pass, user].filter(Boolean));
    mark(user, 'user');
    mark(pass, 'password');
    otp.forEach((e, i) => mark(e, `otp${i}`));
    const main = pass || user || otp[0] || null;
    const button = main && submitOf(otp.length && !pass && !user ? otp[otp.length - 1] : main);
    mark(button, 'submit');
    const cookie = cookieOf();
    mark(cookie, 'cookie');
    const entry = main ? null : entryOf();
    mark(entry, 'entry');
    const text = pageText();
    return {
      url: address(), user: !!user, password: !!pass, otp: otp.length,
      userSent: !!user?.hasAttribute(SENT), passwordSent: !!pass?.hasAttribute(SENT), otpSent: !!otp[0]?.hasAttribute(SENT),
      submit: !!button, busy: !!button && (button.disabled || button.getAttribute('aria-disabled') === 'true' || button.getAttribute('aria-busy') === 'true'),
      cookie: !!cookie, entry: !!entry, error: errorShown(), captcha: captcha(),
      passkey: /passkey|sicherheitsschlüssel|security key/i.test(text), signedIn: clickables().some(e => LOGOUT.test(labelOf(e))),
      confirm: /(bestätig|genehmig|freigeb|öffne).{0,60}(handy|smartphone|\bapp\b|gerät|telefon)|(check|approve|confirm|tap).{0,60}(your phone|your device|\bapp\b|notification)/i.test(text),
      interstitial: /^(just a moment|nur einen moment|einen moment|attention required|checking your browser)/i.test(document.title),
      loading: document.readyState !== 'complete' || text.trim().length < 3, frames: frames(),
    };
  };

  // ------------------------------------------------------------------ card form

  const RULES = [
    ['number', ['cc-number'], /card.?num|cc-?num|kreditkartennummer|kartennummer|karten-?nr|card.?no\b|encryptedcardnumber|credit-card-number/],
    ['month', ['cc-exp-month'], /(exp|abl|gültig|valid).{0,12}(month|monat|\bmm\b)|cc-exp-m|encryptedexpirymonth/],
    ['year', ['cc-exp-year'], /(exp|abl|gültig|valid).{0,12}(year|jahr|\b(yy|jj)(yy|jj)?\b)|cc-exp-y|encryptedexpiryyear/],
    ['expiry', ['cc-exp'], /cc-?exp\b|exp(ir|\b|.?date)|ablauf|gültig (bis|thru)|gueltig bis|valid (thru|until|to)|verfall|mm ?[/.-] ?(jj|yy)/],
    ['cvc', ['cc-csc'], /cc-?c[sv]c|\bc[vs][cv]2?\b|cvc|cvv|prüf(nummer|ziffer|code)|pruef(nummer|ziffer)|karten(prüf|sicher)|sicherheitscode|security.?code|verification.?(code|value)|encryptedsecuritycode/],
    ['holder', ['cc-name'], /cc-?name|card.?holder|karteninhaber|inhaber|name (auf|on) (der |the )?(karte|card)|name.on.card/],
    ['zip', ['postal-code'], /\bplz\b|postleitzahl|postal|\bzip\b|post.?code/],
    ['city', ['address-level2'], /\bort\b|\bstadt\b|\bcity\b|\btown\b/],
    ['street', ['street-address', 'address-line1'], /stra(ß|ss)e|\bstreet\b|address.?(line)?.?1|anschrift/],
  ];
  /** "MM/JJ" in one field: month and year together, not one of them. */
  const BOTH = /\bmm?\s*[/.-]?\s*(yy|jj)|(month|monat).{0,8}(year|jahr)/;
  const nowYear = new Date().getFullYear();
  const optionTexts = e => [...e.options].filter(o => !o.disabled || o.value).map(o => clean(o.textContent) || o.value).filter(Boolean);
  const isMonths = e => { const t = optionTexts(e); return e.options.length >= 12 && e.options.length <= 14 && t.some(x => /^(12\b|dez|dec)/i.test(x)) && !t.some(x => /^(13|31)\b/.test(x)); };
  const isYears = e => {
    const n = optionTexts(e).map(x => Number((x.match(/^(20)?\d{2}$/) || [])[0])).filter(Boolean).map(y => (y < 100 ? 2000 + y : y));
    return n.length >= 4 && Math.max(...n) > nowYear + 2 && Math.min(...n) >= nowYear - 1;
  };
  /** How this field wants the expiry: the separator and two or four digits of the year. */
  const expiryForm = e => {
    const hint = `${e.getAttribute('placeholder') || ''} ${words(e)}`;
    const m = /\bmm?\s*([/.-]?)\s*(yyyy|jjjj|yy|jj)\b/i.exec(hint);
    const long = m ? m[2].length === 4 : false;
    const max = e.maxLength > 0 ? e.maxLength : 99;
    if (e.type === 'month') return 'month';
    if (max === 4) return 'MMYY';
    if (max === 6 && long) return 'MMYYYY';
    return long && max >= 7 ? 'MM/YYYY' : 'MM/YY';
  };

  const PRICE = /(?:(?:€|EUR|CHF|USD|GBP|\$|£)\s?\d{1,3}(?:[.,'’  ]?\d{3})*(?:[.,]\d{2})?)|\d{1,3}(?:[.,'’  ]?\d{3})*[.,]\d{2}|\d{1,3}(?:[.'’  ]?\d{3})*(?=\s?(?:€|EUR\b|CHF\b))/;
  const NOT_TOTAL = /zwischensumme|zwischen-|subtotal|sub-total|versand|shipping|lieferung|delivery|ersparnis|gespart|you save|savings|rabatt|discount|gutschein|punkte|points|artikelsumme|warenwert|pro monat|per month/i;
  const TOP = /gesamtsumme|gesamtbetrag|endbetrag|endsumme|rechnungsbetrag|zahlbetrag|zu zahlen|order total|grand total|total due|amount due|total (to pay|amount|price)|bestellsumme/i;
  const SOME = /\b(gesamt|summe|total|betrag|amount)\b/i;
  /** The total the page wants. The words of the pay button win, then "Gesamtsumme", then "Summe". */
  const totalOf = buttons => {
    // The amount with the sign or code right beside it: the same number in francs is another price.
    const priced = text => {
      const found = text.match(PRICE);
      if (!found) return null;
      const near = found[0] + text.slice(found.index + found[0].length).match(/^\s?(?:€|£|\$|(?:EUR|CHF|USD|GBP)\b)?/i)[0];
      return { text: found[0], currency: (near.match(/€|£|\$|EUR|CHF|USD|GBP/i) || [null])[0] };
    };
    const only = list => { const set = new Set(list.map(x => x.text.replace(/[^\d.,]/g, ''))); if (set.size !== 1) return null; const signs = new Set(list.map(x => x.currency).filter(Boolean)); return { text: list[0].text, currency: signs.size === 1 ? [...signs][0] : null }; };
    const tiers = [[], []];
    for (const e of all()) {
      if (e.matches('script, style, option, button, body, html, form, table, tbody') || !shown(e)) continue;
      const text = textOf(e);
      if (text.length > 140 || !PRICE.test(text)) continue;
      const label = TOP.test(text) ? TOP : SOME.test(text) ? SOME : null;
      if (!label) continue;
      // The smallest box with both the word and the amount; a box around it would mix in other lines.
      if ([...e.children].some(c => { const t = textOf(c); return label.test(t) && PRICE.test(t); })) continue;
      const at = text.search(label), head = text.slice(0, at + 14);
      if (NOT_TOTAL.test(head) || /^(inkl\.?|incl\.?|enth|davon|darin|zzgl\.?|mwst|ust|steuer|vat|tax)/i.test(text)) continue;
      const found = priced(text.slice(at)) || priced(text);
      if (found) tiers[label === TOP ? 0 : 1].push(found);
    }
    const said = buttons.map(b => priced(labelOf(b))).filter(Boolean);
    return only(said) || (tiers[0].length ? only(tiers[0]) : only(tiers[1])) || null;
  };

  const PAY = /zahlungspflichtig|kostenpflichtig|jetzt (be)?zahlen|\d\s?(€|eur|chf)?\s?(be)?zahlen|jetzt kaufen|^kaufen|kauf abschlie|bestellung (aufgeben|abschicken|abschlie|absenden)|jetzt bestellen|^bestellen|bezahlen|zahlung (abschlie|bestätig)|pay now|place (your )?order|complete (order|purchase|payment)|submit (order|payment)|buy now|^pay\b|confirm (and|&) pay|\bpay\b.*\d/i;
  const NOT_PAY = /paypal|google|apple|klarna|amazon|sofort|giropay|gutschein|coupon|einlösen|anwenden|apply|zurück|back|weiter einkaufen|warenkorb|cart|login|anmelden|abbrech|cancel|später|per rechnung|link\b/i;

  const pay = () => {
    wipe();
    const inputs = all().filter(e => (isText(e) || e.localName === 'select' || (e.localName === 'input' && e.type === 'month')) && usable(e));
    const frameWords = clean(`${window.name} ${decodeURIComponent(location.pathname + location.search + location.hash).slice(0, 600)}`).toLowerCase();
    const fields = [], used = new Set();
    const take = (key, e, format) => { used.add(e); mark(e, key); fields.push({ key, format: format || null, select: e.localName === 'select', empty: !String(e.value || '').trim() }); };
    const has = key => fields.some(f => f.key === key);
    // A number in four fields: four neighbours of four characters.
    const fours = inputs.filter(e => e.maxLength === 4 && isText(e) && !/cvc|cvv|prüf|jahr|year|plz|zip|exp|ablauf|gültig|valid|mm ?[/.-]|monat|month/.test(words(e)));
    const group = fours.length === 4 && /kart|card|cc/.test(fours.map(words).join(' ') + textOf(scopeOf(fours[0])).toLowerCase()) ? fours : [];
    group.forEach((e, i) => take(`number${i}`, e));
    for (const pass of [0, 1]) {
      for (const [key, names, re] of RULES) {
        if (has(key) || (key === 'number' && group.length)) continue;
        if (key === 'expiry' && has('month') && has('year')) continue;
        const hit = inputs.find(e => !used.has(e) && (pass === 0 ? auto(e).some(a => names.includes(a)) : re.test(words(e)) && !(['month', 'year'].includes(key) && e.localName !== 'select' && BOTH.test(words(e)))));
        if (hit && !(hit.localName === 'select' && !['month', 'year'].includes(key))) take(key, hit, key === 'expiry' ? expiryForm(hit) : key === 'year' && (hit.maxLength === 4 || /\b(jjjj|yyyy)\b/i.test(hit.getAttribute('placeholder') || '')) ? 'YYYY' : null);
      }
    }
    // Lists and short fields without a telling name: "Januar … Dezember", "2026 … 2036", "MM", "JJ".
    if (!has('expiry') || inputs.some(e => e.localName === 'select' && isMonths(e))) {
      if (!has('month')) { const e = inputs.find(x => !used.has(x) && (x.localName === 'select' ? isMonths(x) : /^(mm|monat|month)$/i.test(x.getAttribute('placeholder') || ''))); if (e) take('month', e); }
      if (!has('year')) { const e = inputs.find(x => !used.has(x) && (x.localName === 'select' ? isYears(x) : /^(jj|yy|jjjj|yyyy|jahr|year)$/i.test(x.getAttribute('placeholder') || ''))); if (e) take('year', e, /^(jjjj|yyyy)$/i.test(e.getAttribute('placeholder') || '') || e.maxLength === 4 ? 'YYYY' : null); }
    }
    // One frame per field (Stripe, Adyen, Mollie): the frame's own name says which one, when the field does not.
    if (!fields.length && window !== window.top) {
      const single = inputs.filter(e => isText(e));
      if (single.length === 1) { const rule = RULES.find(([, , re]) => re.test(frameWords)); if (rule) take(rule[0], single[0], rule[0] === 'expiry' ? expiryForm(single[0]) : null); }
    }
    const first = find('number') || find('number0');
    if (first && !has('holder')) {
      const scope = scopeOf(first);
      const e = inputs.find(x => !used.has(x) && isText(x) && holds(scope, x) && /\bname\b/.test(words(x)) && !/vor|nach|first|last|user|benutzer|firma|company|given|family/.test(words(x)));
      if (e) take('holder', e);
    }
    const top = window === window.top;
    const scope = first ? scopeOf(first) : document.body;
    const candidates = list => list.filter(e => !e.disabled && !NOT_PAY.test(labelOf(e)) && !e.matches('[role=tab], [role=radio], a[href]'));
    const inside = candidates(clickables().filter(e => holds(scope, e)));
    const strong = list => list.filter(e => PAY.test(labelOf(e)));
    let buttons = strong(inside);
    if (!buttons.length) buttons = strong(candidates(clickables()));
    if (!buttons.length && first && scope !== document.body) buttons = inside.filter(e => e.type === 'submit');
    // The same button above and below the list (or for wide and narrow windows) is one button.
    const same = new Set(buttons.map(b => labelOf(b).toLowerCase())).size === 1;
    if (buttons.length && same) mark(buttons[0], 'submit');
    const method = first || has('cvc') ? null : all().find(e => shown(e) && (e.matches('[role=radio], [role=tab], button, label, summary') || (e.localName === 'input' && e.type === 'radio')) && /^(kredit-?|debit-?|credit |debit )?(karte|card)\b|kreditkarte|credit card/i.test(labelOf(e) || words(e)) && labelOf(e).length < 60 && !/speichern|save|hinzu|add|entfern|remove/i.test(labelOf(e)));
    mark(method, 'method');
    const list = frames();
    const text = pageText().slice(0, 3000);
    const bank = list.some(f => f.width >= 200 && f.height >= 150 && /3ds|three-?ds|3d_?-?secure|\/acs\b|\bacs[.-]|challenge/i.test(f.url) && !/captcha/i.test(f.url));
    const total = totalOf(same ? buttons : []);
    return {
      url: address(), fields, submit: buttons.length > 0 && same, unclear: buttons.length > 1 && !same, total: total?.text ?? null, currency: total?.currency ?? null,
      captcha: captcha(), threeDs: bank,
      // A page of the bank that asks for something, and one that only talks about such checks.
      bankAsks: /(bestätig|genehmig|freigeb|approve|confirm|authori[sz]e).{0,90}(banking-?app|bank app|\btan\b|per sms|deiner bank|ihrer bank|your bank)|(tan|sicherheitscode aus der sms) eingeben|enter the (code|otp).{0,40}(sms|bank|phone)/i.test(text),
      bankWords: /3-?d[ -]?secure|verified by visa|mastercard (id|identity) check|securecode|tan eingeben|in deiner banking-?app|in your bank(ing)? app/i.test(text),
      text, filled: ['number', 'number0', 'cvc'].some(k => /\d/.test(find(k)?.value || '')), method: !!method, top, frames: list,
    };
  };

  // ------------------------------------------------------------------ acting on one marked field

  const active = () => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; return e; };
  const guard = origin => { if (window.origin !== origin) throw new Error('orbitbot: other page'); };
  const need = name => { const e = find(name); if (!e) throw new Error('orbitbot: field gone'); return e; };
  /** Puts the cursor into a field, with its old content selected, so that typing replaces it. */
  /** Card values and passwords are dots on the live screen and in every screenshot, also where the page shows them. */
  const cover = (name, on = true) => {
    const e = /^(number\d?|expiry|month|year|cvc|password)$/.test(name) && find(name);
    if (!e) return;
    const [style, value] = e.localName === 'select' ? ['color', 'transparent'] : ['-webkit-text-security', 'disc'];
    if (on) e.style.setProperty(style, value, 'important'); else e.style.removeProperty(style);
  };
  const focus = (name, origin) => {
    guard(origin);
    const e = need(name);
    cover(name);
    e.scrollIntoView({ block: 'center' });
    e.focus();
    if (active() !== e) { e.click(); e.focus(); }
    if (active() !== e) throw new Error('orbitbot: field takes no focus');
    if (e.select) e.select();
    return true;
  };
  const digits = text => String(text).replace(/\D/g, '');
  const loose = text => String(text || '').normalize('NFKC').trim();
  /** Whether the field now holds what was typed: `length` characters, or `count` digits. Never the value. */
  const check = (name, want) => {
    const e = find(name);
    if (!e) return { ok: false, gone: true };
    const value = String(e.value || '');
    return { ok: want.digits ? want.digits.includes(digits(value).length) : value.length === want.length || loose(value).length === want.length };
  };
  /** The second way in: the browser's own setter and the events of a paste, for fields that swallow typing. */
  const put = (name, origin, value) => {
    guard(origin);
    const e = need(name);
    cover(name);
    const proto = e.localName === 'select' ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(e, value);
    e.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertFromPaste', data: value }));
    e.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  };
  const MONTHS = ['jan', 'feb', 'm(ä|a|ae)r', 'apr', 'ma[iy]', 'jun', 'jul', 'aug', 'sep', 'o[kc]t', 'nov', 'de[zc]'];
  /** Month or year in a list, whatever the entries look like ("03", "3", "März", "03 - März"; "2030", "30"). */
  const choose = (name, origin, number) => {
    guard(origin);
    const e = need(name), n = Number(number);
    const fits = name === 'month'
      ? t => Number((/^0?(\d{1,2})\b/.exec(t) || [])[1]) === n || new RegExp(`^${MONTHS[n - 1]}`, 'i').test(t)
      : t => /^\d{2}(\d{2})?$/.test(t) && Number(t) % 100 === n % 100;
    const option = [...e.options].find(o => fits(clean(o.textContent))) || [...e.options].find(o => fits(o.value));
    if (!option) throw new Error('orbitbot: no such entry');
    e.focus();
    put(name, origin, option.value);
    return e.value === option.value;
  };
  /** Gets a marked button ready, without pressing it: `key` (it has the cursor, Enter presses it) or `click`. */
  const ready = (name, origin) => {
    guard(origin);
    const e = need(name);
    e.scrollIntoView({ block: 'center' });
    if (e.disabled || e.getAttribute('aria-disabled') === 'true') throw new Error('orbitbot: button is off');
    e.focus();
    return active() === e && e.matches('button, input, a[href]') && e.type !== 'radio' ? 'key' : 'click';
  };
  const hit = (name, origin) => { guard(origin); need(name).click(); return true; };
  const sent = () => { for (const e of all()) if (/^(user|password|otp\d)$/.test(e.getAttribute(MARK) || '')) e.setAttribute(SENT, '1'); return true; };
  /** Whether the browser itself would refuse to send the card form (an empty required field, terms not ticked). */
  const blocked = () => { const e = find('submit'), form = e && (e.form || (find('number') || find('number0'))?.form); return !!form && !form.noValidate && !form.checkValidity(); };
  const clear = names => {
    for (const name of names) {
      const e = find(name);
      if (e && e.localName !== 'select' && e.value) put(name, window.origin, '');
      cover(name, false);
    }
    return true;
  };
  return { login, pay, focus, check, put, choose, ready, hit, sent, blocked, clear };
})();
