// Runs in front of every page the preview shows (preview.rs puts it there), inside the page's own sealed-off frame.
// It keeps harmless games working where the browser refuses something, and it is no wall: a hostile page runs beside it.
// The walls are the frame's `sandbox` and the Content-Security-Policy of the answer.
(() => {
  document.currentScript?.remove();
  const define = (target, name, value) => { try { Object.defineProperty(target, name, { configurable: true, ...value }); } catch {} };

  // The browser throws on every use of localStorage in a sealed-off frame, and most games keep a high score there: they get
  // one that lasts until the page reloads or closes.
  const store = () => {
    const kept = new Map();
    const api = {
      getItem: key => kept.get(String(key)) ?? null,
      setItem: (key, value) => { kept.set(String(key), String(value)); },
      removeItem: key => { kept.delete(String(key)); },
      clear: () => kept.clear(),
      key: index => [...kept.keys()][index] ?? null,
    };
    return new Proxy({}, {
      get: (_, key) => (key === 'length' ? kept.size : Object.hasOwn(api, key) ? api[key] : kept.get(key)),
      set: (_, key, value) => { kept.set(String(key), String(value)); return true; },
      has: (_, key) => kept.has(key) || key === 'length' || Object.hasOwn(api, key),
      deleteProperty: (_, key) => { kept.delete(key); return true; },
      ownKeys: () => [...kept.keys()],
      getOwnPropertyDescriptor: (_, key) => (kept.has(key) ? { value: kept.get(key), writable: true, enumerable: true, configurable: true } : undefined),
    });
  };
  define(window, 'localStorage', { value: store() });
  define(window, 'sessionStorage', { value: store() });
  define(document, 'cookie', { get: () => '', set: () => {} });

  // WebRTC is the one way to the network the policy does not close; nothing here needs it, nor a camera.
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel']) delete window[name];
  for (const name of ['mediaDevices', 'getUserMedia', 'webkitGetUserMedia']) delete Navigator.prototype[name];

  // No sound before the first click or key in the page. Browsers ask for one, the Mac app's window does not.
  let touched = false;
  const waiting = new Set();
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    return touched ? play.call(this) : Promise.reject(new DOMException('play() needs a click or a key first', 'NotAllowedError'));
  };
  addEventListener('play', event => { if (!touched) event.target.pause?.(); }, true);
  for (const name of ['AudioContext', 'webkitAudioContext']) {
    const Native = window[name];
    if (!Native) continue;
    const Quiet = class extends Native {
      constructor(...options) {
        super(...options);
        if (!touched) { waiting.add(this); super.suspend(); }
      }
      resume() {
        if (touched) return super.resume();
        waiting.add(this);
        return new Promise(done => { addEventListener('orbitbot-touched', () => done(super.resume()), { once: true }); });
      }
      suspend() { waiting.delete(this); return super.suspend(); }
    };
    define(window, name, { value: Quiet, writable: true });
  }
  const touch = event => {
    if (touched || !event.isTrusted) return;
    touched = true;
    for (const context of waiting) context.resume();
    waiting.clear();
    dispatchEvent(new Event('orbitbot-touched'));
  };
  for (const type of ['pointerdown', 'pointerup', 'keydown', 'touchend']) addEventListener(type, touch, true);

  // The window around the frame hears four words over a channel of its own, and does nothing dangerous on any of them.
  if (parent === window) return;
  const { port1, port2 } = new MessageChannel();
  port1.onmessage = () => port1.postMessage('here');
  parent.postMessage('orbitbot-preview', '*', [port2]);
  // While the pointer is caught, Escape belongs to the browser: it lets the pointer go.
  addEventListener('keydown', event => { if (event.key === 'Escape' && event.isTrusted && !document.pointerLockElement) port1.postMessage('escape'); }, true);
  addEventListener('securitypolicyviolation', event => { if (/^(script|style|img|font|media|connect)-src/.test(event.effectiveDirective)) port1.postMessage('missing'); });
  // A link to anywhere else leads nowhere: the browser would show its own error page and the page would start again without what was
  // done in it. So it stays, and the window says that something is missing. A link within the page and one the page handles itself go on:
  // `hold` goes to the end of the line on every click, because a page that listens on its window too comes later than this script.
  const hold = event => {
    const link = event.composedPath().find(element => element.href && element.matches?.('a, area'));
    if (!link || event.defaultPrevented || link.hasAttribute('download')) return;
    const href = String(link.href.baseVal ?? link.href);
    if (/^javascript:/i.test(href)) return;
    try { if (new URL(href, document.baseURI).href.split('#')[0] === document.baseURI.split('#')[0]) return; } catch {} // no address at all leads elsewhere too
    event.preventDefault();
    port1.postMessage('missing');
  };
  // The same for a form the page does not handle itself: the policy sends none, but Chromium leaves the page for its own error page.
  const keep = event => {
    if (event.defaultPrevented || (event.submitter?.formMethod || event.target.method) === 'dialog') return;
    event.preventDefault();
    port1.postMessage('missing');
  };
  for (const [name, last] of [['click', hold], ['submit', keep]]) addEventListener(name, () => { removeEventListener(name, last); addEventListener(name, last); }, true);
})();
