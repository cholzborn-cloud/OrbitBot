import { connect, createServer } from 'node:net';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// r7: behind an SSH tunnel (the Mac app) a server restart can leave the page's live stream half-open: the browser still
// calls it open, but no byte comes through it any more. The answer to the next message then never showed until a reload.
// The server sends a `ping` event every 15 s; a stream silent for core/app.js STREAM_SILENCE_MS (45 s) is replaced, and
// the new stream's first open resyncs. Here a proxy plays the tunnel and freezes the page's stream.
test('an answer shows without a reload when the live stream went half-open', async ({ page, request, baseURL }) => {
  test.setTimeout(120_000);
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const upstream = new URL(baseURL);
  const frozen = new Set();
  let freeze = false, first = null; // only the page's first stream freezes; the one that replaces it works
  const sockets = new Set();
  const proxy = createServer(client => {
    const server = connect(Number(upstream.port), upstream.hostname);
    sockets.add(client).add(server);
    let stream = false;
    client.on('data', chunk => { if (!stream && chunk.toString('latin1').startsWith('GET /api/events')) { stream = true; first ||= client; } });
    server.on('data', chunk => { if (!(freeze && first === client)) client.write(chunk); else frozen.add(client); });
    client.on('data', chunk => server.write(chunk));
    const end = () => { client.destroy(); server.destroy(); };
    server.on('error', end).on('close', () => { if (!frozen.has(client)) client.destroy(); });
    client.on('error', end).on('close', () => server.destroy());
  });
  await new Promise(resolve => proxy.listen(0, '127.0.0.1', resolve));
  try {
    await page.goto(`http://127.0.0.1:${proxy.address().port}/#bot=${bot.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    freeze = true; // from now on the open stream brings nothing, not even the server's ping; the page cannot tell
    const answer = 'Die Antwort kam trotz halb offenem Strom an.';
    await runAsOrbi(request, [orbiCall('say', { text: answer, final: true }), 'echo END'].join('\n'));
    await expect(page.locator('#chatColumn')).toContainText(answer, { timeout: 75_000 });
    expect(frozen.size).toBeGreaterThan(0); // the old stream really stayed silent
  } finally {
    for (const socket of sockets) socket.destroy();
    proxy.close();
  }
});
