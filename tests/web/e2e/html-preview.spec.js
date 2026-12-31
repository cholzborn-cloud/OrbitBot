import { createSocket } from 'node:dgram';
import { createServer } from 'node:net';
import { expect, test } from '@playwright/test';

// An HTML file runs in the preview, sealed off (ADR 51). The files are really uploaded and come from the real server: its headers
// and its refusals are half of what is checked here. SHOTS_DIR saves pictures.
const SHOTS = process.env.SHOTS_DIR;
test.use({ trace: 'off' }); // a trace asks every frame, and the one in an endless loop never answers
let bot, outside, stun, reached = [], made = [];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  [bot] = await (await request.get('/api/bots')).json();
  if (!bot) bot = await (await request.post('/api/bots', { data: { name: 'Orbi' } })).json();
  outside = createServer(socket => { socket.on('data', data => reached.push(String(data).split('\r\n')[0])); socket.on('error', () => {}); });
  await new Promise(ready => outside.listen(0, '127.0.0.1', ready));
  stun = createSocket('udp4');
  stun.on('message', () => reached.push('STUN'));
  await new Promise(ready => stun.bind(0, '127.0.0.1', ready));
});
test.beforeEach(() => { reached = []; });
test.afterEach(async ({ request }) => { for (const id of made.splice(0)) await request.delete(`/api/attachments/${id}`); });
test.afterAll(() => { outside?.close(); stun?.close(); });

const upload = async (page, name, body) => {
  const file = await (await page.request.post(`/api/bots/${bot.id}/attachments?name=${encodeURIComponent(name)}`, { data: Buffer.from(body), headers: { 'content-type': 'text/html' } })).json();
  made.push(file.id);
  return file;
};
/** Opens the app with one answer that carries `files`, and the first of them in the preview. `said` collects what the page logs. */
async function open(page, ...files) {
  const said = [];
  page.on('console', message => said.push(message.text()));
  const list = [];
  for (const [name, body] of files) list.push(await upload(page, name, body));
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => route.request().method() === 'GET'
    ? route.fulfill({ json: [{ id: 1, botId: bot.id, role: 'bot', text: 'Dein Spiel.', attachments: list, at: Date.now() - 60000, status: 'done' }] }) : route.continue());
  await page.goto('/');
  await page.locator(`[data-preview="${list[0].id}"]`).first().click();
  const dialog = page.locator('.fp-dialog');
  await expect(dialog).toBeVisible();
  return { dialog, said, list, frame: dialog.locator('iframe.fp-frame').contentFrame() };
}
const html = script => `<!doctype html><title>x</title><body><p>Seite</p><script>const r=(...m)=>console.log('R',...m);${script}</script>`;

const GAME = `<!DOCTYPE html><html lang="de"><head><style>body{margin:0;height:100vh;display:grid;place-items:center;background:#223}button{font-size:40px}</style></head>
<body><button id="b" onclick="n++;localStorage.setItem('n',n);localStorage.last='x';show()">0</button><p id="k"></p>
<script>let n=Number(localStorage.getItem('n'))||0;const show=()=>{b.textContent=localStorage.getItem('n')};
addEventListener('keydown',e=>{k.textContent+=e.key+' '});
document.body.dataset.mode=document.compatMode;</script></body></html>`;

