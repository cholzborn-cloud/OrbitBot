// Proof screenshots of step 7: tests/web/gallery/shots/step7/<theme>/<name>.png (gitignored).
// Uses its own folder and never deletes anything, so other shot folders stay untouched.
import { mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// An absolute path. A git worktree (.claude/worktrees/<name>/) writes into the folder of the main checkout, so every
// track's proof ends up in one place; STEP7_SHOTS overrides it.
const checkout = resolve(dirname(fileURLToPath(import.meta.url)), '../../../..');
const mainCheckout = checkout.split('/.claude/worktrees/')[0];
const root = process.env.STEP7_SHOTS || join(mainCheckout, 'tests/web/gallery/shots/step7');

/** The theme the page shows right now: "light" or "dark". */
export const themeOf = page => page.evaluate(() => (document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'));

/** The file a shot is written to. A WebKit run has its own folder (`webkit/<theme>/`), so it never overwrites the Chromium proof. */
export const shotPath = (theme, name, engine = 'chromium') => {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(name)) throw new Error(`Shot name "${name}" must be lower case words joined by "-"`);
  if (theme !== 'light' && theme !== 'dark') throw new Error(`Shot theme must be light or dark, not "${theme}"`);
  return join(root, ...(engine === 'webkit' ? ['webkit'] : []), theme, `${name}.png`);
};

/** Takes a screenshot of the page (or of `options.locator`) in the current theme and returns its path. */
export async function shot(page, name, options = {}) {
  const path = shotPath(options.theme || (await themeOf(page)), name, page.context().browser()?.browserType().name());
  mkdirSync(dirname(path), { recursive: true });
  const target = options.locator || page;
  await target.screenshot({ path, fullPage: options.fullPage ?? false });
  return path;
}

/**
 * Puts the app into the theme of the current Playwright project ("light" or "dark"; any other project, such as
 * chromium or webkit, keeps the light theme) and returns it. Call it first in a step 7 test, before page.goto.
 */
export async function applyTheme(request, page, testInfo) {
  const theme = testInfo.project.name.endsWith('dark') ? 'dark' : 'light';
  await request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
  return theme;
}
