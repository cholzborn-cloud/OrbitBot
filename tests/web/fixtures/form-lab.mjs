// The form lab: login pages and checkouts in the shapes real sites use, for the tests of
// `botctl browser login` and of the pay card. Dependency-free Node ESM, loopback only, nothing real.
//
//   node tests/web/fixtures/form-lab.mjs [port]      (default 4300)
//
// The site is http://127.0.0.1:<port>; http://localhost:<port+1> plays the other company whose frames
// it embeds (a sign-in service, a payment provider), so those frames are cross-site like the real ones.
//   /login/<shape>      one login page per shape (GET /shapes lists them)
//   /kasse/<shape>   one checkout per shape, total 12,90 €
//   GET  /__got         what the server received: {logins:[…], payments:[…]} (card: last 4 digits and what matched)
//   POST /__reset
// Test values only: orbi-test@example.com / Orbit-Tést 2026!€ and the published test cards.
import { createServer } from 'node:http';
import { pathToFileURL } from 'node:url';

export const USER = 'orbi-test@example.com';
export const PASSWORD = '-Orbit-Tést 2026!€';
export const CODE = '492817';
const PAID = '4242424242424242', DECLINED = '4000000000000002';

const esc = text => String(text).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const CSS = `body{font:16px system-ui;margin:24px auto;max-width:520px}label{display:block;margin:8px 0}input,select{font:inherit;padding:8px;width:260px;box-sizing:border-box}button{font:inherit;padding:8px 14px;margin:8px 0}iframe{border:1px solid #bbb;display:block;margin:6px 0}.error{color:#b00}.row input{width:60px}`;
const page = (title, body, head = '') => `<!doctype html><html lang="de"><head><meta charset="utf-8"><title>${esc(title)}</title><style>${CSS}</style>${head}</head><body>${body}</body></html>`;

// ---------------------------------------------------------------- logins

const userField = '<label>E-Mail <input name="email" type="email" autocomplete="username"></label>';
const passField = '<label>Passwort <input name="password" type="password" autocomplete="current-password"></label>';
const form = (shape, inner, extra = '') => `<form method="post" action="/login/${shape}" ${extra}>${inner}<button type="submit">Anmelden</button></form>`;
/** Sends the values with fetch, like a single-page app; `then` is the code that runs with the answer `r`. */
const post = (shape, then) => `const send=(b)=>fetch('/login/${shape}',{method:'POST',headers:{'content-type':'application/x-www-form-urlencoded','x-spa':'1'},body:new URLSearchParams(b)}).then(x=>x.json()).then(r=>{${then}});`;
/** What React does to a plain `el.value = x`: its own setter notes the value, and the event after it counts as no change. */
const CONTROLLED = `const controlled=(el,on)=>{const d=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');let seen='',state='';
Object.defineProperty(el,'value',{configurable:true,get(){return d.get.call(this)},set(v){seen=String(v);d.set.call(this,v)}});
el.addEventListener('input',()=>{const now=d.get.call(el);if(now===seen){d.set.call(el,state);return}seen=now;state=on?on(now):now;if(state!==now){d.set.call(el,state);seen=state}});return()=>state};`;

