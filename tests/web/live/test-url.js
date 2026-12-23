// The live step 7 specs may only ever talk to the TEST instance, never to production.
// Allowlist, not blocklist: the test instance is reached through an SSH tunnel, so the host is always the local
// machine; production behind Caddy or a domain (HTTPS, no port) can never pass.

/** Throws unless `url` is http(s)://127.0.0.1 or localhost on an explicit port other than 7420. */
export function assertTestUrl(url) {
  let parsed;
  try {
    parsed = new URL(url);
  } catch {
    throw new Error(`ORBITBOT_TEST_URL is not a URL: "${url}"`);
  }
  if (!['127.0.0.1', 'localhost'].includes(parsed.hostname)) {
    throw new Error(`Refusing ${parsed.hostname}: the live specs run only through the SSH tunnel to the test instance (127.0.0.1 or localhost).`);
  }
  if (!parsed.port) throw new Error('Refusing a URL without an explicit port: use the tunnel to the test instance, e.g. http://127.0.0.1:7421.');
  if (parsed.port === '7420') throw new Error('Refusing port 7420: that is the real OrbitBot.');
  return parsed;
}
