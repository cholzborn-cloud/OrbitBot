// A fake website with a login for live tests of `botctl browser login` (never a real account).
// Usage: node tests/web/fixtures/fake-login.mjs <port>
// Two servers: the app on http://localhost:<port> and its sign-in service on http://127.0.0.1:<port+1>,
// so the app redirects to another host like a real single sign-on (moodle → auth.schulportal.example).
// The sign-in asks in two steps: first the e-mail (autocomplete=username), then the password.
// Test values only: e-mail orbi-test@example.com, password Orbit-Test-2026!
import { createServer } from 'node:http';

const port = Number(process.argv[2] || 4271);
const authPort = port + 1;
const app = `http://localhost:${port}`;
const auth = `http://127.0.0.1:${authPort}`;
const USER = 'orbi-test@example.com';
const PASSWORD = 'Orbit-Test-2026!';
const sessions = new Set();

const page = (title, body) => `<!doctype html><html lang="de"><head><meta charset="utf-8"><title>${title}</title>
<style>body{font:16px system-ui;margin:40px auto;max-width:360px}input,button{display:block;width:100%;margin:8px 0;padding:8px;font:inherit}</style>
</head><body><h1>${title}</h1>${body}</body></html>`;

const form = req => new Promise(resolve => {
  let data = '';
  req.on('data', chunk => { data += chunk; if (data.length > 1e4) req.destroy(); });
  req.on('end', () => resolve(new URLSearchParams(data)));
});

const send = (res, status, html, headers = {}) => {
  res.writeHead(status, { 'content-type': 'text/html; charset=utf-8', ...headers });
  res.end(html);
};

const appHandler = (req, res) => {
  const url = new URL(req.url, app);
  const cookie = /sid=([a-f0-9]+)/.exec(req.headers.cookie || '')?.[1];
  if (url.pathname === '/callback') {
    const sid = url.searchParams.get('sid') || '';
    if (!sessions.has(sid)) return send(res, 403, page('Fehler', '<p>Ungültige Anmeldung.</p>'));
    return send(res, 302, '', { location: '/home', 'set-cookie': `sid=${sid}; Path=/; HttpOnly` });
  }
  if (cookie && sessions.has(cookie)) {
    return send(res, 200, page('Mein Bereich', `<p id="welcome">Angemeldet als ${USER}.</p><ul><li>Heft 1: Stockwerkbau</li><li>Heft 2: Passat</li></ul>`));
  }
  return send(res, 302, '', { location: `${auth}/login?back=${encodeURIComponent(`${app}/callback`)}` });
};
// localhost may resolve to ::1 or 127.0.0.1: listen on both loopbacks, never on a public interface.
createServer(appHandler).listen(port, '127.0.0.1');
createServer(appHandler).listen(port, '::1').on('error', () => {});

createServer(async (req, res) => {
  const url = new URL(req.url, auth);
  const back = url.searchParams.get('back') || `${app}/callback`;
  const hidden = `<input type="hidden" name="back" value="${back.replace(/"/g, '&quot;')}">`;
  if (req.method === 'GET' && url.pathname === '/login') {
    return send(res, 200, page('Anmelden', `<form method="post" action="/login">${hidden}
<label>E-Mail<input name="identifier" type="text" autocomplete="username"></label><button type="submit">Weiter</button></form>`));
  }
  if (req.method === 'POST' && url.pathname === '/login') {
    const body = await form(req);
    const user = body.get('identifier') || '';
    const back2 = body.get('back') || back;
    if (user !== USER) return send(res, 200, page('Anmelden', '<p id="error">Unbekannte E-Mail.</p>'));
    return send(res, 200, page('Passwort', `<form method="post" action="/password"><input type="hidden" name="back" value="${back2.replace(/"/g, '&quot;')}">
<label>Passwort<input name="pw" type="password" autocomplete="current-password"></label><button type="submit">Anmelden</button></form>`));
  }
  if (req.method === 'POST' && url.pathname === '/password') {
    const body = await form(req);
    if (body.get('pw') !== PASSWORD) return send(res, 200, page('Passwort', '<p id="error">Falsches Passwort.</p>'));
    const sid = [...crypto.getRandomValues(new Uint8Array(12))].map(b => b.toString(16).padStart(2, '0')).join('');
    sessions.add(sid);
    const target = new URL(body.get('back') || `${app}/callback`);
    target.searchParams.set('sid', sid);
    return send(res, 302, '', { location: target.href });
  }
  return send(res, 404, page('Nicht gefunden', ''));
}).listen(authPort, '127.0.0.1');

console.log(`fake-login: app ${app}, sign-in ${auth}`);