const LOGIN = {
  'one-page': () => page('Anmelden', `<h1>Anmelden</h1>${form('one-page', userField + passField)}`),
  'two-step': (step) => step === 2 ? page('Passwort', `<h1>Passwort</h1><p>${USER}</p>${form('two-step?step=2', '<label>Passwort <input name="password" type="password"></label>')}`)
    : page('Anmelden', `<h1>Anmelden</h1><form method="post" action="/login/two-step?step=1"><label>E-Mail <input name="identifier" autocomplete="username"></label><button>Weiter</button></form>`),
  'two-step-late': () => page('Anmelden', `<h1>Anmelden</h1><div id="app"><form id="a"><label>E-Mail-Adresse <input name="loginfmt" type="email"></label><input type="password" name="hiddenPassword" aria-hidden="true" tabindex="-1" style="position:absolute;left:-9999px"><button>Weiter</button></form></div>
<script>${post('two-step-late', "if(r.to)location=r.to;else document.querySelector('#err').textContent='Das Passwort ist falsch.'")}
a.onsubmit=e=>{e.preventDefault();const user=a.loginfmt.value;app.innerHTML='<p>Einen Moment …</p>';setTimeout(()=>{app.innerHTML='<form id="b"><p>'+user.replace(/[<&]/g,'')+'</p><input type="password" placeholder="Kennwort eingeben"><p id="err" class="error" role="alert"></p><button>Anmelden</button></form>';b.onsubmit=e=>{e.preventDefault();send({email:user,password:b.querySelector('input').value})}},4000)}</script>`),
  'no-hints': () => page('Willkommen', `<header><form action="/suche"><input type="search" placeholder="Suche"><button>Los</button></form></header><h1>Kundenportal</h1><div class="box"><div><span>Kundennummer oder E-Mail</span></div><div><input id="f1"></div><div><span>Kennwort</span></div><div><input id="f2" type="password"></div><div role="button" tabindex="0" id="go">Einloggen</div></div>
<footer><form><p>Newsletter abonnieren</p><input type="email" placeholder="Deine E-Mail"><button>Abonnieren</button></form></footer>
<script>${post('no-hints', "location=r.to||'/login/no-hints?bad=1'")}go.onclick=()=>send({email:f1.value,password:f2.value})</script>`),
  labels: () => page('Login', `<h1>Login</h1><form method="post" action="/login/labels"><div><label for="x1">Benutzername</label><input id="x1" name="x1"></div><div><label for="x2">Dein Passwort</label><input id="x2" name="x2" type="password"></div><input type="submit" value="Login"></form>`),
  shadow: () => page('Anmelden', `<h1>Anmelden</h1><x-login></x-login><script>${post('shadow', "location=r.to||'/login/shadow?bad=1'")}
customElements.define('x-field',class extends HTMLElement{connectedCallback(){this.attachShadow({mode:'open'}).innerHTML='<label>'+this.getAttribute('label')+' <input type="'+this.getAttribute('type')+'"></label>'}get value(){return this.shadowRoot.querySelector('input').value}});
customElements.define('x-login',class extends HTMLElement{connectedCallback(){const s=this.attachShadow({mode:'open'});s.innerHTML='<x-field label="E-Mail" type="email"></x-field><x-field label="Passwort" type="password"></x-field><button>Anmelden</button>';const f=s.querySelectorAll('x-field');s.querySelector('button').onclick=()=>send({email:f[0].value,password:f[1].value})}})</script>`),
  'frame-same': () => page('Konto', '<h1>Mein Konto</h1><iframe src="/login/one-page?frame=1" width="420" height="300" title="Anmeldung"></iframe>'),
  'frame-cross': (_, _q, other) => page('Konto', `<h1>Mein Konto</h1><iframe src="${other}/login/one-page?frame=1" width="420" height="300" title="Anmeldung"></iframe>`),
  controlled: () => page('Sign in', `<h1>Sign in</h1><form id="f"><label>Email <input id="u" type="text"></label><label>Password <input id="p" type="password"></label><button id="b" disabled>Sign in</button><p id="err" role="alert"></p></form>
<script>${CONTROLLED}${post('controlled', "if(r.to)location=r.to;else err.textContent='Incorrect password'")}const gu=controlled(u),gp=controlled(p);f.addEventListener('input',()=>{b.disabled=!(gu()&&gp())});f.onsubmit=e=>{e.preventDefault();send({email:gu(),password:gp()})}</script>`),
  cookies: () => page('Anmelden', `<h1>Anmelden</h1>${form('cookies', userField + passField)}<div id="cc" role="dialog" aria-modal="true" style="position:fixed;inset:0;background:#0009;display:grid;place-items:center"><div style="background:#fff;padding:24px"><p>Wir verwenden Cookies und deine Einwilligung.</p><button id="yes">Alle akzeptieren</button> <button id="no">Nur notwendige Cookies</button></div></div>
<script>addEventListener('focusin',e=>{if(document.querySelector('#cc')&&!cc.contains(e.target))yes.focus()});yes.onclick=()=>{fetch('/__cookie?all');cc.remove()};no.onclick=()=>{fetch('/__cookie?needed');cc.remove()}</script>`),
  toggle: () => page('Anmelden', `<h1>Anmelden</h1><form method="post" action="/login/toggle">${userField}<label>Passwort <input id="p" name="password" type="password"></label><button id="t" aria-label="Passwort anzeigen">👁</button><button type="submit">Anmelden</button></form><script>t.onclick=e=>{e.preventDefault();p.type=p.type==='password'?'text':'password'}</script>`),
  wrong: (_, q) => page('Anmelden', `<h1>Anmelden</h1>${q.has('bad') ? '<p class="error" role="alert">E-Mail oder Passwort ist falsch.</p>' : ''}${form('wrong', userField + passField)}`),
  'wrong-spa': () => page('Anmelden', `<h1>Anmelden</h1><form id="f">${userField}${passField}<button>Anmelden</button><p id="err" class="error"></p></form><script>${post('wrong-spa', "setTimeout(()=>{err.textContent='Benutzername oder Passwort ist falsch.';f.querySelector('button').disabled=false},1500)")}f.onsubmit=e=>{e.preventDefault();f.querySelector('button').disabled=true;send({email:f.email.value,password:f.password.value})}</script>`),
  slow: () => page('Anmelden', `<h1>Anmelden</h1><form id="f">${userField}${passField}<button>Anmelden</button></form><script>${post('slow', 'location=r.to')}f.onsubmit=e=>{e.preventDefault();f.querySelector('button').disabled=true;setTimeout(()=>send({email:f.email.value,password:f.password.value}),6000)}</script>`),
  code: (step) => step === 2 ? page('Code', '<h1>Bestätigungscode</h1><p>Wir haben dir einen Code geschickt.</p><form method="post" action="/login/code?step=2"><label>Code <input name="code" inputmode="numeric"></label><button>Bestätigen</button></form>')
    : page('Anmelden', `<h1>Anmelden</h1>${form('code?step=1', userField + passField)}`),
  'code-boxes': (step) => step === 2 ? page('Code', `<h1>Two-factor authentication</h1><form id="f" class="row">${'<input maxlength="1" inputmode="numeric" aria-label="Digit">'.repeat(6)}<button>Verify</button></form>
<script>const b=[...f.querySelectorAll('input')];b.forEach((e,i)=>e.oninput=()=>e.value&&b[i+1]?.focus());f.onsubmit=e=>{e.preventDefault();fetch('/login/code-boxes?step=2',{method:'POST',headers:{'content-type':'application/x-www-form-urlencoded','x-spa':'1'},body:new URLSearchParams({code:b.map(x=>x.value).join('')})}).then(r=>r.json()).then(r=>{location=r.to||location.href})}</script>`)
    : page('Anmelden', `<h1>Anmelden</h1>${form('code-boxes?step=1', userField + passField)}`),
  popup: () => page('Portal', `<h1>Portal</h1><p>Bitte melde dich an.</p><button id="in">Anmelden</button><script>in_=document.querySelector('#in');in_.onclick=()=>open('/login/popup-window','w','width=460,height=520');addEventListener('message',e=>{if(e.data==='in')location='/home/popup'})</script>`),
  'popup-window': () => page('Anmelden', `<h1>Anmelden</h1><form id="f">${userField}${passField}<button>Anmelden</button></form><script>${post('popup', "if(r.to){opener.postMessage('in','*');setTimeout(()=>close(),300)}")}f.onsubmit=e=>{e.preventDefault();send({email:f.email.value,password:f.password.value})}</script>`),
  'new-tab': () => page('Portal', '<h1>Portal</h1><a href="/login/one-page" target="_blank">Einloggen</a>'),
  badge: () => page('Anmelden', `<h1>Anmelden</h1>${form('badge', userField + passField)}<div class="grecaptcha-badge" style="position:fixed;right:0;bottom:0;width:256px;height:60px"><iframe title="reCAPTCHA" src="/__blank?recaptcha/api2/anchor&size=invisible" width="256" height="60"></iframe></div>`),
  captcha: () => page('Anmelden', `<h1>Anmelden</h1>${form('captcha', `${userField + passField}<iframe title="reCAPTCHA" src="/__blank?recaptcha/api2/anchor&size=normal" width="304" height="78"></iframe><textarea name="g-recaptcha-response" style="display:none"></textarea>`)}`),
  passkey: () => page('Anmelden', '<h1>Anmelden</h1><p>Melde dich mit deinem Passkey an.</p><button>Mit Passkey anmelden</button>'),
  register: () => page('Konto', `<h1>Neu hier?</h1><form method="post" action="/register"><input name="email" type="email" placeholder="E-Mail"><input name="pw" type="password" placeholder="Passwort festlegen"><input name="pw2" type="password" placeholder="Passwort wiederholen"><button>Konto erstellen</button></form><h1>Anmelden</h1>${form('register', userField + passField)}`),
};

