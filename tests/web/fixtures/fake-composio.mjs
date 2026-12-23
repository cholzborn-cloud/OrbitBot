// A stand-in for Composio v3.1 for the step 7 tests. Dependency-free Node ESM, loopback only, sends nothing anywhere.
//
//   node tests/web/fixtures/fake-composio.mjs [port]      (default 7422)
//   COMPOSIO_API_URL=http://127.0.0.1:7422   with the vault key ak_valid_test_key_123
//
// Composio routes (header x-api-key must be the test key, else 401; the path may start with /api/v3.1):
//   GET  /auth_configs[?toolkit_slug=X&limit=N]   POST /auth_configs     (the key check of PUT /api/setup/composio uses limit=1)
//   GET  /toolkits[?search=Q]   GET /toolkits/{slug}   GET /tools/{slug}   GET /connected_accounts
//   POST /connected_accounts/link {auth_config_id}    makes an INITIATED account and a https://fake.invalid/link/<id> URL
//   DELETE /connected_accounts/{id}
//   POST /tools/execute/{slug}            (a fake mail, calendar and send/reply backend held in memory)
//   POST /files/upload/request {toolkit_slug, tool_slug, filename, mimetype, md5}
//                                         answers {key, new_presigned_url} pointing at PUT /__upload/{key} below
//     answers 400 "connected account not active" when the toolkit has no ACTIVE account (a lost mailbox),
//     401 only in mode auth_error (the KEY was rejected, not the account)
// Control routes, loopback clients only, no key:
//   POST /__accounts {accounts:[{toolkit, status: ACTIVE|INITIATED|EXPIRED|FAILED, alias?, id?}]}   replace the account list
//   GET  /__accounts                      the account list
//   POST /__connect/{id}                  INITIATED -> ACTIVE (the user finished signing in)
//   POST /__inbox   {id?, from, subject, body, threadId?, account?: "gmail"|"outlook", autoSubmitted?}  add a mail
//   GET  /__sent    what the Orbi sent or replied, and the uploaded files (also GET /__inbox, GET /__calls)
//   PUT  /__upload/{key}                  the signed upload address of a file (raw bytes, kept in memory)
//   POST /__mode    {mode: "ok"|"auth_error"|"quota"|"upstream_error"}   how /tools/execute answers
//   POST /__reset   empty everything
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const KEY = 'ak_valid_test_key_123';
const here = dirname(fileURLToPath(import.meta.url));
// One source of truth for the tool parameter names: composio-params.json (W1-MAIL corrects it there).
const tools = JSON.parse(readFileSync(join(here, 'composio-params.json'), 'utf8')).tools;
const toolOf = slug => (Object.hasOwn(tools, slug) ? tools[slug] : undefined);
const port = Number(process.argv[2] || process.env.PORT || 7422);

const state = { inbox: [], sent: [], replied: [], calls: [], uploads: [], mode: 'ok', counter: 0 };
const defaultAccounts = () => [
  { id: 'ca_fake_gmail', status: 'ACTIVE', toolkit: { slug: 'gmail' }, alias: 'test-gmail@example.com', created_at: '2026-12-01T08:00:00Z' },
  { id: 'ca_fake_outlook', status: 'ACTIVE', toolkit: { slug: 'outlook' }, alias: 'test-outlook@example.com', created_at: '2026-12-01T08:00:00Z' },
  { id: 'ca_fake_googlecalendar', status: 'ACTIVE', toolkit: { slug: 'googlecalendar' }, alias: 'test-gmail@example.com', created_at: '2026-12-01T08:00:00Z' },
];
let accounts = defaultAccounts();
const toolkitNames = new Map([['gmail', 'Gmail'], ['outlook', 'Outlook'], ['googlecalendar', 'Google Calendar']]);
const accountStatuses = ['ACTIVE', 'INITIATED', 'EXPIRED', 'FAILED'];
const SLUG = /^[a-z0-9_-]{1,64}$/;