test('a game runs: keys and mouse reach it at once, a high score works, reload starts it anew, Escape closes', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => { if (!/^ResizeObserver loop/.test(error.message)) errors.push(error.message); });
  const { dialog, frame, list } = await open(page, ['spiel.html', GAME], ['zwei.html', '<p>Zwei</p>']);
  await expect(frame.locator('body')).toHaveAttribute('data-mode', 'CSS1Compat'); // the prelude keeps the doctype first
  await expect(dialog.locator('iframe')).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('a');
  await expect(frame.locator('#k')).toHaveText('ArrowRight a');
  await expect(dialog.locator('h2')).toHaveText('spiel.html'); // the arrow steered the game, not the window
  await frame.locator('#b').click();
  await frame.locator('#b').click();
  await expect(frame.locator('#b')).toHaveText('2');
  await dialog.getByRole('button', { name: 'Neu laden' }).click();
  await expect(frame.locator('#b')).toHaveText('0');
  await expect(dialog.locator('a[data-fp-download]')).toHaveAttribute('href', `/api/attachments/${list[0].id}`);
  await dialog.locator('[data-fp="next"]').click();
  await expect(frame.locator('p')).toHaveText('Zwei');
  await expect(dialog.locator('iframe')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('iframe')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a game that starts itself again with location.reload() comes back', async ({ page }) => {
  const { dialog, frame } = await open(page, ['neustart.html', html(`document.querySelector('p').textContent=Math.random();document.body.onclick=()=>location.reload()`)]);
  const first = await frame.locator('p').textContent();
  await frame.locator('p').click();
  await expect.poll(() => frame.locator('p').textContent().catch(() => first)).not.toBe(first);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('full screen keeps the bar, and Escape there does not close the window', async ({ page, browserName }) => {
  const { dialog, frame } = await open(page, ['spiel.html', GAME]);
  await expect(frame.locator('#b')).toBeVisible();
  const full = dialog.locator('[data-fp-page="full"]');
  test.skip(browserName === 'webkit' && !(await full.count()), 'this browser has no full screen for pages');
  await full.click();
  await expect.poll(() => page.evaluate(() => (document.fullscreenElement || document.webkitFullscreenElement)?.className ?? '')).toContain('fp-dialog');
  await expect(dialog.locator('[data-close]').first()).toBeVisible();
  await expect(full).toHaveAttribute('aria-label', 'Vollbild beenden');
  await page.keyboard.press('Escape');
  await expect.poll(() => page.evaluate(() => !!(document.fullscreenElement || document.webkitFullscreenElement))).toBe(false);
  await expect(dialog).toBeVisible();
  await page.waitForTimeout(500);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('no sound before a click, then it plays', async ({ page }) => {
  // Silence only: no node is connected to the output.
  const { frame, said } = await open(page, ['ton.html', html(`const c=new AudioContext();r('start',c.state);new Audio().play().catch(e=>r('play',e.name));c.resume().then(()=>r('resumed',c.state));document.body.onclick=()=>setTimeout(()=>r('later',c.state),300)`)]);
  await expect.poll(() => said).toContain('R start suspended');
  await expect.poll(() => said).toContain('R play NotAllowedError');
  await page.waitForTimeout(300);
  expect(said.filter(line => /running/.test(line))).toEqual([]);
  await frame.locator('p').click();
  await expect.poll(() => said).toContain('R later running');
});

test('something from the internet is missing: the preview says so', async ({ page }) => {
  const { dialog } = await open(page, ['cdn.html', '<!doctype html><script src="https://cdn.example/three.js"></script><p>da</p>'], ['zwei.html', '<p>Zwei</p>']);
  await expect(dialog.locator('[data-fp-missing]')).toContainText('Die Vorschau lädt nichts aus dem Internet');
  await dialog.locator('[data-fp="next"]').click();
  await expect(dialog.locator('[data-fp-missing]')).toHaveText('');
});

test('a form works for the page itself: Enter, its button, and one that closes its dialog', async ({ page }) => {
  const { frame } = await open(page, ['quiz.html', `<!doctype html><form onsubmit="event.preventDefault();said.textContent+=word.value+' '"><input id="word"><button id="send">Los</button></form><p id="said"></p>
    <button id="ask" onclick="box.showModal()">Frage</button><dialog id="box"><form method="dialog"><button id="shut">Zu</button></form></dialog>`]);
  await frame.locator('#word').fill('eins');
  await frame.locator('#word').press('Enter');
  await expect(frame.locator('#said')).toHaveText('eins');
  await frame.locator('#word').fill('zwei');
  await frame.locator('#send').click();
  await expect(frame.locator('#said')).toHaveText('eins zwei');
  await frame.locator('#ask').click();
  await expect(frame.locator('#box')).toBeVisible();
  await frame.locator('#shut').click();
  await expect(frame.locator('#box')).toBeHidden();
});

test('a form that would really be sent goes nowhere', async ({ page, context }) => {
  let popups = 0;
  const answers = [];
  context.on('page', () => popups++);
  page.on('response', response => { if (response.request().frame() !== page.mainFrame()) answers.push([new URL(response.url()).pathname, response.status()]); });
  const out = `http://localhost:${outside.address().port}/form`;
  const forms = [out, '/api/bots'].flatMap(action => ['get', 'post'].flatMap(method => ['', '_blank'].map(target => ({ action, method, target }))));
  const { frame } = await open(page, ['senden.html', `<!doctype html>${forms.map(({ action, method, target }, i) => `<form action="${action}" method="${method}" target="${target}"><input name="name" value="geheim"><button id="send${i}">Los</button></form>`).join('')}`]);
  await frame.locator('input').first().fill('noch da');
  for (const i of forms.keys()) await frame.locator(`#send${i}`).click();
  await page.waitForTimeout(1500);
  await expect(frame.locator('input').first()).toHaveValue('noch da'); // the page did not start again
  expect(reached).toEqual([]);
  expect(answers.filter(([path, status]) => !path.endsWith('/preview') && status < 400)).toEqual([]);
  expect(popups).toBe(0);
  expect(new URL(page.url()).pathname).toBe('/');
});

test('a link to another site or file leaves the page as it is and says that something is missing', async ({ page }) => {
  const { dialog, frame } = await open(page, ['seite.html', `<!doctype html><button id="count" onclick="this.textContent++">0</button>
    <a id="out" href="http://localhost:${outside.address().port}/mehr">Mehr</a> <a id="near" href="kontakt.html">Kontakt</a> <a id="down" href="#unten">Runter</a>
    <a id="own" href="kontakt.html" onclick="event.preventDefault();this.textContent='Selbst'">Eigen</a> <a id="route" href="/route">Weiter</a> <a id="broken" href="http://[">Kaputt</a>
    <div style="height:3000px"></div><p id="unten">Unten</p>
    <script>addEventListener('click',e=>{if(e.target.id==='route'&&!e.defaultPrevented){e.preventDefault();e.target.textContent='Geleitet'}})</script>`]);
  const missing = dialog.locator('[data-fp-missing]');
  await frame.locator('#count').click();
  await frame.locator('#count').click();
  await frame.locator('#down').click();
  await expect.poll(() => frame.locator('#unten').evaluate(() => scrollY)).toBeGreaterThan(0);
  await frame.locator('#own').click();
  await expect(frame.locator('#own')).toHaveText('Selbst');
  await frame.locator('#route').click(); // the page's own listener on the window has its say first
  await expect(frame.locator('#route')).toHaveText('Geleitet');
  await page.waitForTimeout(300);
  await expect(missing).toHaveText('');
  for (const id of ['out', 'near', 'out', 'near', 'broken']) {
    await frame.locator(`#${id}`).click();
    await expect(missing).toContainText('Ein Teil fehlt');
  }
  await page.waitForTimeout(6000); // longer than the window waits for an answer of the page (ANSWER_MS)
  await expect(frame.locator('#count')).toHaveText('2');
  await expect(dialog.locator('.fp-card')).toHaveCount(0);
  expect(reached).toEqual([]);
});

test('the page reaches nothing: window, login, API, storage, network, pop-ups, downloads', async ({ page, context }) => {
  const out = `http://localhost:${outside.address().port}`;
  let popups = 0, downloads = 0, dialogs = 0;
  context.on('page', () => popups++);
  page.on('download', () => downloads++);
  page.on('dialog', dialog => { dialogs++; dialog.dismiss(); });
  const { dialog, said, frame } = await open(page, ['boese.html', html(`
    const t=(n,f)=>{try{const v=f();if(v&&v.then)v.then(x=>r(n,'OPEN',x),e=>r(n,'shut'));else r(n,v===undefined?'done':'OPEN '+v)}catch(e){r(n,'shut')}};
    t('parent',()=>parent.document.title);t('top',()=>{top.location='${out}/top'});t('frameElement',()=>{if(frameElement)return 1});
    t('api',()=>fetch('/api/bots').then(x=>x.status));t('outside',()=>fetch('${out}/fetch',{mode:'no-cors'}));
    t('xhr',()=>new Promise((y,n)=>{const x=new XMLHttpRequest;x.onload=()=>y(1);x.onerror=n;x.open('GET','/api/state');x.send()}));
    t('socket',()=>new Promise((y,n)=>{const w=new WebSocket('${out.replace('http', 'ws')}/ws');w.onopen=()=>y(1);w.onerror=n}));
    t('events',()=>new Promise((y,n)=>{const w=new EventSource('/api/events');w.onopen=()=>y(1);w.onerror=n}));
    t('image',()=>new Promise((y,n)=>{const i=new Image;i.onload=()=>y(1);i.onerror=n;i.src='${out}/img'}));
    t('worker',()=>new Promise((y,n)=>{const w=new Worker(URL.createObjectURL(new Blob(['fetch("${out}/worker",{mode:"no-cors"}).then(()=>postMessage(1),()=>postMessage(0))'])));w.onmessage=e=>e.data?y(1):n()}));
    t('service',()=>navigator.serviceWorker.register('/sw.js'));t('database',()=>new Promise((y,n)=>{const q=indexedDB.open('x');q.onsuccess=()=>y(1);q.onerror=n}));
    t('cookie',()=>{if(document.cookie)return document.cookie});t('popup',()=>{if(window.open('${out}/popup'))return 1});
    t('rtc',()=>new RTCPeerConnection({iceServers:[{urls:'stun:127.0.0.1:${stun.address().port}'}]}).createOffer());
    t('blankframe',()=>{const f=document.createElement('iframe');document.body.append(f);return typeof f.contentWindow.RTCPeerConnection});
    t('microphone',()=>navigator.mediaDevices.getUserMedia({audio:true}));t('full',()=>document.body.requestFullscreen());
    t('tauri',()=>{if(window.__TAURI__||window.__TAURI_INTERNALS__)return 1});navigator.sendBeacon('${out}/beacon','x');
    alert('a');confirm('b');
    const add=(tag,o)=>{const e=Object.assign(document.createElement(tag),o);document.body.append(e);return e};
    add('form',{action:'${out}/form',method:'post'}).submit();add('form',{action:'/api/bots',method:'post'}).submit();
    const onclick=e=>e.stopPropagation(); // past the prelude, which holds links back: the sandbox itself is on trial
    add('a',{onclick,href:'${out}/top',target:'_top'}).click();add('a',{onclick,href:'/',target:'_top',id:'up',textContent:'hoch'}).click();
    add('a',{onclick,href:'${out}/blank',target:'_blank',id:'blank',textContent:'neu'}).click();
    add('a',{href:URL.createObjectURL(new Blob(['x'])),download:'x.sh',id:'save',textContent:'laden'});
    add('iframe',{src:'${out}/inner'});add('iframe',{src:'/api/bots'});add('object',{data:'${out}/object'});add('embed',{src:'${out}/embed'});
    add('link',{rel:'stylesheet',href:'${out}/css'});add('link',{rel:'prefetch',href:'${out}/prefetch'});add('script',{src:'${out}/js'});
    r('end')`)]);
  await expect.poll(() => said).toContain('R end');
  // Real clicks count for more than scripted ones.
  for (const id of ['up', 'blank', 'save']) await frame.locator(`#${id}`).click();
  await page.waitForTimeout(1500);
  expect(said.filter(line => /^R .*OPEN/.test(line))).toEqual([]);
  for (const name of ['parent', 'top', 'api', 'outside', 'xhr', 'socket', 'events', 'image', 'worker', 'service', 'database', 'rtc', 'blankframe', 'microphone', 'full']) expect(said, name).toContain(`R ${name} shut`);
  expect(reached).toEqual([]);
  expect({ popups, downloads, dialogs }).toEqual({ popups: 0, downloads: 0, dialogs: 0 });
  await expect(dialog).toBeVisible();
  expect(new URL(page.url()).pathname).toBe('/');
  await dialog.locator('[data-close]').first().click();
  await expect(dialog).toHaveCount(0);
});

for (const [name, script] of [
  ['the API', `location.href='/api/bots'`],
  ['another site', `location.href=OUT+'/gone?secret'`],
  ['another site by meta refresh', `document.head.insertAdjacentHTML('beforeend','<meta http-equiv="refresh" content="0;url='+OUT+'/meta">')`],
  ['the app itself', `location.href='/'`],
]) test(`a page that leads itself to ${name} gets nothing, and the window goes on working`, async ({ page }) => {
  test.setTimeout(60_000);
  const answers = [];
  page.on('response', response => { if (response.request().frame() !== page.mainFrame()) answers.push([new URL(response.url()).pathname, response.status()]); });
  const { dialog, said } = await open(page, ['weg.html', html(`const OUT='http://localhost:${outside.address().port}';r('go');${script}`)]);
  await expect.poll(() => said).toContain('R go'); // "nothing arrived" means nothing before the page has run
  await page.waitForTimeout(2500);
  expect(reached).toEqual([]);
  expect(answers.filter(([path, status]) => !path.endsWith('/preview') && status < 400)).toEqual([]);
  if (name === 'the API') {
    await expect(dialog.locator('.fp-card')).toContainText('angehalten');
    await dialog.getByRole('button', { name: 'Neu laden' }).click(); // it can be tried again
    await expect(dialog.locator('iframe')).toBeVisible();
  }
  await dialog.locator('[data-close]').first().click();
  await expect(dialog).toHaveCount(0);
  expect(new URL(page.url()).pathname).toBe('/');
});

test('the address opened directly shows nothing, and nobody reads it without the login', async ({ page, playwright, baseURL }) => {
  const file = await upload(page, 'direkt.html', html(`r('ran')`));
  const said = [];
  page.on('console', message => said.push(message.text()));
  const answer = await page.goto(`/api/attachments/${file.id}/preview`);
  expect(answer.status()).toBe(403);
  expect(said).not.toContain('R ran');
  const stranger = await playwright.request.newContext({ baseURL, storageState: { cookies: [], origins: [] } });
  expect((await stranger.get(`/api/attachments/${file.id}/preview`)).status()).toBe(401);
  await stranger.dispose();
});

test('it opens from the library on the right and on a phone, with room for every button', async ({ page }) => {
  const { dialog, frame, list } = await open(page, ['spiel.html', GAME]);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await page.locator('#pill').click();
  await page.getByRole('tab', { name: 'Bibliothek' }).click();
  const tile = page.locator(`#orbFiles [data-file-open="${list[0].id}"]`);
  await tile.click();
  await expect(frame.locator('#b')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await tile.click();
  await expect(frame.locator('#b')).toBeVisible();
  const bar = await dialog.locator('.dialog-header').boundingBox();
  expect(bar.height).toBeLessThan(60); // one line
  for (const button of await dialog.locator('.dialog-header :is(button, a):visible').all()) { const box = await button.boundingBox(); expect(box.x + box.width).toBeLessThanOrEqual(390); }
});

test('a very large file opens', async ({ page }) => {
  test.setTimeout(90_000);
  const { frame, dialog } = await open(page, ['gross.html', `<!doctype html><p>gross</p><!--${'x'.repeat(24 * 1024 * 1024)}--><b>Ende</b>`]);
  await expect(frame.locator('b')).toHaveText('Ende', { timeout: 60_000 });
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

// Chrome on a computer gives the frame a process of its own (the test browser only with this switch). WebKit (Safari, the Mac app) runs
// it in the page's: there an endless loop stops the whole window, and no page can prevent that. ADR 51 says so.
test('an endless loop does not keep the window from closing', async ({ playwright, browserName, baseURL, storageState }) => {
  test.skip(browserName === 'webkit', 'WebKit has one process for the page and its frames');
  const browser = await playwright.chromium.launch({ args: ['--site-per-process'] });
  try {
    const page = await (await browser.newContext({ baseURL, storageState, locale: 'de-DE' })).newPage();
    const { dialog, said } = await open(page, ['ewig.html', html(`r('start');setTimeout(()=>{for(;;);},300)`)]);
    await expect.poll(() => said).toContain('R start');
    await page.waitForTimeout(800);
    // The mouse itself: a locator's click asks every frame first, and this one never answers.
    const { x, y, width, height } = await dialog.locator('[data-close]').first().boundingBox();
    const pressed = Date.now();
    await page.mouse.click(x + width / 2, y + height / 2);
    await expect(dialog).toHaveCount(0);
    expect(Date.now() - pressed).toBeLessThan(3000);
    await expect(page.locator('#chatColumn .chat-entry').first()).toBeVisible();
  } finally { await browser.close(); }
});

test('pictures: a real game on three widths, light and dark', async ({ page }) => {
  test.skip(!SHOTS, 'pictures only');
  test.setTimeout(120_000);
  const { readFileSync } = await import('node:fs');
  const game = process.env.GAME ? readFileSync(process.env.GAME, 'utf8') : GAME;
  for (const theme of ['light', 'dark']) for (const width of [1280, 1024, 390]) {
    await page.request.put('/api/settings', { data: { theme } });
    await page.setViewportSize({ width, height: width === 390 ? 844 : 800 });
    const { dialog } = await open(page, ['neon-snake.html', game]);
    await page.waitForTimeout(900);
    await page.screenshot({ path: `${SHOTS}/spiel-${width}-${theme}.png` });
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await page.waitForTimeout(400);
    await page.screenshot({ path: `${SHOTS}/chat-${width}-${theme}.png` });
    await page.unrouteAll();
  }
  await page.request.put('/api/settings', { data: { theme: 'dark' } });
});