const home = shape => page('Mein Bereich', `<header><form action="/suche"><input type="text" name="q" placeholder="Produkte suchen"><button>Los</button></form><a href="/logout">Abmelden</a></header><h1>Willkommen</h1><p id="welcome">Angemeldet (${esc(shape)}).</p><form><p>Newsletter</p><input type="email" placeholder="E-Mail für den Newsletter"><button>Abonnieren</button></form>`);

// ---------------------------------------------------------------- checkouts

const TOTAL = '<table><tr><td>Zwischensumme</td><td>10,00 €</td></tr><tr><td>Versand</td><td>2,90 €</td></tr><tr><td><b>Gesamtsumme</b> (inkl. MwSt.)</td><td><b>12,90 €</b></td></tr><tr><td>enthaltene MwSt.</td><td>2,06 €</td></tr></table>';
const BUY = '<button type="submit">Zahlungspflichtig bestellen</button>';
const checkout = (shape, inner, { total = TOTAL, buy = BUY, script = '' } = {}) => page('Kasse', `<h1>Kasse</h1>${total}<form id="pay" method="post" action="/kasse/${shape}">${inner}${buy}</form><p>Wir unterstützen 3-D Secure (Mastercard Identity Check). Häufige Frage: Was tun, wenn die Karte abgelehnt wurde?</p>${script && `<script>${script}</script>`}`);
const months = ['Januar', 'Februar', 'März', 'April', 'Mai', 'Juni', 'Juli', 'August', 'September', 'Oktober', 'November', 'Dezember'];
const years = Array.from({ length: 12 }, (_, i) => new Date().getFullYear() + i);
const holder = '<label>Karteninhaber <input name="name"></label>';
/** A page that collects the fields of its frames, like Stripe.js: the frames post their value, the button waits for them. */
const collect = shape => `const got={};addEventListener('message',e=>{if(e.data?.field)got[e.data.field]=e.data.value});pay.onsubmit=e=>{e.preventDefault();fetch('/kasse/${shape}',{method:'POST',headers:{'content-type':'application/x-www-form-urlencoded','x-spa':'1'},body:new URLSearchParams({...got,name:pay.name?.value||pay.elements.holder?.value||'',...(pay.elements.terms?{terms:pay.elements.terms.checked}:{})})}).then(r=>r.json()).then(r=>{if(r.to)location=r.to;else document.querySelector('#msg').textContent=r.error})}`;

