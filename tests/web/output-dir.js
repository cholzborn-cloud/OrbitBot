import { resolve } from 'node:path';

// Playwright empties its outputDir at the start of every run. With one shared test-results/ folder,
// a second run (another agent, another port) deleted the first run's traces mid-run (ENOENT .playwright-artifacts-0).
// So each run gets its own folder: PLAYWRIGHT_OUTPUT_DIR wins, else test-results/<name>-<port>.
export function outputDir(name, port, env = process.env) {
  if (env.PLAYWRIGHT_OUTPUT_DIR) return env.PLAYWRIGHT_OUTPUT_DIR;
  return resolve('test-results', `${name}-${port}`);
}