const send = (res, status, body) => {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
};
const readBody = req => new Promise(resolve => {
  let text = '';
  req.on('data', chunk => { text += chunk; });
  req.on('end', () => { try { resolve(text ? JSON.parse(text) : {}); } catch { resolve({}); } });
});
const readRaw = req => new Promise(resolve => {
  const chunks = [];
  req.on('data', chunk => { chunks.push(chunk); });
  req.on('end', () => resolve(Buffer.concat(chunks)));
});
const isLoopback = req => ['127.0.0.1', '::1', '::ffff:127.0.0.1'].includes(req.socket.remoteAddress);
const toolkitEntry = slug => ({ slug, name: toolkitNames.get(slug), composio_managed_auth_schemes: ['OAUTH2'], meta: { description: `${toolkitNames.get(slug) ?? slug} tools`, tools_count: 2 } });
const authConfig = slug => ({ id: `ac_fake_${slug}`, status: 'ENABLED', is_composio_managed: true, toolkit: { slug } });
const executed = (data, extra = {}) => ({ successful: true, data, error: null, log_id: `log_${++state.counter}`, ...extra });

/** A mail of the inbox in the shape of its toolkit. */
function mailFor(mail, toolkit) {
  if (toolkit === 'gmail') {
    return {
      messageId: mail.id, threadId: mail.threadId, sender: mail.from, subject: mail.subject,
      messageText: mail.body, labelIds: ['INBOX'], messageTimestamp: mail.date,
      ...(mail.autoSubmitted ? { headers: { 'Auto-Submitted': 'auto-generated' } } : {}),
    };
  }
  return {
    id: mail.id, conversationId: mail.threadId, subject: mail.subject, bodyPreview: mail.body.slice(0, 120),
    body: { contentType: 'text', content: mail.body }, receivedDateTime: mail.date,
    from: { emailAddress: { address: mail.from } },
    ...(mail.autoSubmitted ? { internetMessageHeaders: [{ name: 'Auto-Submitted', value: 'auto-generated' }] } : {}),
  };
}

function execute(slug, args, accountId) {
  const tool = toolOf(slug);
  if (!tool) return [404, { error: { message: `Tool ${slug} not found`, status: 404 } }];
  if (state.mode === 'auth_error') return [401, { error: { message: 'Connected account is expired or revoked', status: 401 } }];
  if (state.mode === 'quota') return [429, { error: { message: 'Monthly quota exceeded', status: 429 } }];
  if (state.mode === 'upstream_error') return [502, { error: { message: 'Upstream provider error', status: 502 } }];
  const usable = accountId
    ? accounts.some(account => account.id === accountId && account.status === 'ACTIVE')
    : accounts.some(account => account.toolkit.slug === tool.toolkit && account.status === 'ACTIVE');
  if (!usable) return [400, { error: { message: 'connected account not active', status: 400 } }];
  state.calls.push({ slug, arguments: args, at: new Date().toISOString() });
  for (const name of tool.required || []) {
    if (args?.[name] === undefined) return [400, { error: { message: `Missing required parameter: ${name}`, status: 400 } }];
  }
  const own = tool.toolkit;
  switch (slug) {
    case 'GMAIL_FETCH_EMAILS': {
      const max = Number(args.max_results) || 10;
      return [200, executed({ messages: state.inbox.filter(mail => mail.account === own).slice(-max).reverse().map(mail => mailFor(mail, own)) })];
    }
    case 'OUTLOOK_LIST_MESSAGES': {
      const max = Number(args.top) || 10;
      return [200, executed({ value: state.inbox.filter(mail => mail.account === own).slice(-max).reverse().map(mail => mailFor(mail, own)) })];
    }
    case 'GMAIL_REPLY_TO_THREAD':
      state.replied.push({ slug, threadId: args.thread_id, body: args.message_body, to: args.recipient_email ?? null, attachment: args.attachment ?? null });
      return [200, executed({ id: `sent_${++state.counter}`, threadId: args.thread_id })];
    case 'OUTLOOK_REPLY_EMAIL':
      state.replied.push({ slug, messageId: args.message_id, body: args.comment });
      return [200, executed({ id: `sent_${++state.counter}` })];
    case 'GMAIL_SEND_EMAIL':
      state.sent.push({ slug, to: args.recipient_email, subject: args.subject, body: args.body });
      return [200, executed({ id: `sent_${++state.counter}`, threadId: `t_${state.counter}` })];
    case 'OUTLOOK_SEND_EMAIL':
      state.sent.push({ slug, to: args.to_email, subject: args.subject, body: args.body });
      return [200, executed({ id: `sent_${++state.counter}` })];
    case 'OUTLOOK_LIST_EVENTS':
      return [200, executed({ value: [{ id: 'ev_1', subject: 'Zahnarzt', start: { dateTime: '2026-12-10T09:00:00' }, end: { dateTime: '2026-12-10T10:00:00' } }] })];
    case 'GOOGLECALENDAR_EVENTS_LIST':
      return [200, executed({ items: [{ id: 'ev_1', summary: 'Zahnarzt', start: { dateTime: '2026-12-10T09:00:00+01:00' }, end: { dateTime: '2026-12-10T10:00:00+01:00' } }] })];
    default:
      return [200, executed({})];
  }
}