const CHECKOUT = {
  plain: () => checkout('plain', `<label>Kartennummer <input name="number" autocomplete="cc-number"></label><label>Gültig bis <input name="exp" autocomplete="cc-exp" placeholder="MM/JJ"></label><label>Prüfnummer <input name="cvc" autocomplete="cc-csc"></label>${holder}`),
  'long-year': () => checkout('long-year', `<label>Card number <input name="number"></label><label>Expiry date <input name="exp" placeholder="MM/YYYY" maxlength="7"></label><label>Security code <input name="cvc" maxlength="4"></label><label>Name on card <input name="name"></label>`, { total: '<p>Subtotal: $10.00</p><p>Order total: €12.90</p>', buy: '<button>Place order</button>' }),
  'no-slash': () => checkout('no-slash', `<label>Kartennr. <input name="number" placeholder="Kartennummer"></label><label>Ablaufdatum (MMJJ) <input name="exp" maxlength="4"></label><label>CVV <input name="cvc"></label>${holder}`),
  selects: () => checkout('selects', `<label>Kreditkartennummer <input name="number"></label><label>Gültig bis <select name="m"><option value="">Monat</option>${months.map((m, i) => `<option value="${i + 1}">${String(i + 1).padStart(2, '0')} - ${m}</option>`).join('')}</select><select name="y"><option value="">Jahr</option>${years.map(y => `<option value="${y}">${y}</option>`).join('')}</select></label><label>Kartenprüfnummer <input name="cvc"></label>${holder}`),
  'two-fields': () => checkout('two-fields', `<label>Kartennummer <input name="number"></label><input name="m" placeholder="MM" maxlength="2"><input name="y" placeholder="JJ" maxlength="2"><label>CVC <input name="cvc"></label>${holder}`),
  split: () => checkout('split', `<fieldset class="row" style="width:480px">Kartennummer ${[1, 2, 3, 4].map(i => `<input name="n${i}" maxlength="4" aria-label="Block ${i}">`).join('')}</fieldset><label>Gültig bis <input name="exp" placeholder="MM / JJ"></label><label>CVC <input name="cvc"></label>${holder}`, { script: "const n=[...document.querySelectorAll('.row input')];n.forEach((e,i)=>e.oninput=()=>e.value.length===4&&n[i+1]?.focus())" }),
  format: () => checkout('format', `<label>Kartennummer <input id="n" name="number" maxlength="19" inputmode="numeric"></label><label>Gültig bis <input id="x" name="exp" maxlength="5" placeholder="MM/JJ"></label><label>CVC <input name="cvc" type="password" maxlength="4"></label>${holder}`, { script: `${CONTROLLED}controlled(n,v=>v.replace(/\\D/g,'').slice(0,16).replace(/(.{4})(?=.)/g,'$1 '));controlled(x,v=>{const d=v.replace(/\\D/g,'').slice(0,4);return d.length>2?d.slice(0,2)+'/'+d.slice(2):d})` }),
  stripe: (_q, other) => checkout('stripe', `<iframe name="__privateStripeFrame1" title="Sicherer Eingaberahmen für Kartennummer" src="${other}/field?f=number&k=cardnumber&a=cc-number" height="60"></iframe><iframe name="__privateStripeFrame2" src="${other}/field?f=exp&k=exp-date&a=cc-exp&p=MM%20%2F%20JJ" height="60"></iframe><iframe name="__privateStripeFrame3" src="${other}/field?f=cvc&k=cvc&a=cc-csc" height="60"></iframe><iframe src="${other}/__blank" width="1" height="1"></iframe><label>Name auf der Karte <input name="holder"></label><p id="msg" role="alert"></p>`, { script: collect('stripe').replace("pay.name?.value||", '') }),
  'stripe-one': (_q, other) => checkout('stripe-one', `<iframe name="__privateStripeFrame9" title="Sicherer Eingaberahmen für Zahlungen" src="${other}/field?all=1" width="460" height="340"></iframe><p id="msg" role="alert"></p>`, { script: collect('stripe-one').replace(/name:[^,]*,/, ''), buy: '<button>Jetzt 12,90 € zahlen</button>' }),
  adyen: (_q, other) => checkout('adyen', `<div class="adyen-checkout__card-input"><span>Kartennummer</span><iframe class="js-iframe" title="Iframe für Kartennummer" src="${other}/field?f=number&t=encryptedCardNumber" height="60"></iframe><span>Ablaufdatum</span><iframe class="js-iframe" src="${other}/field?f=exp&t=encryptedExpiryDate&p=MM%2FJJ" height="60"></iframe><span>Sicherheitscode</span><iframe class="js-iframe" src="${other}/field?f=cvc&t=encryptedSecurityCode" height="60"></iframe></div><label>Name auf der Karte <input name="holder"></label><p id="msg" role="alert"></p>`, { script: collect('adyen').replace("pay.name?.value||", '') }),
  mollie: (_q, other) => checkout('mollie', `<iframe name="cardHolder-input" src="${other}/field?f=name&component=cardHolder" height="60"></iframe><iframe name="cardNumber-input" src="${other}/field?f=number&component=cardNumber" height="60"></iframe><iframe name="expiryDate-input" src="${other}/field?f=exp&component=expiryDate" height="60"></iframe><iframe name="verificationCode-input" src="${other}/field?f=cvc&component=verificationCode" height="60"></iframe><p id="msg" role="alert"></p>`, { script: collect('mollie').replace(/name:[^,]*,/, '') }),
  address: () => checkout('address', `<label>Straße und Hausnummer <input name="street" required></label><label>PLZ <input name="zip" required></label><label>Ort <input name="city" required></label><label>Gutscheincode <input name="coupon"></label><button type="submit" name="c" value="1">Einlösen</button><label>Kartennummer <input name="number"></label><label>Gültig bis <input name="exp" placeholder="MM/JJ"></label><label>CVC <input name="cvc"></label>${holder}`),
  method: () => checkout('method', `<label><input type="radio" name="how" value="sepa" checked> Lastschrift</label><label><input type="radio" name="how" value="card" id="card"> Kreditkarte</label><div id="box"></div>`, { script: `card.onchange=()=>setTimeout(()=>{box.innerHTML='<label>Kartennummer <input name="number"></label><label>Gültig bis <input name="exp" placeholder="MM/JJ"></label><label>CVC <input name="cvc"></label><label>Karteninhaber <input name="name"></label>'},1200)` }),
  terms: () => checkout('terms', `<label>Kartennummer <input name="number"></label><label>Gültig bis <input name="exp" placeholder="MM/JJ"></label><label>CVC <input name="cvc"></label>${holder}<label><input type="checkbox" name="terms" value="1" required style="width:auto"> Ich akzeptiere die AGB</label>`),
  dearer: () => checkout('dearer', `<label>Kartennummer <input name="number"></label><label>Gültig bis <input name="exp" placeholder="MM/JJ"></label><label>CVC <input name="cvc"></label>${holder}`, { total: '<p>Gesamtsumme: 14,90 €</p>' }),
  foreign: (_q, other) => checkout('foreign', `<iframe src="${other}/field?all=1" width="460" height="340"></iframe>`),
  bank: () => checkout('bank', `<label>Kartennummer <input name="number"></label><label>Gültig bis <input name="exp" placeholder="MM/JJ"></label><label>CVC <input name="cvc"></label>${holder}`),
};

