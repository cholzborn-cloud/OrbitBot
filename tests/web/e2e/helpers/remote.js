import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';

// Files of the machine that runs the server under test. Locally these are plain node:fs calls; against the step 7
// TEST instance (ORBITBOT_TEST_URL and STEP7_SSH set) they go over ssh, as the service user, so the server and the
// fake claude can read and write them. Same names and arguments as node:fs, so a spec only changes its import.
//   STEP7_SSH      the ssh target, e.g. root@host
//   STEP7_SSH_KEY  optional identity file (the path may hold spaces)
//   STEP7_SSH_AS   optional: run each command as this user (runuser), so files belong to the service user
//   STEP7_HOME     HOME of the test instance (E2E_HOME in the live config)
//   STEP7_VAR      data root of the test instance (E2E_DATA in the live config)

export const remote = () => !!(process.env.ORBITBOT_TEST_URL && process.env.STEP7_SSH);
const quote = text => `'${String(text).replaceAll("'", "'\\''")}'`;

/**
 * The ssh argument list for one remote command. Every call shares ONE connection (ControlMaster=auto plus
 * ControlPersist), because a burst of fresh connections makes the server's sshd reset new ones (MaxStartups) and
 * that kills the tunnel and the helper calls of a whole spec file. STEP7_SSH_CONTROL_PATH overrides the socket path.
 */
export function sshArgs(command, env = process.env) {
  const args = ['-o', 'ControlMaster=auto', '-o', 'ControlPersist=600',
    '-o', `ControlPath=${env.STEP7_SSH_CONTROL_PATH || `/tmp/orbitbot-step7-ssh-${env.USER || 'u'}-%C`}`];
  if (env.STEP7_SSH_KEY) args.push('-i', env.STEP7_SSH_KEY, '-o', 'BatchMode=yes');
  const as = env.STEP7_SSH_AS;
  args.push(env.STEP7_SSH, as ? `runuser -u ${as} -- sh -c ${quote(command)}` : command);
  return args;
}

/** Runs a shell command on the test instance machine; `input` goes to its stdin. Returns stdout. */
export function sh(command, input) {
  return execFileSync('ssh', sshArgs(command), { input, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
}

export function existsSync(path) {
  if (!remote()) return fs.existsSync(path);
  try { sh(`test -e ${quote(path)}`); return true; } catch { return false; }
}
export function readFileSync(path, encoding) {
  if (!remote()) return fs.readFileSync(path, encoding);
  const text = sh(`cat ${quote(path)}`);
  return encoding ? text : Buffer.from(text);
}
export function writeFileSync(path, content) {
  if (!remote()) {
    // Atomic: a script that polls for the file must never see it half written.
    const temp = `${path}.${process.pid}.tmp`;
    fs.writeFileSync(temp, content);
    return fs.renameSync(temp, path);
  }
  // Same over ssh: write a temp name, then mv (rename is atomic), so a waiting script never reads an empty file.
  sh(`cat > ${quote(`${path}.tmp`)} && mv ${quote(`${path}.tmp`)} ${quote(path)}`, content);
}
export function mkdirSync(path, options) {
  if (!remote()) return fs.mkdirSync(path, options);
  sh(`mkdir -p ${quote(path)}`);
}
export function rmSync(path, options) {
  if (!remote()) return fs.rmSync(path, options);
  sh(`rm -rf ${quote(path)}`);
}
