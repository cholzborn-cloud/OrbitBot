import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { after, before, beforeEach, describe, it } from 'node:test';
import { call, KEY, root, startFake } from './helpers.mjs';

const auth = { 'x-api-key': KEY };
let fake;
before(async () => { fake = await startFake('fake-composio.mjs'); });
after(() => fake.stop());
beforeEach(() => call(fake.base, '/__reset', { method: 'POST' }));
const api = (path, options = {}) => call(fake.base, `/api/v3.1${path}`, { ...options, headers: { ...auth, ...options.headers } });
const execute = (slug, args = {}) => api(`/tools/execute/${slug}`, { method: 'POST', body: { arguments: args } });

describe('fake composio', () => {
  it('refuses a wrong key', async () => {
    assert.equal((await call(fake.base, '/api/v3.1/connected_accounts', { headers: { 'x-api-key': 'nope' } })).status, 401);
  });

  it('answers the key check of PUT /api/setup/composio (GET /auth_configs?limit=1)', async () => {
    const answer = await api('/auth_configs?limit=1');
    assert.equal(answer.status, 200);
    assert.equal(answer.json.items.length, 1);
    assert.equal(answer.json.items[0].status, 'ENABLED');
  });

  it('lists the auth config of one toolkit and creates one', async () => {
    const list = await api('/auth_configs?toolkit_slug=gmail&limit=200');
    assert.deepEqual(list.json.items.map(item => [item.id, item.is_composio_managed, item.toolkit.slug]), [['ac_fake_gmail', true, 'gmail']]);
    const made = await api('/auth_configs', { method: 'POST', body: { toolkit: { slug: 'outlook' } } });
    assert.equal(made.json.auth_config.id, 'ac_fake_outlook');
  });

  it('lists toolkits', async () => {
    const all = await api('/toolkits?sort_by=usage&limit=100');
    assert.deepEqual(all.json.items.map(item => item.slug).sort(), ['gmail', 'googlecalendar', 'outlook']);
    assert.deepEqual((await api('/toolkits?search=outl')).json.items.map(item => item.slug), ['outlook']);
  });

  it('shows a connect flow: no mailbox, link, still pending, connected', async () => {
    await call(fake.base, '/__accounts', { method: 'POST', body: { accounts: [] } });
    assert.deepEqual((await api('/connected_accounts')).json.items, []);
    const link = await api('/connected_accounts/link', { method: 'POST', body: { auth_config_id: 'ac_fake_gmail', user_id: 'u' } });
    assert.match(link.json.redirect_url, /^https:\/\/fake\.invalid\/link\//);
    const id = link.json.connected_account_id;
    assert.equal((await api('/connected_accounts')).json.items[0].status, 'INITIATED');
    assert.equal((await execute('GMAIL_FETCH_EMAILS')).status, 400);
    assert.equal((await call(fake.base, `/__connect/${id}`, { method: 'POST' })).status, 200);
    assert.equal((await api('/connected_accounts')).json.items[0].status, 'ACTIVE');
    assert.equal((await execute('GMAIL_FETCH_EMAILS')).status, 200);
  });

  it('models a lost account as 400 "connected account not active", not as a rejected key', async () => {
    await call(fake.base, '/__accounts', { method: 'POST', body: { accounts: [{ toolkit: 'gmail', status: 'EXPIRED' }] } });
    const lost = await execute('GMAIL_FETCH_EMAILS');
    assert.equal(lost.status, 400);
    assert.match(lost.json.error.message, /not active/);
    await call(fake.base, '/__mode', { method: 'POST', body: { mode: 'auth_error' } });
    assert.equal((await execute('GMAIL_FETCH_EMAILS')).status, 401, 'auth_error stays the key-rejected mode');
  });

  it('deletes an account and answers 404 for an unknown one', async () => {
    assert.equal((await api('/connected_accounts/ca_fake_gmail', { method: 'DELETE' })).status, 200);
    assert.equal((await api('/connected_accounts/ca_fake_gmail', { method: 'DELETE' })).status, 404);
    assert.equal((await api('/connected_accounts')).json.items.some(item => item.id === 'ca_fake_gmail'), false);
  });

  it('rejects a bad /__accounts body', async () => {
    assert.equal((await call(fake.base, '/__accounts', { method: 'POST', body: { accounts: [{ toolkit: 'gmail', status: 'WEIRD' }] } })).status, 400);
    assert.equal((await call(fake.base, '/__accounts', { method: 'POST', body: {} })).status, 400);
  });

  it('runs the mail flow: inbox, reply, sent', async () => {
    await call(fake.base, '/__inbox', { method: 'POST', body: { from: 'a@b.example', subject: 'Hallo', body: 'Hi' } });
    const mails = await execute('GMAIL_FETCH_EMAILS', { max_results: 5 });
    assert.equal(mails.json.data.messages[0].subject, 'Hallo');
    await execute('GMAIL_REPLY_TO_THREAD', { thread_id: 't', message_body: 'ok' });
    assert.equal((await call(fake.base, '/__sent')).json.replied.length, 1);
    assert.equal((await execute('GMAIL_REPLY_TO_THREAD', {})).status, 400, 'required parameters are enforced');
  });

  it('survives prototype names in the path and keeps working', async () => {
    for (const path of ['/tools/constructor', '/tools/toString', '/tools/__proto__', '/toolkits/constructor', '/toolkits/__proto__']) {
      assert.equal((await api(path)).status, 404, path);
    }
    assert.equal((await execute('constructor')).status, 404);
    assert.equal((await execute('__proto__')).status, 404);
    assert.ok(fake.alive());
    assert.equal((await api('/connected_accounts')).status, 200);
  });

  it('takes a file for a reply: upload request, signed PUT, attachment argument', async () => {
    const schema = (await api('/tools/GMAIL_REPLY_TO_THREAD')).json.input_parameters.properties;
    assert.equal(schema.attachment.file_uploadable, true, 'the reply tool has a file argument');
    const request = await api('/files/upload/request', { method: 'POST', body: { toolkit_slug: 'gmail', tool_slug: 'GMAIL_REPLY_TO_THREAD', filename: 'a.txt', mimetype: 'text/plain', md5: 'x' } });
    assert.equal(request.status, 200);
    const put = await fetch(request.json.new_presigned_url, { method: 'PUT', headers: { 'content-type': 'text/plain' }, body: 'Hallo Datei' });
    assert.equal(put.status, 200);
    await execute('GMAIL_REPLY_TO_THREAD', { thread_id: 't', message_body: 'ok', attachment: { name: 'a.txt', mimetype: 'text/plain', s3key: request.json.key } });
    const { replied, uploads } = (await call(fake.base, '/__sent')).json;
    assert.deepEqual(uploads.map(item => [item.name, item.text]), [['a.txt', 'Hallo Datei']]);
    assert.equal(replied[0].attachment.s3key, request.json.key);
    assert.equal((await call(fake.base, '/__upload/nope', { method: 'PUT' })).status, 404, 'only a requested key takes bytes');
  });

  it('uses composio-params.json as the single source of the parameter names', async () => {
    const file = JSON.parse(readFileSync(`${root}/tests/web/fixtures/composio-params.json`, 'utf8')).tools;
    for (const [slug, tool] of Object.entries(file)) {
      const detail = await api(`/tools/${slug}`);
      assert.deepEqual(Object.keys(detail.json.input_parameters.properties), Object.keys(tool.properties), slug);
    }
  });
});