/** One field (or a whole small form) of the payment provider, in its own frame. */
const fieldPage = q => {
  const says = `const tell=()=>document.querySelectorAll('input[data-f]').forEach(e=>parent.postMessage({field:e.dataset.f,value:e.value},'*'));addEventListener('input',tell)`;
  if (q.has('all')) return page('Zahlung', `<label>Kartennummer <input data-f="number" name="number" autocomplete="billing cc-number" placeholder="1234 1234 1234 1234"></label><label>Ablaufdatum <input data-f="exp" name="expiry" autocomplete="billing cc-exp" placeholder="MM / JJ"></label><label>Sicherheitscode <input data-f="cvc" name="cvc" autocomplete="billing cc-csc"></label><label>Vollständiger Name <input data-f="name" name="billingName"></label><label>Postleitzahl <input data-f="zip" name="postalCode" autocomplete="billing postal-code"></label><script>${says}</script>`);
  const attr = [q.get('k') && `name="${esc(q.get('k'))}"`, q.get('a') && `autocomplete="${esc(q.get('a'))}"`, q.get('t') && `data-fieldtype="${esc(q.get('t'))}"`, q.get('p') && `placeholder="${esc(q.get('p'))}"`].filter(Boolean).join(' ');
  // Stripe keeps a second, invisible field for the Tab key.
  return page('Feld', `<input data-f="${esc(q.get('f') || '')}" ${attr} style="width:240px"><input aria-hidden="true" tabindex="-1" autocomplete="cc-number" style="opacity:0;width:1px;height:1px;position:absolute"><script>${says}</script>`);
};

