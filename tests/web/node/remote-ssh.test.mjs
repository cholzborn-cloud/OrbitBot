import assert from 'node:assert/strict';
import { test } from 'node:test';
import { sshArgs } from '../e2e/helpers/remote.js';

test('every remote call reuses one ssh connection', () => {
  const args = sshArgs('echo hi', { STEP7_SSH: 'vps' });
  assert.ok(args.includes('ControlMaster=auto'));
  assert.ok(args.includes('ControlPersist=600'));
  assert.ok(args.some(a => a.startsWith('ControlPath=') && a.endsWith('-%C')));
  assert.deepEqual(args.slice(-2), ['vps', 'echo hi']);
});

test('runuser, key and control path override are honoured', () => {
  const args = sshArgs("echo 'x'", { STEP7_SSH: 'vps', STEP7_SSH_AS: 'orbitbot', STEP7_SSH_KEY: '/k', STEP7_SSH_CONTROL_PATH: '/s/%C' });
  assert.ok(args.includes('ControlPath=/s/%C'));
  assert.ok(args.includes('-i'));
  assert.match(args.at(-1), /^runuser -u orbitbot -- sh -c /);
});
