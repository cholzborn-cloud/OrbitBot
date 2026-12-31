// App entry. The screens live in their own modules (sidebar, chat, orbis, settings, onboarding,
// routines, search); this file only starts the app and owns the page-wide pop-up rules.
import { boot } from './core/app.js';
import { $, closePops, esc, germanError } from './core/ui.js';
import { iconize } from './core/icons.js';
import { t } from './core/i18n.js';
import { mountAll } from './core/orbi.js';
import './core/slider.js';

iconize();

// Safari on an iPhone or iPad zooms into every field with text under 16 px and stays there. This stops that; two fingers still
// zoom there. Elsewhere the limit would take the zoom away, so only there.
if (/iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1)) {
  document.querySelector('meta[name="viewport"]').content += ',maximum-scale=1';
}

// No native right-click menu (it offers "Reload"). The app's own menus call preventDefault themselves.
document.addEventListener('contextmenu', event => event.preventDefault(), true);

// A click outside a pop-up closes it; the buttons that open one are marked with aria-haspopup.
document.addEventListener('click', event => {
  if (event.target.isConnected && !event.target.closest('.pop, .popover, [aria-haspopup], #modelSel')) closePops(); // a press that rebuilt its own menu is inside it
});
// Escape closes menus in core/ui.js (the submenu first); here it only closes the mobile navigation.
document.addEventListener('keydown', event => {
  if (event.key !== 'Escape' || !document.body.classList.contains('nav-open')) return;
  const held = document.activeElement?.closest('.side');
  document.body.classList.remove('nav-open');
  if (held) $('#toggleSide').focus({ preventScroll: true }); // back to the button that opens it
});

// A server that does not answer yet (starting, a lost tunnel) is no dead end: the page tries again
// by itself after 1, 2, 5, then every 10 s, and the button tries at once.
const RETRY_KEY = 'orbitbot.bootRetry';
boot().then(() => {
  try { sessionStorage.removeItem(RETRY_KEY); } catch {}
  mountAll();
}).catch(error => {
  document.documentElement.classList.add('ob-clear'); // the curtain must not hide this message
  let tries = 0;
  try { tries = Number(sessionStorage.getItem(RETRY_KEY)) || 0; sessionStorage.setItem(RETRY_KEY, String(tries + 1)); } catch {}
  let wait = [1, 2, 5][tries] ?? 10;
  const column = $('#chatColumn');
  if (!column) return;
  column.innerHTML = `<div class="hello" data-boot-error><h2>${t('OrbitBot ist gerade nicht erreichbar', 'OrbitBot is not reachable right now')}</h2><p>${esc(germanError(error))}</p><p data-boot-wait></p><div class="chips"><a href="/" data-boot-retry>${t('Jetzt versuchen', 'Try now')}</a></div></div>`;
  const line = column.querySelector('[data-boot-wait]');
  const tick = () => {
    line.textContent = t(`Ich verbinde neu in ${wait} s …`, `Reconnecting in ${wait} s …`);
    // The Mac app refuses the reload while its connection is down, and then this page stays: count on.
    if (wait-- <= 0) { location.reload(); wait = 10; }
    setTimeout(tick, 1000);
  };
  tick();
});