async function handle(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  const path = url.pathname.replace(/^\/api\/v3(\.1)?/, '') || '/';
  const parts = path.split('/').filter(Boolean);

  if (path.startsWith('/__')) {
    if (!isLoopback(req)) return send(res, 403, { error: 'loopback only' });
    if (req.method === 'POST' && path === '/__inbox') {
      const body = await readBody(req);
      if (!body.from || !body.subject) return send(res, 400, { error: 'from and subject are required' });
      const mail = {
        id: body.id || `m_${++state.counter}`, threadId: body.threadId || `t_${state.counter}`, from: body.from,
        subject: String(body.subject), body: String(body.body ?? ''), account: body.account === 'outlook' ? 'outlook' : 'gmail',
        autoSubmitted: !!body.autoSubmitted, date: body.date || new Date().toISOString(),
      };
      state.inbox.push(mail);
      return send(res, 200, { ok: true, mail });
    }
    if (req.method === 'GET' && path === '/__inbox') return send(res, 200, { inbox: state.inbox });
    if (req.method === 'GET' && path === '/__sent') return send(res, 200, { sent: state.sent, replied: state.replied, uploads: state.uploads.filter(upload => upload.text !== null) });
    if (req.method === 'PUT' && parts[0] === '__upload' && parts[1]) {
      const upload = state.uploads.find(item => item.key === parts[1]);
      if (!upload) return send(res, 404, { error: 'unknown upload key' });
      const bytes = await readRaw(req);
      Object.assign(upload, { size: bytes.length, text: bytes.toString('utf8'), contentType: req.headers['content-type'] ?? null });
      return send(res, 200, { ok: true });
    }
    if (req.method === 'GET' && path === '/__calls') return send(res, 200, { calls: state.calls });
    if (req.method === 'POST' && path === '/__mode') {
      const { mode } = await readBody(req);
      if (!['ok', 'auth_error', 'quota', 'upstream_error'].includes(mode)) return send(res, 400, { error: 'unknown mode' });
      state.mode = mode;
      return send(res, 200, { ok: true, mode });
    }
    if (req.method === 'GET' && path === '/__accounts') return send(res, 200, { accounts });
    if (req.method === 'POST' && path === '/__accounts') {
      const body = await readBody(req);
      const list = Array.isArray(body.accounts) ? body.accounts : null;
      if (!list || list.some(a => !a || !SLUG.test(String(a.toolkit)) || !accountStatuses.includes(a.status))) {
        return send(res, 400, { error: 'accounts: [{toolkit, status: ACTIVE|INITIATED|EXPIRED|FAILED}] is required' });
      }
      accounts = list.map(a => ({
        id: a.id && SLUG.test(String(a.id)) ? String(a.id) : `ca_fake_${++state.counter}`, status: a.status,
        toolkit: { slug: String(a.toolkit) }, alias: a.alias ? String(a.alias) : `test-${a.toolkit}@example.com`, created_at: new Date().toISOString(),
      }));
      return send(res, 200, { ok: true, accounts });
    }
    if (req.method === 'POST' && parts[0] === '__connect' && parts[1]) {
      const account = accounts.find(a => a.id === parts[1]);
      if (!account) return send(res, 404, { error: 'unknown account' });
      account.status = 'ACTIVE';
      return send(res, 200, { ok: true, account });
    }
    if (req.method === 'POST' && path === '/__reset') {
      Object.assign(state, { inbox: [], sent: [], replied: [], calls: [], uploads: [], mode: 'ok', counter: 0 });
      accounts = defaultAccounts();
      return send(res, 200, { ok: true });
    }
    return send(res, 404, { error: 'unknown control route' });
  }

  if (req.headers['x-api-key'] !== KEY) return send(res, 401, { error: { message: 'Invalid API key', status: 401 } });

  if (req.method === 'GET' && parts[0] === 'toolkits' && parts[1]) {
    const slug = parts[1];
    if (!toolkitNames.has(slug)) return send(res, 404, { error: { message: 'Toolkit not found' } });
    return send(res, 200, toolkitEntry(slug));
  }
  if (req.method === 'GET' && path === '/toolkits') {
    const search = (url.searchParams.get('search') || '').toLowerCase();
    const limit = Math.max(1, Number(url.searchParams.get('limit')) || 100);
    const items = [...toolkitNames.keys()].filter(slug => !search || slug.includes(search) || toolkitNames.get(slug).toLowerCase().includes(search));
    return send(res, 200, { items: items.slice(0, limit).map(toolkitEntry), next_cursor: null });
  }
  if (req.method === 'GET' && path === '/auth_configs') {
    const wanted = url.searchParams.get('toolkit_slug');
    const limit = Math.max(1, Number(url.searchParams.get('limit')) || 100);
    const slugs = wanted ? (SLUG.test(wanted) ? [wanted] : []) : [...toolkitNames.keys()];
    return send(res, 200, { items: slugs.slice(0, limit).map(authConfig), next_cursor: null });
  }
  if (req.method === 'POST' && path === '/auth_configs') {
    const body = await readBody(req);
    const slug = String(body.toolkit?.slug ?? '');
    if (!SLUG.test(slug)) return send(res, 400, { error: { message: 'toolkit.slug is required', status: 400 } });
    return send(res, 200, { auth_config: authConfig(slug) });
  }
  if (req.method === 'GET' && path === '/connected_accounts') return send(res, 200, { items: accounts, next_cursor: null });
  if (req.method === 'POST' && path === '/connected_accounts/link') {
    const body = await readBody(req);
    const slug = String(body.auth_config_id ?? '').replace(/^ac_fake_/, '');
    if (!SLUG.test(slug)) return send(res, 400, { error: { message: 'auth_config_id is required', status: 400 } });
    const id = `ca_fake_${++state.counter}`;
    accounts.push({ id, status: 'INITIATED', toolkit: { slug }, alias: `test-${slug}@example.com`, created_at: new Date().toISOString() });
    return send(res, 200, { redirect_url: `https://fake.invalid/link/${id}`, connected_account_id: id, expires_at: new Date(Date.now() + 600_000).toISOString() });
  }
  if (req.method === 'DELETE' && parts[0] === 'connected_accounts' && parts[1]) {
    const before = accounts.length;
    accounts = accounts.filter(account => account.id !== parts[1]);
    return accounts.length === before ? send(res, 404, { error: { message: 'Connected account not found', status: 404 } }) : send(res, 200, { success: true });
  }
  if (req.method === 'GET' && parts[0] === 'tools' && parts[1] && parts[1] !== 'execute') {
    const tool = toolOf(parts[1]);
    if (!tool) return send(res, 404, { error: { message: 'Tool not found' } });
    // A property is a type name, or a whole schema (a file argument carries file_uploadable).
    const properties = Object.fromEntries(Object.entries(tool.properties).map(([name, type]) => [name, typeof type === 'object' ? { ...type, description: name } : { type, description: name }]));
    return send(res, 200, {
      slug: parts[1], name: parts[1], toolkit: { slug: tool.toolkit }, tags: [],
      input_parameters: { type: 'object', properties, required: tool.required || [] },
    });
  }
  if (req.method === 'POST' && path === '/files/upload/request') {
    const body = await readBody(req);
    if (!body.filename || !body.tool_slug) return send(res, 400, { error: { message: 'filename and tool_slug are required', status: 400 } });
    const key = `up_${++state.counter}`;
    state.uploads.push({ key, name: String(body.filename), mimetype: body.mimetype ?? null, md5: body.md5 ?? null, tool: String(body.tool_slug), size: 0, text: null });
    return send(res, 200, { key, type: 'new', new_presigned_url: `http://127.0.0.1:${port}/__upload/${key}`, metadata: { storage_backend: 's3' } });
  }
  if (req.method === 'POST' && parts[0] === 'tools' && parts[1] === 'execute' && parts[2]) {
    const body = await readBody(req);
    const [status, payload] = execute(parts[2], body.arguments || {}, typeof body.connected_account_id === 'string' ? body.connected_account_id : null);
    return send(res, status, payload);
  }
  send(res, 404, { error: { message: `No fake route for ${req.method} ${path}` } });
}

// One bad request must never kill the fake in the middle of a run.
const server = createServer((req, res) => {
  handle(req, res).catch(error => {
    console.error('fake composio:', error?.message || error);
    if (!res.headersSent) send(res, 500, { error: { message: 'fake composio failed', status: 500 } });
    else res.end();
  });
});

server.listen(port, '127.0.0.1', () => console.log(`fake composio on http://127.0.0.1:${port}`));