// ---------------------------------------------------------------- the two servers

const read = req => new Promise(resolve => { let text = ''; req.on('data', c => { text += c; if (text.length > 1e5) req.destroy(); }); req.on('end', () => resolve(Object.fromEntries(new URLSearchParams(text)))); });

/** Starts both servers; `port` 0 picks free ones. Used by the Playwright spec and by the command line. */
export async function startLab(port = 0) {
  const got = { logins: [], payments: [], cookies: [] };
  const passed = new Set();
  let site = '', other = '';
  const handle = async (req, res) => {
    const url = new URL(req.url, 'http://lab'), q = url.searchParams, [, area, shape] = url.pathname.split('/');
    const html = (text, status = 200) => { res.writeHead(status, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' }); res.end(text); };
    const json = body => { res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify(body)); };
    const go = to => (req.headers['x-spa'] ? json({ to }) : (res.writeHead(303, { location: to }), res.end()));
    if (area === '__got') return json(got);
    if (area === '__reset') { got.logins = []; got.payments = []; got.cookies = []; passed.clear(); return json({ ok: true }); }
    if (area === '__cookie') { got.cookies.push(url.search.slice(1)); return json({}); }
    if (area === '__blank') return html('<!doctype html><body></body>');
    if (area === 'shapes') return json({ logins: Object.keys(LOGIN), checkouts: Object.keys(CHECKOUT) });
    if (area === 'field') return html(fieldPage(q));
    if (area === 'home') return html(home(shape));
    if (area === 'confirm') return html(page('Danke', '<h1>Danke für deine Bestellung!</h1><p>Bestellung Nr. L-1001</p>'));
    if (area === 'declined') return html(page('Fehler', '<h1>Zahlung abgelehnt</h1><p>Deine Karte wurde abgelehnt.</p>'));
    if (area === '3ds') return html(page('Bestätigung', '<h1>Mastercard Identity Check</h1><p>Bitte bestätige die Zahlung in deiner Banking-App.</p><button>Bestätigen</button>'));
    if (area === 'login' && LOGIN[shape]) {
      if (req.method === 'GET') return html(LOGIN[shape](Number(q.get('step') || 1), q, other));
      const body = await read(req);
      const user = body.email ?? body.identifier ?? body.x1, password = body.password ?? body.x2, step = Number(q.get('step') || 0);
      got.logins.push({ shape, step, user: user === undefined ? null : user === USER, password: password === undefined ? null : password === PASSWORD, code: body.code === undefined ? null : body.code === CODE });
      if (shape.startsWith('wrong')) return req.headers['x-spa'] ? json({ error: true }) : go(`/login/${shape}?bad=1`);
      if (shape === 'two-step' && step === 1) return user === USER ? go('/login/two-step?step=2') : go('/login/two-step');
      if (step === 2 && shape.startsWith('code')) return body.code === CODE ? go(`/home/${shape}`) : go(`/login/${shape}?step=2`);
      const right = password === PASSWORD && (user === USER || shape === 'two-step');
      if (!right) return req.headers['x-spa'] ? json({ error: true }) : go(`/login/${shape}?bad=1`);
      return go(shape.startsWith('code') ? `/login/${shape}?step=2` : `/home/${shape}`);
    }
    if (area === 'kasse' && Object.hasOwn(CHECKOUT, shape)) {
      if (req.method === 'GET') return html(CHECKOUT[shape](q, other));
      const body = await read(req);
      const number = (body.number ?? [body.n1, body.n2, body.n3, body.n4].join('')).replace(/\D/g, '');
      const exp = (body.exp ?? `${String(body.m).padStart(2, '0')}${body.y}`).replace(/\D/g, '');
      const pay = { shape, last4: number.slice(-4), number: number === PAID || number === DECLINED, exp: ['1230', '122030'].includes(exp), cvc: body.cvc === '123', name: body.name === 'Test User' };
      for (const key of ['zip', 'city', 'street']) if (key in body) pay[key] = body[key];
      if (body.c) pay.coupon = true;
      got.payments.push(pay);
      if (!pay.number || !pay.exp || !pay.cvc) return req.headers['x-spa'] ? json({ error: 'Kartendaten unvollständig' }) : go(`/kasse/${shape}`);
      if (number === DECLINED) return req.headers['x-spa'] ? json({ error: 'Deine Karte wurde abgelehnt.' }) : go('/declined');
      return go(shape === 'bank' ? '/3ds' : '/confirm/L-1001');
    }
    return html(page('Nicht gefunden', '<h1>Nicht gefunden</h1>'), 404);
  };
  const listen = (at, host) => new Promise((resolve, reject) => { const s = createServer(handle); s.on('error', reject); s.listen(at, host, () => resolve(s)); });
  const a = await listen(port, '127.0.0.1');
  site = `http://127.0.0.1:${a.address().port}`;
  const b = await listen(port ? port + 1 : 0, '127.0.0.1');
  other = `http://localhost:${b.address().port}`;
  // `localhost` may be ::1 first: answer there as well.
  const c = await listen(b.address().port, '::1').catch(() => null);
  return { site, other, got, shapes: { logins: Object.keys(LOGIN), checkouts: Object.keys(CHECKOUT) }, stop: () => Promise.all([a, b, c].map(s => s && new Promise(done => { s.closeAllConnections?.(); s.close(done); }))) };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const lab = await startLab(Number(process.argv[2] || 4300));
  console.log(`form-lab: site ${lab.site}, other company ${lab.other}`);
}
