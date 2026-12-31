// First-run setup (old Orbit "Erststart"): Willkommen → (Server verbinden in the Mac app's
// own window) → Name → Mac → Erster Orbi → (Warten) → Programme → Plugins → Fertig.
// The first steps need nothing but the running service, so a fresh server installs Docker,
// the programs, the Linux desktop and speech input in the background meanwhile
// (GET /api/setup). "Warten" appears only if that is not finished yet.
// Shown while the server reports setupDone: false (a brand-new installation). The Mac app's
// native side is reached only through the allowlisted commands of ADR 7.
import { api, applySettings, settings as shownSettings, saveSettings, botById, can, groupById, hasNative, nativeInvoke, nav, onServerEvent, putSavedBot, reloadState, selectChat, store } from './core/app.js';
import { composing, esc, reducedMotion, germanError, loadingRing, loadingText, setBusy, loadingBar, setBar, pillTabs, trapFocus, AVATAR_COLORS, AVATAR_FONTS, fieldLine } from './core/ui.js';
import { brandLogo, svg } from './core/icons.js';
import { segmentHtml, hydrateSegment } from './core/segment.js';
import { createCheckboxButtonGroup } from './core/checkbox-button-group.js';
import { serverText, t } from './core/i18n.js';
import { bindFirstSignIn, mountComposio, mountPrograms } from './providers.js';
import { O, mount, orb } from './core/orbi.js';
import { onMissions } from './core/missions.js';
import { cardNoticeBody, waitsForUser, noticeFor } from './core/mission-notice.js';
import { plainPreview } from './core/markdown.js';

const NATIVE = hasNative(); // the Mac app
const native = nativeInvoke;
const DONE_KEY = 'orbit.erststart.fertig';
const STATE_KEY = 'orbit.erststart.v1';
const REPEAT_KEY = 'orbit.erststart.repeat';
const FIRST_JOB = t('Hilft dir bei allem und verteilt Aufgaben an die anderen', 'Helps you with everything and hands tasks to the others');

// ---------------------------------------------------------------- data

/** The 14 Orbi colours of the old app with light and dark values. */
const COLORS = [
  ['rot', t('Rot', 'Red'), '#d93a3d', '#e84447'], ['orange', 'Orange', '#df6521', '#e87031'],
  ['gelborange', t('Bernstein', 'Amber'), '#cf811e', '#e9993a'], ['limette', t('Limette', 'Lime'), '#8fb82f', '#a5d046'],
  ['gruen', t('Grün', 'Green'), '#43a561', '#5ac078'], ['tuerkis', t('Türkis', 'Turquoise'), '#43a191', '#55b5a4'],
  ['himmel', t('Himmelblau', 'Sky blue'), '#199ecd', '#32b3e6'], ['blau', t('Blau', 'Blue'), '#3378ec', '#3e82f4'],
  ['indigo', 'Indigo', '#4f5ae0', '#626df5'], ['violett', t('Violett', 'Violet'), '#8152eb', '#895df3'],
  ['fuchsia', 'Fuchsia', '#b53acb', '#c849e4'], ['pink', 'Pink', '#de3a8e', '#e74897'],
  ['braun', t('Braun', 'Brown'), '#8a6038', '#996e42'], ['grau', t('Grau', 'Gray'), '#6b7483', '#7d8797'],
].map(([name, text, light, isDark]) => ({ name, text, light, dark: isDark }));
const isDark = () => document.documentElement.dataset.theme !== 'light';
const colorHex = (name, dark = isDark()) => { const f = COLORS.find(x => x.name === name) || COLORS[11]; return dark ? f.dark : f.light; };

/** The 15 Orbis of the stage, sizes from Figma 04. */
const SLOTS = [
  ['strobi', 'pink', 64], ['freddy', 'blau', 80], ['citrus', 'gruen', 56], ['nova', 'orange', 88], ['rundi', 'violett', 64],
  ['sunee', 'himmel', 72], ['kirby', 'gelborange', 56], ['cloudee', 'tuerkis', 80], ['cubee', 'rot', 64], ['onee', 'limette', 88],
  ['rauti', 'indigo', 56], ['trixi', 'fuchsia', 72], ['tropi', 'braun', 64], ['mopsi', 'grau', 80], ['dosi', 'blau', 60],
].map(([avatar, color, size]) => ({ avatar, color, size }));
const SHAPES = [['strobi', 'Strobi'], ['freddy', 'Freddy'], ['citrus', 'Citrus'], ['nova', 'Nova'], ['rundi', 'Rundi'], ['sunee', 'Sunee'], ['kirby', 'Puffee'],
  ['cloudee', 'Cloudee'], ['cubee', 'Cubee'], ['onee', 'Onee'], ['rauti', 'Rauti'], ['trixi', 'Trixi'], ['tropi', 'Tropi'], ['mopsi', 'Mopsi'], ['dosi', 'Dosi']];
const NAMES = ['Mira', 'Juno', 'Nika', 'Lio', 'Noa', 'Romy', 'Kian', 'Milo', 'Lina', 'Elin', 'Jona', 'Mika', 'June', 'Lumi', 'Nora', 'Iris',
  'Nami', 'Jade', 'Ari', 'Sam', 'Ravi', 'Luca', 'Leni', 'Runa', 'Kira', 'Ria', 'Liv', 'Ivo', 'Levi', 'Mila', 'Nico', 'Tala'];
const nameSuggestion = () => NAMES[Math.floor(Math.random() * NAMES.length)];

const PROGRAMS = [
  { id: 'claude', name: 'Claude Code' }, { id: 'codex', name: 'Codex' }, { id: 'cursor', name: 'Cursor' },
  { id: 'antigravity', name: 'Antigravity' },
];
/** Program tiles show the exact Figma "Logo" components (28 px). */
const SUGGESTION = [
  { id: 'gmail', name: 'Gmail', icon: 'mail' }, { id: 'googlecalendar', name: t('Kalender', 'Calendar'), icon: 'calendar' },
  { id: 'googledrive', name: 'Drive', icon: 'drive' }, { id: 'notion', name: 'Notion', icon: 'notion' },
  { id: 'slack', name: 'Slack', icon: 'message' }, { id: 'github', name: 'GitHub', icon: 'github' },
];

// ---------------------------------------------------------------- small helpers

function h(tag, cls = '', html = '') {
  const element = document.createElement(tag);
  if (cls) element.className = cls;
  if (html) element.innerHTML = html;
  return element;
}
const lowMotion = () => reducedMotion();
const sleep = ms => new Promise(done => setTimeout(done, ms));
const initials = text => text.trim().split(/\s+/).filter(Boolean).slice(0, 2).map(part => [...part][0].toUpperCase()).join('');
const header = (title, subtitle = '') => `<div class="ob-header"><h1>${esc(title)}</h1>${subtitle ? `<p>${subtitle}</p>` : ''}</div>`;
function makeFigure(shape, size, color, extra = '') {
  const holder = h('span', '', orb(shape, size, `data-color="${esc(color)}" ${extra}`));
  const element = holder.firstElementChild;
  mount(element);
  return element;
}

/** 1440×900 surface centred in the window and scaled down for smaller windows. */
const surfaces = new Set();
function scale() {
  const scale = Math.min(1, innerWidth / 1440, innerHeight / 900) || 1;
  surfaces.forEach(inner => { if (inner.isConnected) inner.style.transform = `scale(${scale})`; else surfaces.delete(inner); });
}
function surface(extra = '') {
  const root = h('div', `ob-surface ${extra}`), inner = h('div', 'ob-surface-in');
  root.append(inner);
  surfaces.add(inner);
  requestAnimationFrame(scale);
  return { root, inner };
}
addEventListener('resize', scale);

// ---------------------------------------------------------------- stage

const TAU = Math.PI * 2, N = SLOTS.length;
const clamp = (value, low, high) => Math.min(high, Math.max(low, value));
const frac = value => value - Math.floor(value);
// Figma 06.02 Willkommen: centre x, y, box size and opacity of each Orbi (opacity .6 / .95 / 1 = depth 0 / 1 / 2).
const WELCOME = [
  [948.5, 302.5, 65, 1], [444, 570, 104, 2], [774, 224, 42, 0], [1052.5, 450.5, 115, 2], [389.5, 378.5, 65, 1],
  [928.5, 640.5, 73, 1], [585, 256, 42, 0], [646.5, 676.5, 61, 0], [1133, 298, 48, 0], [753.5, 690.5, 89, 1],
  [330, 245, 42, 0], [505, 346, 54, 0], [1123, 584, 48, 0], [347.5, 668.5, 81, 1], [1066.5, 217.5, 61, 1],
];
// Every step after Willkommen: one fixed place per Orbi, left and right of a 600 px content
// corridor. The Mac app's own setup window uses the very same places (apps/macos/ui), so the
// Orbis do not move when the window switches from the app's pages to these steps.
const PAGES = [
  [380, 170, 33], [1080, 180, 42], [230, 250, 29], [1230, 290, 46], [330, 350, 33], [1110, 400, 38], [180, 440, 29],
  [1260, 510, 42], [390, 520, 33], [1060, 600, 46], [250, 610, 29], [1220, 700, 38], [340, 710, 33], [1100, 790, 42], [200, 790, 31],
];
const WELCOME_CLEAR = 130; // px from the middle that the words and the button take in a narrow window
const DEPTH = [{ o: 0.6, parallax: 3, float: 2.5 }, { o: 0.95, parallax: 9, float: 4 }, { o: 1, parallax: 18, float: 5.5 }];
const BASE = WELCOME.map(([, , w]) => Math.round(w));
const EVENTS = ['blick', 'verschmelzen', 'nick', 'blick', 'nick'];
const CHAIN = [['strobi', 'pink'], ['citrus', 'gelborange'], ['nova', 'tuerkis'], ['trixi', 'violett'], ['mopsi', 'blau'], ['freddy', 'orange']];
const DURATION_E = { dot: 0.55, grow: 0.7, segment: 0.3, end: 0.25 };
const FIRST_SPLIT = DURATION_E.dot + DURATION_E.grow * 0.35 + (CHAIN.length - 1) * DURATION_E.segment + 0.1;

function keyOf(currentStep, scene) {
  if (scene === 'together') return 'together';
  if (currentStep === 'welcome') return scene === 'middle' ? 'middle' : 'welcome';
  if (['name', 'mac', 'orbi', 'wait', 'programs', 'plugins'].includes(currentStep)) return 'picker';
  if (currentStep === 'done') return 'away';
  return 'wide-menu';
}

function target(i, key, tt) {
  const g = SLOTS[i].size;
  const star = () => { const [x, y, w, z] = WELCOME[i]; return { x, y, s: w / g, o: DEPTH[z].o, depth: z }; };
  switch (key) {
    case 'middle': return { x: 720, y: 450, s: 24 / g, o: 0, depth: 1 };
    case 'welcome': return star();
    case 'wide-menu': { const z = star(); return { ...z, s: z.s * 0.9, o: 0 }; }
    case 'picker': case 'orbi': { const [x, y, w] = PAGES[i]; return { x, y, s: w / g, o: 0.72, depth: 1 }; }
    case 'together': return { x: 720, y: 450, s: 0.3, o: tt < 0.22 ? 1 : 0, depth: 1 };
    default: return { x: 720, y: 450, s: 0.5, o: 0, depth: 1 };
  }
}

/** Critically damped spring; `antwort` is the response time in seconds. */
function spring(spring, target, dt, answer) {
  const w = TAU / answer;
  for (let rest = dt; rest > 1e-9; rest -= 1 / 120) {
    const step = Math.min(rest, 1 / 120);
    spring.vel += (w * w * (target - spring.v) - 2 * w * spring.vel) * step;
    spring.v += spring.vel * step;
  }
}
const mk = (v = 0) => ({ v, vel: 0 });

/** The stage: 15 Orbis with depth, parallax, floating, attention and one event at a time. */
class Stage {
  constructor(intro) {
    const { root, inner } = surface();
    root.setAttribute('aria-hidden', 'true');
    this.root = root;
    this.inner = inner;
    // The stage's box changes only on a resize or scroll: measured then, never in the frame loop
    // (a layout read per frame made the crowd stutter).
    this.measure = () => { this.rect = inner.getBoundingClientRect(); };
    this.measure();
    this.resizes = new ResizeObserver(this.measure);
    this.resizes.observe(inner);
    addEventListener('resize', this.measure);
    addEventListener('scroll', this.measure, true);
    this.key = 'middle';
    this.switchAt = 0;
    this.nextEventAt = 0;
    this.eventNumber = 0;
    this.cursor = 0;
    this.pair = null;
    this.mg = null;
    this.hoverTarget = new Array(N).fill(0);
    this.par = { x: mk(), y: mk() };
    this.pointer = { x: -1e9, y: -1e9, moved: 0 };
    this.orbs = SLOTS.map((p, i) => {
      const el = h('div', 'ob-orb');
      el.style.width = el.style.height = `${BASE[i]}px`;
      el.append(makeFigure(p.avatar, BASE[i], colorHex(p.color), 'data-state="lebendig"'));
      el.addEventListener('pointerenter', () => { this.hoverTarget[i] = 1; });
      el.addEventListener('pointerleave', () => { this.hoverTarget[i] = 0; });
      el.addEventListener('pointerdown', () => { this.orbs[i].gesture = performance.now() / 1000; });
      inner.append(el);
      return { el, x: mk(720), y: mk(450), s: mk(24 / p.size), o: mk(0), hover: mk(), lx: mk(), ly: mk(), key: 'middle', t0: 0, gesture: -9, nick: -9 };
    });
    this.colors();
    this.static();
    this.onPointer = event => { this.pointer = { x: event.clientX, y: event.clientY, moved: performance.now() }; };
    addEventListener('pointermove', this.onPointer, { passive: true });
    this.onTheme = () => this.colors();
    addEventListener('orbit:theme', this.onTheme);
    this.intro = intro && !lowMotion() ? new Opening(inner, () => { this.intro = null; }) : null;
    let last = 0;
    this.unsub = O.subscribe(now => {
      if (lowMotion()) { this.static(); last = 0; return; }
      const dt = last ? Math.min(0.05, Math.max(0.001, now - last)) : 1 / 60;
      last = now;
      this.intro?.step(now);
      this.step(now, dt);
    }, { maxFps: 60 });
  }

  /** Choice steps keep the fixed PAGES places; nothing rearranges per step. */
  arrange() {}

  targetOf(i, o, now) { return target(i, o.key, now - o.t0); }

  colors() {
    const dark = isDark();
    this.orbs.forEach((orbi, i) => {
      const figure = orbi.el.querySelector('.orbi')?._orbi;
      if (figure) figure.color = colorHex(SLOTS[i].color, dark);
    });
  }

  setKey(key) {
    if (key === this.key) return;
    this.key = key;
    const now = performance.now() / 1000;
    this.switchAt = now;
    this.nextEventAt = now + 3.5;
    this.pair = null;
    this.updateBlend(null);
    const interactive = key === 'welcome';
    this.orbs.forEach((orbi, i) => {
      orbi.el.style.zIndex = String(interactive ? target(i, key, 1).depth + 1 : 1);
      orbi.el.style.pointerEvents = interactive ? 'auto' : 'none';
    });
    if (lowMotion()) this.static();
  }

  write(i, x, y, s, o) {
    // Keep complete figures outside the unscaled text and controls on short desktops.
    const scale = Math.min(1, innerWidth / 1440, innerHeight / 900) || 1;
    if (this.key === 'welcome' && scale < 1) {
      const expand = Math.min(1 / scale, 1.48);
      x = 720 + (x - 720) * expand;
      if (innerWidth <= 760) {
        // The words and the button fill the width: every figure stands above or below them, spread over the room there.
        const side = WELCOME[i][1] < 450 ? -1 : 1, near = (WELCOME_CLEAR + SLOTS[i].size * s * scale / 2) / scale;
        const far = Math.max(near, (innerHeight / 2 - 70) / scale);
        y = 450 + side * (near + ((y - 450) * side / 240) * (far - near));
      } else y = 450 + (y - 450) * expand;
    } else if (this.key === 'picker') {
      const clearance = (270 + SLOTS[i].size * s * scale / 2) / scale;
      x = x < 720 ? Math.min(x, 720 - clearance) : Math.max(x, 720 + clearance);
    }
    const w = BASE[i], d = devicePixelRatio || 1;
    const px = Math.round((x - w / 2) * d) / d, py = Math.round((y - w / 2) * d) / d;
    const k = s * SLOTS[i].size / w;
    const el = this.orbs[i].el;
    el.style.transform = k > 0.9995 && k < 1.0005 ? `translate3d(${px}px,${py}px,0)` : `translate3d(${px}px,${py}px,0) scale(${k.toFixed(4)})`;
    el.style.opacity = o.toFixed(3);
  }

  /** Reduced motion: targets at once, no running simulation. */
  static() {
    for (let i = 0; i < N; i++) {
      const z = target(i, this.key, 1);
      const orbi = this.orbs[i];
      orbi.key = this.key;
      orbi.x.v = z.x; orbi.y.v = z.y; orbi.s.v = z.s; orbi.o.v = z.o;
      this.write(i, z.x, z.y, z.s, z.o);
    }
  }

  neighbor(a, sameDepth, max) {
    let best = -1, bd = max;
    for (let j = 0; j < N; j++) {
      if (j === a || (sameDepth && WELCOME[j][3] !== WELCOME[a][3])) continue;
      const d = Math.hypot(WELCOME[j][0] - WELCOME[a][0], WELCOME[j][1] - WELCOME[a][1]);
      if (d < bd) { bd = d; best = j; }
    }
    return best;
  }

  event(now) {
    const kind = EVENTS[this.eventNumber++ % EVENTS.length];
    this.cursor = (this.cursor * 7 + 4) % N;
    const a = this.cursor;
    if (kind === 'nick') { this.orbs[a].nick = now; this.nextEventAt = now + 5; return; }
    if (kind === 'blick') {
      const b = this.neighbor(a, false, 520);
      this.orbs[a].nick = now;
      if (b >= 0) { this.pair = { a, b, until: now + 2.8 }; this.orbs[b].nick = now + 1.5; }
      this.nextEventAt = now + 5;
      return;
    }
    const b = this.neighbor(a, true, 460);
    if (b < 0) { this.nextEventAt = now + 3; return; }
    const ra = WELCOME[a][2] * 0.43, rb = WELCOME[b][2] * 0.43;
    const mx = (WELCOME[a][0] + WELCOME[b][0]) / 2, my = (WELCOME[a][1] + WELCOME[b][1]) / 2;
    const L = Math.hypot(WELCOME[b][0] - WELCOME[a][0], WELCOME[b][1] - WELCOME[a][1]) || 1;
    this.mg = { a, b, t0: now, mx, my, dx: (WELCOME[b][0] - WELCOME[a][0]) / L, dy: (WELCOME[b][1] - WELCOME[a][1]) / L, ra, rb };
    this.nextEventAt = now + 7;
  }

  /** Two Orbis melt into one outline for a moment (shape morph), then separate again. */
  updateBlend(state) {
    if (!state) { this.blendEl?.remove(); this.blendEl = null; return; }
    const { mg, alpha, pulse } = state;
    if (!this.blendEl) {
      const side = Math.round(((mg.ra + mg.rb) * 1.15) / 0.85);
      const a = O.shape(SLOTS[mg.a].avatar), b = O.shape(SLOTS[mg.b].avatar);
      if (!a || !b) return;
      this.blendEl = h('div', 'ob-orb');
      this.blendEl.style.zIndex = '2';
      const figure = makeFigure(SLOTS[mg.a].avatar, side, colorHex(SLOTS[mg.a].color), 'data-state="lebendig"');
      figure._orbi.morph = { d: O.pointsToPath(O.mix(a.pts, b.pts, 0.5)), c: O.mixHex(colorHex(SLOTS[mg.a].color), colorHex(SLOTS[mg.b].color), 0.5) };
      this.blendEl.append(figure);
      this.blendEl.dataset.side = side;
      this.inner.append(this.blendEl);
    }
    const side = +this.blendEl.dataset.side;
    this.blendEl.style.opacity = alpha.toFixed(3);
    this.blendEl.style.transform = `translate3d(${(mg.mx - side / 2).toFixed(1)}px,${(mg.my - side / 2).toFixed(1)}px,0) scale(${pulse.toFixed(3)})`;
  }

  step(now, dt) {
    const idle = this.key === 'welcome', choice = this.key === 'picker';
    if (idle && !this.mg && !this.pair && now >= this.nextEventAt) this.event(now);
    // Choice steps: now and then one Orbi nods, so the crowd stays alive without distracting.
    if (choice && now >= this.nextEventAt) { this.cursor = (this.cursor * 7 + 4) % N; this.orbs[this.cursor].nick = now; this.nextEventAt = now + 2.4; }
    if (this.pair && now > this.pair.until) this.pair = null;
    const r = this.rect;
    const sk = r.width / 1440 || 1;
    const p = this.pointer, mouse = p.x > -1e8, active = mouse && performance.now() - p.moved < 3000;
    spring(this.par.x, mouse ? clamp((p.x - innerWidth / 2) / (innerWidth / 2), -1, 1) : 0, dt, 0.6);
    spring(this.par.y, mouse ? clamp((p.y - innerHeight / 2) / (innerHeight / 2), -1, 1) : 0, dt, 0.6);
    const near = active && idle
      ? this.orbs.map((o, i) => [i, Math.hypot(p.x - (r.left + o.x.v * sk), p.y - (r.top + o.y.v * sk))]).filter(([, d]) => d < 420 * sk).sort((a, b) => a[1] - b[1]).slice(0, 2).map(([i]) => i)
      : [];
    let mu = -1;
    if (this.mg) {
      mu = now - this.mg.t0;
      if (mu > 3.1) { this.mg = null; this.updateBlend(null); mu = -1; }
    }
    for (let i = 0; i < N; i++) {
      const o = this.orbs[i];
      const offset = o.key === 'middle' ? i * 0.018 : i * 0.004;
      if (o.key !== this.key && now >= this.switchAt + offset) { o.key = this.key; o.t0 = now; }
      const z = this.targetOf(i, o, now), T = DEPTH[z.depth];
      let zx = z.x, zy = z.y, zo = z.o;
      const mg = this.mg, inPair = mg && (i === mg.a || i === mg.b);
      if (inPair) {
        const sgn = i === mg.a ? -1 : 1, gap = (mg.ra + mg.rb) / 2;
        if (mu < 2.3) { zx = mg.mx + sgn * mg.dx * gap; zy = mg.my + sgn * mg.dy * gap; }
        zo = mu >= 0.9 && mu < 2.2 ? 0 : z.o;
      }
      const glide = o.key === 'picker' ? 0.9 : 0.4; // from Willkommen to the side places: a calm glide
      spring(o.x, zx, dt, glide); spring(o.y, zy, dt, glide); spring(o.s, z.s, dt, 0.34);
      spring(o.o, zo, dt, inPair ? 0.14 : 0.3);
      spring(o.hover, this.hoverTarget[i], dt, 0.22);
      let lean = [0, 0];
      if (near.includes(i)) {
        const dx = p.x - (r.left + o.x.v * sk), dy = p.y - (r.top + o.y.v * sk), d = Math.hypot(dx, dy) || 1;
        lean = [dx / d * 7, dy / d * 7];
      }
      spring(o.lx, lean[0], dt, 0.5); spring(o.ly, lean[1], dt, 0.5);
      let fx = 0, fy = 0, px = 0, py = 0;
      if (idle) {
        const p1 = 6.5 + 4.5 * frac(i * 0.618), p2 = 9 + 5 * frac(i * 0.37 + 0.3), ph = i * 1.7;
        fy = (T.float * (Math.sin((now / p1) * TAU + ph) + 0.5 * Math.sin((now / p2) * TAU + 2 * ph))) / 1.5;
        fx = 0.6 * T.float * Math.sin((now / p2) * TAU + ph);
        px = this.par.x.v * T.parallax; py = this.par.y.v * T.parallax * 0.7;
      } else if (choice) {
        // Gentle floating, within the 8 px each place keeps free.
        const p1 = 5.5 + 3 * frac(i * 0.618), ph = i * 1.7;
        fy = 4 * Math.sin((now / p1) * TAU + ph);
        fx = 2.5 * Math.sin((now / (p1 * 1.4)) * TAU + ph);
      }
      const gu = (now - o.gesture) / 0.6, gh = gu >= 0 && gu < 1 ? Math.sin(Math.PI * gu) ** 2 : 0;
      const nu = (now - o.nick) / 0.55, nk = nu >= 0 && nu < 1 ? Math.sin(Math.PI * nu) ** 2 : 0;
      const hov = o.hover.v;
      this.write(i, o.x.v + fx + px + o.lx.v, o.y.v + fy + py + o.ly.v - 5 * gh - 3 * hov + 5 * nk,
        Math.max(0.01, o.s.v * (1 + 0.03 * gh + 0.04 * hov)), clamp(o.o.v, 0, 1));
      const figure = o.el.querySelector('.orbi')?._orbi;
      if (figure) figure.follow = near.includes(i) || (!!this.pair && (i === this.pair.a || i === this.pair.b));
    }
    if (this.mg && mu >= 0) {
      const sm = (a, b, v) => { const u = clamp((v - a) / (b - a), 0, 1); return u * u * (3 - 2 * u); };
      this.updateBlend({ mg: this.mg, alpha: sm(0.8, 1.05, mu) * (1 - sm(2.15, 2.4, mu)), pulse: 1 + 0.05 * Math.sin(((mu - 0.9) / 1.3) * Math.PI) });
    }
  }

  destroy() {
    this.resizes?.disconnect();
    removeEventListener('resize', this.measure);
    removeEventListener('scroll', this.measure, true);
    this.unsub?.();
    removeEventListener('pointermove', this.onPointer);
    removeEventListener('orbit:theme', this.onTheme);
    this.root.remove();
    surfaces.delete(this.inner);
  }
}

/** Opening: a point of light grows into an Orbi that flows through several shapes before it splits into the crowd. */
class Opening {
  constructor(parent, done) {
    this.done = done;
    this.t0 = 0;
    this.el = h('div', 'ob-opening');
    this.wrap = h('div', 'ob-opening-figure');
    this.figure = makeFigure(CHAIN[0][0], 190, colorHex(CHAIN[0][1]), 'data-state="lebendig"');
    this.wrap.append(this.figure);
    this.el.append(this.wrap);
    parent.append(this.el);
    this.step(performance.now() / 1000);
  }

  step(now) {
    if (!this.t0) this.t0 = now;
    const t = now - this.t0;
    const ease = u => 1 - (1 - Math.min(1, Math.max(0, u))) ** 4;
    const growth = ease((t - DURATION_E.dot * 0.5) / DURATION_E.grow);
    const kt = Math.max(0, t - (DURATION_E.dot + DURATION_E.grow * 0.35)) / DURATION_E.segment;
    const seg = Math.min(CHAIN.length - 2, Math.floor(kt));
    const finished = Math.min(1, kt / (CHAIN.length - 1));
    const e = finished >= 1 ? 1 : ease(Math.min(1, kt - seg));
    const [a, b] = [CHAIN[seg], CHAIN[seg + 1]];
    const gA = O.shape(a[0]), gB = O.shape(b[0]);
    const hexA = colorHex(a[1]), hexB = colorHex(b[1]);
    const out = ease((t - FIRST_SPLIT) / DURATION_E.end);
    const color = O.mixHex(hexA, hexB, e); // no glow: the figure grows in alone
    this.wrap.style.opacity = (growth > 0.02 ? (1 - out) * Math.min(1, growth * 1.6) : 0).toFixed(3);
    this.wrap.style.transform = `scale(${((0.1 + 0.9 * growth) * (1 + 0.08 * out)).toFixed(3)})`;
    if (gA && gB && this.figure._orbi) this.figure._orbi.morph = { d: O.pointsToPath(O.mix(gA.pts, gB.pts, e)), c: color };
    if (t > FIRST_SPLIT + DURATION_E.end) { this.el.remove(); this.done(); }
  }
}

// ---------------------------------------------------------------- flow state

const START = { step: 'welcome', direction: 'forward', person: '', occupation: '', avatarColor: 'blau', avatarFont: 'schlicht', harness: null, notifications: false, form: 'strobi', color: 'pink', orbiName: '', botId: null };
let S = { ...START };
let ui = null; // { root, buehne, ebene, zurueck, punkte, willkommen }
const active = element => !!ui?.layerEl?.contains(element);

const stepOrder = () => ['welcome', 'name', ...(NATIVE ? ['mac'] : []), 'orbi', ...(S.repeat && S.botId ? [] : ['wait', 'programs', 'plugins']), 'save', 'done'];
const dots = () => stepOrder().filter(step => !['welcome', 'wait', 'save', 'done'].includes(step));
function backFrom(currentStep) {
  const steps = stepOrder().filter(step => step !== 'wait' || currentStep === 'wait'), i = steps.indexOf(currentStep);
  if (i <= 0 || currentStep === 'done') return null;
  if (currentStep === 'save') return S.saveFrom || 'orbi';
  const previous = steps[i - 1];
  // In the Mac app the step before "Name" is the app's own window (server setup).
  if (previous === 'welcome' && S.repeat) return null;
  return previous === 'welcome' && NATIVE ? 'app' : previous;
}
// localStorage: closing the app mid-setup comes back to the same step.
function save() { try { localStorage.setItem(S.repeat ? REPEAT_KEY : STATE_KEY, JSON.stringify(S)); } catch {} }
function load(repeat, bot) {
  const settings = store.get().appSettings || {};
  const initial = { ...START, repeat, botId: bot?.id ?? null, person: settings.name || '', occupation: settings.occupation || '',
    avatarColor: settings.avatarColor || START.avatarColor, avatarFont: settings.avatarFont || START.avatarFont };
  if (repeat && bot) {
    initial.orbiName = bot.name;
    initial.form = bot.figure || START.form;
    initial.color = COLORS.find(c => [c.light, c.dark].includes(bot.color?.toLowerCase()))?.name || START.color;
  }
  try {
    const draft = JSON.parse(localStorage.getItem(repeat ? REPEAT_KEY : STATE_KEY));
    // Never replay a completed step or carry another installation's draft to a new primary.
    if (draft && (!draft.botId || draft.botId === bot?.id) && draft.step !== 'done') {
      const resumed = { ...initial, ...draft, repeat, botId: initial.botId };
      // Fields that were only prefilled follow changes made while setup was paused.
      if (draft.edited) for (const key of ['person', 'occupation', 'avatarColor', 'avatarFont', 'orbiName', 'color', 'form']) {
        if (!draft.edited[key] && (repeat || !['orbiName', 'color', 'form'].includes(key))) resumed[key] = initial[key];
      }
      return resumed;
    }
  } catch {}
  return { ...initial, edited: {} };
}
const set = patch => { S = { ...S, ...patch }; save(); };
function editField(key, value) {
  set({ [key]: value, edited: { ...S.edited, [key]: true } });
}

function go(currentStep) {
  if (!ui || ui.saving) return;
  if (currentStep === 'save') S.saveFrom = S.step;
  const steps = stepOrder();
  set({ step: currentStep, direction: steps.indexOf(currentStep) < steps.indexOf(S.step) ? 'back' : 'forward' });
  render();
}

// ---------------------------------------------------------------- steps


function stepName() {
  const form = h('form', 'ob-column tight');
  form.noValidate = true;
  form.innerHTML = `${header(t('Wie heißt du?', 'What is your name?'), t('So sprechen dich deine Orbis an.', 'How your Orbis address you.'))}<div class="ob-monogramm" aria-hidden="true"></div>
    <p class="ob-choice-label sr-only">${t('Dein Avatar: Farbe und Schrift', 'Your avatar: color and font')}</p><div class="ob-avatar-choice"><div class="ob-colors" role="radiogroup" aria-label="${t('Farbe deines Avatars', 'Color of your avatar')}">${AVATAR_COLORS.map(([id, label]) => `<button type="button" class="ob-color" data-color="${id}" role="radio" aria-label="${label}" title="${label}"></button>`).join('')}</div>
      ${segmentHtml({ items: AVATAR_FONTS.map(([id, label]) => ({ id, label, attrs: { 'data-font': id } })), selectedKey: S.avatarFont, size: 'sm', className: 'ob-fonts', label: t('Schrift deines Avatars', 'Font of your avatar') })}</div>
    <label class="fld large"><span>Name</span><input class="field large" name="person" autocomplete="name" maxlength="100"><small role="alert"></small></label>
    <label class="fld large"><span>${t('Beruf (optional)', 'Occupation (optional)')}</span><input class="field large" name="occupation" autocomplete="organization-title" maxlength="120"></label>
    <button class="btn primary large ob-large" type="submit">${t('Weiter', 'Continue')}</button>`;
  const [person, occupation] = [form.person, form.occupation], mono = form.querySelector('.ob-monogramm');
  // Preview an explicit choice only. Opening setup must never write a theme.
  const look = h('div', 'ob-look');
  look.innerHTML = `<span>${t('Aussehen der App', 'Look of the app')}</span>`;
  const themeTabs = pillTabs({ items: [{ value: 'light', label: t('Hell', 'Light') }, { value: 'dark', label: t('Dunkel', 'Dark') }, { value: 'system', label: 'System' }], value: S.theme || store.get().appSettings?.theme || 'dark', label: t('Aussehen der App', 'Look of the app'), onChange: theme => { set({ theme }); applySettings({ theme }); } });
  look.append(themeTabs);
  form.querySelector('[type=submit]').before(look);
  const field = person.closest('.fld'), errorEl = fieldLine(field);
  const setError = text => { errorEl.textContent = text; field.classList.toggle('error', !!text); person.setAttribute('aria-invalid', String(!!text)); };
  // Profile picture (Figma 06.09): initials in the chosen colour and font, saved with the name.
  let fontControl;
  const monogramm = () => {
    mono.textContent = initials(person.value) || '?';
    mono.dataset.color = S.avatarColor;
    mono.dataset.font = S.avatarFont;
    form.querySelectorAll('.ob-color').forEach(b => b.setAttribute('aria-checked', String(b.dataset.color === S.avatarColor)));
    fontControl?.setSelectedKey(S.avatarFont);
    const named = (list, id) => list.find(([value]) => value === id)?.[1] || list[0][1];
    form.querySelector('.ob-choice-label').textContent = t(`Dein Avatar: Farbe ${named(AVATAR_COLORS, S.avatarColor)}, Schrift ${named(AVATAR_FONTS, S.avatarFont)}`, `Your avatar: color ${named(AVATAR_COLORS, S.avatarColor)}, font ${named(AVATAR_FONTS, S.avatarFont)}`);
  };
  form.querySelectorAll('.ob-color').forEach(b => b.addEventListener('click', () => { editField('avatarColor', b.dataset.color); monogramm(); }));
  fontControl = hydrateSegment(form.querySelector('.ob-fonts'), { onSelectionChange: avatarFont => { editField('avatarFont', avatarFont); monogramm(); } });
  person.value = S.person; occupation.value = S.occupation; monogramm();
  person.addEventListener('input', () => { editField('person', person.value); monogramm(); setError(''); });
  occupation.addEventListener('input', () => editField('occupation', occupation.value));
  form.addEventListener('submit', event => {
    event.preventDefault();
    const name = person.value.trim();
    if (!name) { setError(t('Gib deinen Namen ein.', 'Enter your name.')); person.focus(); return; }
    set({ person: name, occupation: occupation.value.trim() });
    go(NATIVE ? 'mac' : 'orbi');
  });
  return form;
}

/** Tile grid whose selected tile grows into a card (old VerbindungsFlaeche). */
/** Programs: the same list as Einstellungen → Programme (providers.js), one clear action per program. */
function stepPrograms() {
  const column = h('div', 'ob-column ob-providers-step');
  column.innerHTML = header(t('Programm auswählen', 'Choose a program'), t('Dein Orbi braucht eine Anmeldung zum Arbeiten. Du kannst sie unter Einstellungen → Programme nachholen.', 'Your Orbi needs a sign-in to work. You can sign in later under Settings → Programs.'));
  const holder = h('div', 'ob-providers');
  const buttons = h('div', 'ob-buttons', '<button class="btn primary large ob-large" type="button"></button>');
  buttons.firstElementChild.addEventListener('click', () => go('plugins'));
  column.append(holder, buttons);
  const usable = entry => !entry?.keyInvalid && (entry?.state === 'ok' || entry?.via === 'key');
  let auth = null;
  function refreshButtons() {
    const ready = PROGRAMS.some(p => usable(auth?.[p.id]));
    buttons.firstElementChild.textContent = ready ? t('Weiter', 'Continue') : t('Später anmelden', 'Sign in later');
  }
  mountPrograms(holder, {
    compact: true,
    onChange: value => {
      if (!active(column)) return;
      auth = value;
      // The first Orbi uses the server's default program when it works, else the first that does.
      if (!usable(auth[S.harness])) {
        const standard = store.get().serverState?.defaultHarness;
        set({ harness: usable(auth[standard]) ? standard : PROGRAMS.find(p => usable(auth[p.id]))?.id || null });
      }
      refreshButtons();
    },
  });
  refreshButtons();
  return column;
}

/** Background setup of a fresh server (GET /api/setup): finished stages (running → ready →
 *  done) or no background work at all (older servers answer 404). */
async function readSetup() {
  try { return await api('setup', 'GET', undefined, true); }
  catch (error) { return error?.status === 404 ? { state: 'done' } : { state: 'unbekannt' }; }
}
/** Where the first three steps of install-server.sh start on the bar: the third loads nearly everything. */
const SETUP_FROM = [0, 0.04, 0.1, 1];
const NO_INTERNET = 'Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter';
const readyForPrograms = progress => ['ready', 'done'].includes(progress?.state);
// The programs' sign-in check takes a few seconds: started ahead, so "Programme" opens ready.

/** Waits until the server has Docker and the programs; programs and plugins need them. */
function stepWait() {
  const column = h('div', 'ob-column');
  column.innerHTML = `<div class="ob-companion"></div>${header(t('OrbitBot wird eingerichtet', 'Setting up OrbitBot'))}
    <div class="ob-wait">${loadingBar()}<p class="ob-wait-row" role="status">${t('Wird geprüft …', 'Checking …')}</p><p class="ob-wait-hint"></p></div><p class="ob-error" role="alert"></p>
    <div class="ob-buttons" hidden><button class="btn primary large ob-large" type="button">${t('Erneut versuchen', 'Try again')}</button></div>
    <button type="button" class="btn quiet large" data-skip>${t('Programme und Plugins später einrichten', 'Set up programs and plugins later')}</button>`;
  column.querySelector('[data-skip]').onclick = () => go('save');
  const bar = column.querySelector('.loading-bar'), rowEl = column.querySelector('.ob-wait-row'), hintEl = column.querySelector('.ob-wait-hint');
  const errorEl = column.querySelector('.ob-error'), refreshButtons = column.querySelector('.ob-buttons');
  column.querySelector('.ob-companion').append(makeFigure(S.form, 72, colorHex(S.color), 'data-state="working" data-follow'));
  let timer = null;
  // `place`: what the server showed last and since when. `beat`: its last sign of life; the installer writes one every
  // 15 seconds, also while a download shows nothing new.
  let place = '', since = 0, beat = null, beatAt = 0;
  const hint = progress => {
    const now = Date.now(), shown = `${progress.step} ${progress.share} ${progress.text}`;
    if (shown !== place) { place = shown; since = now; }
    if (progress.updatedAt !== beat) { beat = progress.updatedAt; beatAt = now; }
    if (progress.state !== 'running' || progress.text === NO_INTERNET) return '';
    const minutes = Math.floor((now - since) / 60_000);
    if (minutes < 1 || now - beatAt > 60_000) return t('Das dauert meist 15 Minuten, bei langsamem Internet bis zu einer Stunde.', 'This usually takes 15 minutes, up to an hour on slow internet.');
    return t(`Lädt noch, seit ${minutes} ${minutes === 1 ? 'Minute' : 'Minuten'} an derselben Stelle. Bei langsamem Internet dauert es bis zu einer Stunde.`, `Still loading, at the same point for ${minutes} ${minutes === 1 ? 'minute' : 'minutes'}. On slow internet it takes up to an hour.`);
  };
  async function query() {
    clearTimeout(timer);
    if (!active(column)) return;
    refreshButtons.hidden = true;
    const progress = await readSetup();
    if (!active(column)) return;
    if (readyForPrograms(progress)) {
      setBar(bar, 1);
      await reloadState().catch(() => {}); // the server found its programs: fresh state for the next step
      if (active(column)) go('programs');
      return;
    }
    if (progress.state === 'failed') {
      errorEl.textContent = serverText(progress.error) || t('Die Einrichtung hat nicht geklappt.', 'Setup did not work.');
      rowEl.textContent = progress.text ? t(`Abgebrochen bei: ${serverText(progress.text)}`, `Stopped at: ${serverText(progress.text)}`) : '';
      hintEl.textContent = '';
      refreshButtons.hidden = false;
      return;
    }
    errorEl.textContent = '';
    refreshButtons.hidden = true;
    const step = Math.min(3, Math.max(0, Number(progress.step) || 0)), done = Math.min(1, Number(progress.share) || 0);
    // Steps 1–3 lead to the programs; their share fills the bar.
    const from = SETUP_FROM[step - 1], share = progress.state === 'running' && step ? Math.min(0.97, from + done * (SETUP_FROM[step] - from)) : undefined;
    setBar(bar, share);
    rowEl.textContent = progress.state === 'unbekannt' ? t('OrbitBot antwortet gerade nicht …', 'OrbitBot is not responding right now …') : `${serverText(progress.text) || t('Einrichtung läuft', 'Setup is running')} …`;
    hintEl.textContent = hint(progress);
    timer = setTimeout(query, 2000);
  }
  // Only shown after a failure: starts the setup on the server again.
  refreshButtons.querySelector('button').addEventListener('click', async event => {
    const button = event.currentTarget;
    setBusy(button);
    try { await api('setup/retry', 'POST', undefined, true); await query(); }
    catch (error) { errorEl.textContent = germanError(error); }
    setBusy(button, false);
  });
  setTimeout(query); // once the step is on the page
  return column;
}

/** Plugins: first the Composio key (only if the server has none), then one-click tiles. */
function stepPlugins() {
  const column = h('div', 'ob-column ob-plugins-step');
  const next = () => go('save');
  const alive = () => active(column);
  const show = (content, soft = true) => {
    const restore = column.contains(document.activeElement);
    column.replaceChildren(...content);
    if (restore) focusStep(column);
    if (soft) { column.classList.remove('o-step-soft'); void column.offsetWidth; column.classList.add('o-step-soft'); }
  };
  // Loading: the one shared wait ring and a line of text (no Orbis here).
  const load = () => {
    const skip = h('button', 'btn large', t('Überspringen', 'Skip'));
    skip.onclick = next;
    return [h('div', 'ob-header', `<h1>${t('Plugins verbinden', 'Connect plugins')}</h1>`),
      h('div', 'ob-wait', `${loadingRing(22)}<p class="ob-wait-row" role="status">${t('Wird geladen …', 'Loading …')}</p>`), skip];
  };

  /** No Composio key yet: the same steps as Einstellungen → Plugins; "Überspringen" while the field is empty. */
  function keyPhase() {
    const headerEl = h('div', 'ob-header', `<h1>${t('Plugins verbinden', 'Connect plugins')}</h1><p>${t('Optional. Du kannst das jederzeit unter Einstellungen → Plugins nachholen.', 'Optional. You can do this at any time under Settings → Plugins.')}</p>`);
    const holder = h('div', 'ob-composio');
    const block = mountComposio(holder, { inline: false, onPaste: () => go.click(), onSaved: () => { if (alive()) { show(load(), false); tilePhase(); } } });
    const buttons = h('div', 'ob-buttons', `<button class="btn primary large ob-large" type="button">${t('Überspringen', 'Skip')}</button><button class="btn quiet large ob-large" type="button" hidden>${t('Überspringen', 'Skip')}</button>`);
    const [go, skip] = buttons.children, input = holder.querySelector('input');
    skip.addEventListener('click', next);
    // Empty field: the main button skips. Filled: it saves, and "Überspringen" stays reachable below it.
    const label = () => { const filled = !!input.value.trim(); go.textContent = filled ? t('Weiter', 'Continue') : t('Überspringen', 'Skip'); skip.hidden = !filled; };
    input.addEventListener('input', label);
    input.addEventListener('keydown', event => { if (event.key === 'Enter' && !composing(event)) { event.preventDefault(); go.click(); } });
    go.addEventListener('click', async () => {
      if (!input.value.trim()) { next(); return; }
      go.disabled = skip.disabled = true; go.setAttribute('aria-busy', 'true'); go.innerHTML = loadingText(t('Wird geprüft …', 'Checking …'));
      if (!await block.submit() && alive()) { go.disabled = skip.disabled = false; go.removeAttribute('aria-busy'); label(); }
    });
    show([headerEl, holder, buttons]);
  }

  async function tilePhase() {
    let entries = [];
    let loadError = '';
    try { entries = (await api('plugins/suggestions', 'GET', undefined, true)).plugins || []; }
    catch { loadError = t('Die Plugins konnten nicht geladen werden.', 'The plugins could not be loaded.'); }
    if (!alive()) return;
    const rang = p => { const n = SUGGESTION.findIndex(v => v.id === p.slug); return n < 0 ? 99 : n; };
    entries = entries.sort((x, y) => rang(x) - rang(y)).slice(0, 6); // Figma order: Gmail, Kalender, Drive, Notion, Slack, GitHub
    const statusMap = new Map(entries.map(p => [p.slug, p.connectionStatus === 'connected' ? 'on' : 'off'])); // an | aus | warte
    const timer = new Map(), links = new Map();
    // One line under the grid: an error (red, with retry), else the sign-in link of a waiting tile, else a hint.
    const errorEl = h('p', 'ob-hint');
    errorEl.setAttribute('role', 'alert');
    let messageText = loadError;
    const refreshButtons = h('div', 'ob-buttons', `<button class="btn primary large ob-large" type="button">${t('Einrichtung speichern', 'Save setup')}</button>`);
    refreshButtons.children[0].addEventListener('click', next);
    let errorSlug = null;
    const end = slug => { const t = timer.get(slug); if (t) { clearInterval(t.interval); removeEventListener('focus', t.focusListener); timer.delete(slug); } };
    const tidy = () => { [...timer.keys()].forEach(end); };
    const notice = () => {
      const sleep = entries.find(p => statusMap.get(p.slug) === 'waiting' && links.get(p.slug));
      errorEl.className = messageText ? 'ob-error' : 'ob-hint';
      if (messageText) {
        errorEl.innerHTML = `${esc(messageText)}${errorSlug ? ` <button class="ob-retry" type="button">${t('Erneut versuchen', 'Try again')}</button>` : ''}`;
        errorEl.querySelector('.ob-retry')?.addEventListener('click', () => { const p = entries.find(e => e.slug === errorSlug); if (p) connect(p); });
      } else if (sleep) {
        errorEl.innerHTML = t(`Kein Fenster aufgegangen? <a href="${esc(links.get(sleep.slug))}" target="_blank" rel="noopener noreferrer">Erneut öffnen</a>`, `No window opened? <a href="${esc(links.get(sleep.slug))}" target="_blank" rel="noopener noreferrer">Open again</a>`);
      } else errorEl.textContent = '';
    };
    const showError = (text, slug = null) => { messageText = text; errorSlug = slug; notice(); };
    const display = p => ({ googlecalendar: t('Kalender', 'Calendar'), googledrive: 'Drive' })[p.slug] || p.name;
    const logo = p => {
      const chip = h('span', 'ob-logo');
      const brand = brandLogo(p.slug, 28);
      if (brand) chip.innerHTML = brand;
      else if (p.logoUrl) {
        const image = h('img');
        image.alt = '';
        image.loading = 'lazy';
        image.addEventListener('error', () => { chip.innerHTML = svg('plug', 28); });
        image.src = p.logoUrl;
        chip.append(image);
      } else chip.innerHTML = svg('plug', 28);
      return chip;
    };
    const pluginGroup = createCheckboxButtonGroup({
      className: 'ob-tiles three ob-plugins', layout: 'grid', columns: 3, controlled: true, ariaLabel: t('Plugins verbinden', 'Connect plugins'),
      items: entries.map(p => ({ value: p.slug, label: display(p), description: t('Verbinden', 'Connect'), content: logo(p), className: 'ob-tile', attrs: { 'data-slug': p.slug } })),
      onChange: (_values, { value }) => { const plugin = entries.find(p => p.slug === value); if (plugin) connect(plugin); },
    });
    const grid = pluginGroup.el;
    // Cards are built once; a state change only moves the check, text and waiting ring.
    const draw = () => {
      pluginGroup.setValue(entries.filter(p => statusMap.get(p.slug) === 'on').map(p => p.slug));
      entries.forEach(p => {
        const button = grid.querySelector(`[data-slug="${CSS.escape(p.slug)}"]`);
        const value = statusMap.get(p.slug), previous = button.dataset.switchState;
        if (value !== previous) {
          button.dataset.switchState = value;
          button.classList.toggle('running', value === 'waiting');
          button.classList.toggle('new', value === 'on' && previous !== undefined);
          button.disabled = value === 'on';
          button.toggleAttribute('data-disabled', value === 'on');
          button.querySelector('[data-slot="description"]').textContent = value === 'on' ? t('Verbunden', 'Connected') : value === 'waiting' ? t('Wartet auf dich …', 'Waiting for you …') : t('Verbinden', 'Connect');
        }
        let waiting = button.querySelector(':scope > .ob-plugin-waiting');
        if (!waiting) { waiting = h('span', 'ob-plugin-waiting'); waiting.setAttribute('aria-hidden', 'true'); button.append(waiting); }
        waiting.innerHTML = value === 'waiting' ? loadingRing(16) : '';
      });
      notice();
    };
    const finished = slug => { end(slug); links.delete(slug); statusMap.set(slug, 'on'); draw(); };
    const fail = (p, text) => { end(p.slug); links.delete(p.slug); statusMap.set(p.slug, 'off'); draw(); showError(text, p.slug); };
    function observe(p, accountId) {
      const start = Date.now();
      let running = false;
      const check = async () => {
        if (running || document.hidden) return; // a hidden window checks again on focus
        if (!alive()) return tidy();
        if (Date.now() - start > 10 * 60 * 1000) return fail(p, t(`${display(p)}: Die Anmeldung hat zu lange gedauert.`, `${display(p)}: The sign-in took too long.`));
        running = true;
        try {
          const result = await api(`plugins/${encodeURIComponent(p.slug)}/status?accountId=${encodeURIComponent(accountId)}`, 'GET', undefined, true);
          if (!alive() || !timer.has(p.slug)) return;
          if (result.connectionStatus === 'connected') finished(p.slug);
          else if (result.connectionStatus === 'failed') fail(p, t(`${display(p)}: Die Anmeldung hat nicht geklappt.`, `${display(p)}: The sign-in did not work.`));
        } catch { /* temporary network error: the next tick tries again */ }
        finally { running = false; }
      };
      end(p.slug);
      const focusListener = () => check();
      addEventListener('focus', focusListener);
      timer.set(p.slug, { interval: setInterval(check, 3000), focusListener });
    }
    async function connect(p) {
      if (statusMap.get(p.slug) !== 'off') return;
      showError('');
      end(p.slug);
      statusMap.set(p.slug, 'waiting');
      draw();
      try {
        const result = await api(`plugins/${encodeURIComponent(p.slug)}/connect`, 'POST', {}, true);
        if (!alive()) return;
        if (result.status === 'connected') return finished(p.slug);
        if (!result.url || !result.accountId) throw new Error(t('Der Dienst hat keinen Anmeldelink geliefert.', 'The service did not return a sign-in link.'));
        links.set(p.slug, result.url);
        observe(p, result.accountId);
        // A blocked pop-up leaves the "Erneut öffnen" link under the grid.
        window.open(result.url, '_blank', 'noopener,noreferrer');
        draw();
      } catch {
        if (!alive()) return;
        fail(p, t(`${display(p)} ließ sich nicht verbinden.`, `${display(p)} could not be connected.`));
      }
    }
    const surfaceGrid = h('div', 'ob-surface-grid');
    surfaceGrid.append(grid);
    const content = [h('div', 'ob-header', `<h1>${t('Plugins verbinden', 'Connect plugins')}</h1><p>${t('Optional.', 'Optional.')}</p>`), surfaceGrid];
    if (!loadError && !entries.length) messageText = t('Gerade keine Vorschläge.', 'No suggestions right now.');
    draw();
    show([...content, errorEl, refreshButtons]);
    if (loadError) {
      const retry = h('button', 'btn primary small', t('Erneut versuchen', 'Try again'));
      retry.type = 'button';
      retry.addEventListener('click', () => { show(load(), false); tilePhase(); });
      errorEl.after(retry);
    }
    // Stop polling once the setup leaves this step (the layer is replaced).
    const guard = setInterval(() => { if (!alive()) { clearInterval(guard); tidy(); } }, 1000);
  }

  function checkPlugins() {
    show(load(), false);
    api('setup/composio', 'GET', undefined, true).then(setup => {
      if (!alive()) return;
      if (setup.configured) return tilePhase();
      keyPhase();
    }).catch(error => {
      if (!alive()) return;
      const errorEl = h('p', 'ob-error', esc(germanError(error)));
      errorEl.setAttribute('role', 'alert');
      const refreshButtons = h('div', 'ob-buttons', `<button class="btn primary large" type="button">${t('Erneut versuchen', 'Try again')}</button><button class="btn large" type="button">${t('Überspringen', 'Skip')}</button>`);
      refreshButtons.firstElementChild.onclick = checkPlugins;
      refreshButtons.lastElementChild.onclick = next;
      show([h('div', 'ob-header', `<h1>${t('Plugins verbinden', 'Connect plugins')}</h1>`), errorEl, refreshButtons]);
    });
  }
  checkPlugins();
  return column;
}

function stepMac() {
  const column = h('div', 'ob-column');
  column.innerHTML = `${header(t('Was darf OrbitBot?', 'What may OrbitBot do?'), t('Alles ist optional. Du kannst den Zugriff später ändern.', 'All permissions are optional. You can change access later.'))}<div class="ob-list"></div>
    <p class="ob-error" role="alert"></p>
    <div class="ob-buttons"><button class="btn large ob-large" type="button" data-all>${t('Alle erlauben', 'Allow all')}</button><button class="btn primary large ob-large" type="button" data-next>${t('Weiter', 'Continue')}</button></div>`;
  const list = column.querySelector('.ob-list'), errorEl = column.querySelector('.ob-error');
  // Top to bottom is also the order of "Alle erlauben": first what takes one click (a macOS
  // prompt or nothing), then what needs OrbitBot dragged into a System Settings list.
  const PERMISSIONS = [
    { id: 'notifications', name: t('Benachrichtigungen', 'Notifications'), detail: t('Wenn ein Orbi antwortet oder dich braucht', 'When an Orbi replies or needs you'), icon: 'bell' },
    { id: 'login', name: t('Beim Anmelden öffnen', 'Open at login'), detail: t('OrbitBot startet, sobald du deinen Mac einschaltest.', 'OrbitBot starts as soon as you turn on your Mac.'), icon: 'clock' },
    { id: 'screen', name: t('Bildschirm sehen', 'See the screen'), detail: can('liveScreen') ? t('Für Screenshots und den Live-Bildschirm.', 'For screenshots and the live screen.') : t('Damit Orbis in deinen Apps sehen, was sie tun.', 'So Orbis can see what they do in your apps.'), icon: 'image', pane: t('Bildschirmaufnahme', 'Screen Recording') },
    { id: 'input', name: t('Apps steuern', 'Control apps'), detail: t('Damit Orbis für dich klicken und tippen können.', 'So Orbis can click and type for you.'), icon: 'desktop', pane: t('Bedienungshilfen', 'Accessibility') },
  ];
  const permissions = {};
  let running = null, waitingFor = null, checkNow = null;
  let overwrite = false; // macOS 27.3+: app control lives in “System & App Protection Override”
  const allowed = id => permissions[id] === true;
  const rows = PERMISSIONS.map(({ id }) => {
    const button = h('button', 'ob-row');
    button.type = 'button';
    button.onclick = () => { if (waitingFor === id) checkNow?.(); else requests(id); };
    list.append(button);
    return button;
  });
  const render = () => {
    PERMISSIONS.forEach((permission, index) => {
      const button = rows[index];
      button.dataset.switchState = allowed(permission.id) ? 'allowed' : 'opened';
      button.title = permission.detail;
      const isWaiting = waitingFor === permission.id;
      const locked = allowed(permission.id) && permission.id !== 'login';
      button.setAttribute('aria-disabled', String(locked || (!!running && !isWaiting)));
      const sub = isWaiting ? (permission.id === 'input' && overwrite ? t('Auf ⓘ neben OrbitBot klicken, „Control Your Entire Mac and All Apps“ wählen', 'Click ⓘ next to OrbitBot and choose “Control Your Entire Mac and All Apps”') : t('In der geöffneten Liste einschalten', 'Turn it on in the list that opened'))
        : permission.detail;
      const right = allowed(permission.id) && !isWaiting ? `<span class="ob-permission allowed">${svg('check', 16)}${t('Erlaubt', 'Allowed')}</span>`
        : isWaiting ? `<span class="ob-permission done">${t('Prüfen', 'Check')}</span>`
          : running === permission.id ? `<span class="ob-permission">${loadingRing(16)}</span>` : `<span class="ob-permission">${t('Erlauben', 'Allow')}</span>`;
      button.innerHTML = `<span class="ob-symbol">${svg(permission.icon, 16)}</span><span class="ob-row-text"><b>${esc(permission.name)}</b>${sub ? `<small class="o-veil">${esc(sub)}</small>` : ''}</span>${right}`;
    });
    const all = PERMISSIONS.every(permission => allowed(permission.id));
    const allButton = column.querySelector('[data-all]');
    allButton.disabled = all || running !== null;
    allButton.textContent = all ? t('Alles erlaubt', 'All allowed') : t('Alle erlauben', 'Allow all');
    column.querySelector('[data-next]').textContent = PERMISSIONS.some(p => allowed(p.id)) ? t('Weiter', 'Continue') : t('Überspringen', 'Skip');
  };
  let revision = 0;
  const update = status => {
    for (const id of ['screen', 'input', 'notifications']) permissions[id] = status[id] === true;
  };
  const read = async () => {
    if (running) return;
    const ticket = ++revision;
    try {
      const [status, access] = await Promise.all([native('app_status'), native('permission_status')]);
      if (!active(column) || revision !== ticket) return;
      update(access);
      permissions.login = !!status.openAtLogin;
      overwrite = !!status.overridePane;
      errorEl.textContent = '';
    } catch (error) { if (revision === ticket) errorEl.textContent = germanError(error); }
    render();
  };
  // Checking only wakes the poll. Only the OS can confirm a grant.
  const waitUntil = async permission => {
    waitingFor = permission.id;
    render();
    const end = Date.now() + 120000;
    try {
      while (Date.now() < end) {
        const manual = await new Promise(resolve => {
          const timer = setTimeout(() => resolve(false), 1500);
          checkNow = () => { clearTimeout(timer); resolve(true); };
        });
        checkNow = null;
        if (!active(column)) return;
        update(await native('permission_status'));
        if (allowed(permission.id)) return;
        if (manual) break;
      }
      errorEl.textContent = t(`${permission.name} ist noch nicht bestätigt. Prüfe den Schalter in den Systemeinstellungen oder starte OrbitBot neu.`, `${permission.name} is still unconfirmed. Check System Settings or restart OrbitBot.`);
    } finally { waitingFor = null; checkNow = null; }
  };
  const notYet = t('Benachrichtigungen sind noch nicht erlaubt.', 'Notifications are not allowed yet.');
  /** `all`: one request of "Alle erlauben"; a no to notifications then opens no System Settings window over the next request. */
  async function requests(id, all = false) {
    if (running !== null) return;
    if (allowed(id) && id !== 'login') return; // macOS permissions can only be revoked in System Settings
    revision++;
    errorEl.textContent = '';
    running = id;
    render();
    try {
      if (id === 'login') {
        const result = await native('set_open_at_login', { enabled: !permissions.login });
        permissions.login = !!result.enabled;
      } else if (id === 'notifications') {
        // Wait for the answer in macOS's own prompt, so the next request never overlaps it.
        await native('request_permission', { kind: 'notifications' });
        let answer = null;
        for (const end = Date.now() + 120000; answer === null && Date.now() < end && active(column);) {
          await sleep(400);
          if (!active(column)) return;
          answer = (await native('permission_status')).notifications ?? null;
        }
        if (!active(column)) return;
        permissions.notifications = answer === true;
        set({ notifications: answer === true });
        if (!answer) errorEl.textContent = notYet;
        // Declined before: macOS asks only once, so its settings are the way back.
        if (answer === false && !all) await native('open_permission_settings', { kind: 'notifications' }).catch(() => {});
      } else {
        const permission = PERMISSIONS.find(r => r.id === id);
        await native('request_permission', { kind: id });
        if (!active(column)) return;
        update(await native('permission_status'));
        if (active(column) && !allowed(id)) {
          await native('open_permission_settings', { kind: id });
          if (active(column)) await waitUntil(permission);
        }
      }
    } catch (error) { errorEl.textContent = germanError(error); }
    running = null;
    render();
  }
  column.querySelector('[data-all]').addEventListener('click', async () => {
    for (const permission of PERMISSIONS) {
      if (!active(column)) break;
      if (!allowed(permission.id)) await requests(permission.id, true);
      if (!allowed(permission.id) && permission.pane) break; // its list in System Settings is still open
    }
    if (active(column) && !errorEl.textContent && !allowed('notifications')) errorEl.textContent = notYet;
  });
  column.querySelector('[data-next]').onclick = () => go('orbi');
  addEventListener('focus', read, { signal: ui.step.signal });
  render();
  read();
  return column;
}

function stepOrbi() {
  if (!S.orbiName) set({ orbiName: nameSuggestion() });
  const form = h('form', 'ob-column');
  form.noValidate = true;
  const edit = S.repeat && S.botId;
  form.innerHTML = `${header(edit ? t('Dein Orbi', 'Your Orbi') : t('Dein erster Orbi', 'Your first Orbi'), t('Wähle Farbe, Form und Namen.', 'Choose a color, shape and name.'))}<div class="ob-color-choice"><div class="ob-preview o-first" data-anchor="orbi"></div>
    <div class="ob-colors" role="radiogroup" aria-label="${t('Farbe', 'Color')}"></div></div><div class="ob-shapes" role="radiogroup" aria-label="${t('Form', 'Shape')}"></div>
    <label class="fld large"><span>Name</span><input class="field large" name="orbiName" autocomplete="off" maxlength="40"><small role="alert"></small></label>
    <button class="btn primary large ob-large" type="submit">${t('Weiter', 'Continue')}</button>`;
  const preview = form.querySelector('.ob-preview'), colors = form.querySelector('.ob-colors'), shapes = form.querySelector('.ob-shapes');
  const input = form.orbiName, button = form.querySelector('[type=submit]');
  if (edit) button.textContent = t('Speichern', 'Save');
  const field = input.closest('.fld'), hint = fieldLine(field);
  const errorEl = { set textContent(text) { hint.textContent = text; field.classList.toggle('error', !!text); input.setAttribute('aria-invalid', String(!!text)); } };
  input.value = S.orbiName;
  input.addEventListener('mousedown', event => { event.preventDefault(); input.focus(); input.select(); }, { once: true }); // typing replaces the suggested name
  const drawPreview = () => {
    const wrap = h('span', 'o-orbi-switch');
    wrap.append(makeFigure(S.form, 140, colorHex(S.color), 'data-state="lebendig" data-follow'));
    preview.replaceChildren(wrap);
  };
  const dots = [], cells = [];
  const drawChoice = () => {
    if (!dots.length) { // build the choices once; later only the chosen mark moves, so its transition can play
      COLORS.forEach(color => {
        const button = h('button', 'ob-dot', '<i></i>');
        button.type = 'button';
        button.setAttribute('role', 'radio');
        button.setAttribute('aria-label', color.text);
        button.addEventListener('click', () => { editField('color', color.name); drawPreview(); drawChoice(); });
        colors.append(button);
        dots.push([button, color]);
      });
      SHAPES.forEach(([avatar, label]) => {
        const button = h('button', 'ob-form');
        button.type = 'button';
        button.setAttribute('role', 'radio');
        button.setAttribute('aria-label', label);
        button.addEventListener('click', () => { editField('form', avatar); drawPreview(); drawChoice(); });
        shapes.append(button);
        cells.push([button, avatar]);
      });
    }
    dots.forEach(([button, color]) => {
      button.setAttribute('aria-checked', String(color.name === S.color));
      button.firstElementChild.style.background = isDark() ? color.dark : color.light;
    });
    cells.forEach(([button, avatar]) => {
      button.setAttribute('aria-checked', String(avatar === S.form));
      if (button.dataset.color !== S.color) { button.replaceChildren(makeFigure(avatar, 30, colorHex(S.color))); button.dataset.color = S.color; } // the figures follow the colour
    });
  };
  drawPreview(); drawChoice();
  input.addEventListener('input', () => { editField('orbiName', input.value); errorEl.textContent = ''; });
  form.addEventListener('submit', event => {
    event.preventDefault();
    const name = input.value.trim();
    if (!name) { errorEl.textContent = t('Gib deinem Orbi einen Namen.', 'Give your Orbi a name.'); input.focus(); return; }
    set({ orbiName: name });
    go(edit ? 'save' : 'wait');
  });
  return form;
}

/** Re-read before retrying: a POST can have succeeded even when its reply was lost. */
async function createOrbi() {
  const bots = await api('bots', 'GET', undefined, true);
  const current = S.botId ? bots.find(bot => bot.id === S.botId) : bots.find(bot => bot.primary);
  if (!current && (S.botId || bots.length)) throw new Error(t('Die Orbi-Liste hat sich geändert. Lade OrbitBot neu.', 'The Orbi list changed. Reload OrbitBot.'));
  const body = {};
  if (!S.repeat || !current || S.edited?.orbiName) body.name = S.orbiName.trim();
  if (!S.repeat || !current || S.edited?.form) body.figure = S.form;
  if (!S.repeat || !current || S.edited?.color) body.color = colorHex(S.color, true);
  if (!S.repeat && S.harness) body.harness = S.harness;
  if (!current || (!S.repeat && current.primary && !current.job)) body.job = FIRST_JOB;
  if (current) for (const key of Object.keys(body)) if (current[key] === body[key]) delete body[key];
  if (!Object.keys(body).length) return current;
  const bot = current
    ? await api(`bots/${encodeURIComponent(current.id)}`, 'PATCH', { ...body, version: current.version }, true)
    : await api('bots', 'POST', { ...body, primary: true }, true);
  if (!bot?.id) throw new Error(t('OrbitBot hat das Speichern nicht bestätigt.', 'OrbitBot did not confirm the save.'));
  return bot;
}

function stepSave() {
  const column = h('div', 'ob-column');
  column.innerHTML = `${header(t('Einrichtung speichern', 'Save setup'))}<p class="ob-wait-row" role="status"></p><p class="ob-error" role="alert"></p>
    <button type="button" class="btn primary large" hidden>${t('Erneut versuchen', 'Try again')}</button>`;
  const retry = column.querySelector('button'), status = column.querySelector('[role=status]'), error = column.querySelector('[role=alert]');
  async function submit() {
    if (!active(column) || ui.saving) return;
    ui.saving = ui.back.disabled = ui.cancel.disabled = retry.hidden = true;
    error.textContent = '';
    status.innerHTML = loadingText(t('Wird gespeichert …', 'Saving …'));
    try {
      const bot = await createOrbi();
      set({ botId: bot.id, orbiName: bot.name });
      putSavedBot(bot);
      const settings = store.get().appSettings || {};
      const patch = {};
      for (const key of ['person', 'occupation', 'avatarFont', 'avatarColor']) {
        const field = key === 'person' ? 'name' : key;
        if ((!S.edited || S.edited[key]) && S[key] !== (settings[field] || START[key])) patch[field] = S[key];
      }
      if (S.theme && S.theme !== settings.theme) patch.theme = S.theme;
      // Reading the Mac's notification permission is optional here: if it fails, the setup still saves.
      const allowed = NATIVE && S.notifications && !settings.notifications?.enabled && (await native('permission_status').catch(() => null))?.notifications === true;
      if (allowed) patch.notifications = { enabled: true };
      if (settings.setupDone !== true) patch.setupDone = true;
      if (Object.keys(patch).length) {
        const saved = await saveSettings(patch, true);
        if (patch.setupDone && saved?.setupDone !== true) throw new Error(t('Die Einrichtung wurde nicht bestätigt.', 'Setup was not confirmed.'));
      }
      // Without a sign-in the first Orbi waits on a program that cannot work: the first sign-in later moves it (providers.js).
      if (!S.repeat && !S.harness) bindFirstSignIn(bot.id);
      ui.saving = false;
      go('done');
      try { localStorage.setItem(DONE_KEY, '1'); localStorage.removeItem(S.repeat ? REPEAT_KEY : STATE_KEY); } catch {}
    } catch (failure) {
      ui.saving = ui.back.disabled = ui.cancel.disabled = retry.hidden = false;
      status.textContent = '';
      error.textContent = failure instanceof TypeError ? t('Ich erreiche OrbitBot gerade nicht. Prüf kurz die Verbindung und versuch es noch einmal.', 'I cannot reach OrbitBot right now. Check the connection and try again.') : germanError(failure);
      retry.focus();
    }
  }
  retry.onclick = submit;
  queueMicrotask(submit);
  return column;
}

function stepDone() {
  const root = h('div', 'ob-layer');
  const box = h('div', 'ob-done');
  const name = S.orbiName.trim() || t('Dein Orbi', 'Your Orbi');
  const figureSlot = h('div', 'ob-done-figure');
  const signIn = !S.repeat && !S.harness;
  const text = h('div', 'ob-done-text', `${header(t(`${name} ist gespeichert.`, `${name} is saved.`), signIn ? t('Zum Arbeiten braucht dein Orbi noch eine Anmeldung.', 'Your Orbi needs a program sign-in to work.') : '')}
    ${signIn ? `<button class="btn primary large ob-large" type="button" data-sign-in>${t('Jetzt anmelden', 'Sign in now')}</button>` : ''}<button class="btn ${signIn ? '' : 'primary'} large ob-large" type="button" data-to-chat>${t('Zum Chat', 'To the chat')}</button>`);
  box.append(figureSlot, text);
  root.append(box);
  const wave = h('span');
  wave.append(makeFigure(S.form, 126, colorHex(S.color), 'data-state="lebendig"'));
  figureSlot.append(wave);
  setTimeout(() => {
    box.classList.add('present');
    if (!lowMotion()) {
      figureSlot.prepend(h('span', 'o-done-sparks', '<i></i><i></i><i></i>'));
      wave.className = 'o-wave';
    }
  }, lowMotion() ? 0 : 250);
  text.querySelectorAll('button').forEach(button => button.addEventListener('click', () => {
    if (!active(box)) return;
    finish(S.botId);
    if (button.hasAttribute('data-sign-in')) window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'programs' }, cancelable: true }));
  }));
  return root;
}

// ---------------------------------------------------------------- shell

function welcomeLayer() {
  const root = h('div', 'ob-welcome'), inner = h('div', 'ob-welcome-text');
  root.append(inner);
  const worte = [t('Willkommen', 'Welcome'), t('bei', 'to'), 'OrbitBot'];
  inner.innerHTML = `<h1 class="ob-title"><span class="sr-only">${t('Willkommen bei OrbitBot', 'Welcome to OrbitBot')}</span><span aria-hidden="true">${worte.map(w => `<span class="ob-word">${w}</span>`).join('')}</span></h1>
    <p class="ob-sub ob-on">${t('Richte deinen ersten Orbi ein.', 'Set up your first Orbi.')}</p><div class="ob-go ob-on"><button class="btn primary large ob-large" type="button" tabindex="-1">${t('Los geht’s', 'Let’s go')}</button></div>`;
  inner.querySelectorAll('.ob-word').forEach((word, n) => { word.style.transitionDelay = `${150 + n * 90}ms`; });
  inner.querySelector('.ob-sub').style.transitionDelay = '420ms';
  inner.querySelector('.ob-go').style.transitionDelay = '540ms';
  inner.querySelector('button').addEventListener('click', event => {
    event.currentTarget.disabled = true;
    if (!lowMotion()) {
      ui.stage.setKey('together');
      root.classList.remove('ob-visible');
      setTimeout(() => { if (ui?.welcome === root) go('name'); }, 220);
    } else go('name');
  });
  return root;
}

function visible(layerEl) {
  layerEl.classList.add('ob-visible');
  const button = layerEl.querySelector('button');
  button.tabIndex = 0;
  button.focus({ preventScroll: true });
}

function focusStep(layer) {
  const target = layer.querySelector('input[name=person], input[name=orbiName]') || layer.querySelector('h1');
  if (!target) return;
  if (target.tagName === 'H1') target.tabIndex = -1;
  target.focus({ preventScroll: true });
}

function radioKeys(group) {
  const items = [...group.querySelectorAll('[role=radio]')];
  const sync = () => items.forEach(item => { item.tabIndex = item.getAttribute('aria-checked') === 'true' ? 0 : -1; });
  sync();
  group.addEventListener('click', sync);
  group.onkeydown = event => {
    const move = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!move) return;
    event.preventDefault();
    const item = items[(items.indexOf(event.target) + move + items.length) % items.length];
    item.click(); item.focus();
  };
}

function render() {
  if (!ui) return;
  ui.step?.abort();
  ui.step = new AbortController();
  const { root } = ui;
  const currentStep = S.step;
  root.dataset.step = currentStep;
  root.dataset.direction = S.direction;
  ui.stage.setKey(keyOf(currentStep, currentStep === 'welcome' ? ui.scene : 'ring'));
  ui.welcome?.remove();
  ui.welcome = null;
  if (currentStep === 'welcome') {
    ui.welcome = welcomeLayer();
    root.append(ui.welcome);
    if (ui.scene === 'ring') visible(ui.welcome);
  }
  const target = backFrom(currentStep);
  ui.cancel.hidden = currentStep === 'done';
  ui.back.disabled = ui.cancel.disabled = false;
  ui.back.hidden = !target;
  ui.back.onclick = () => {
    if (target === 'app' && NATIVE) native('change_server').catch(error => {
      if (ui?.root === root && S.step === 'name') root.querySelector('.ob-layer:not([inert]) small[role=alert]').textContent = germanError(error);
    });
    else if (target) go(target);
  };
  // In the Mac app the first dot is the server, done in the app's own window: one row of
  // dots from the server choice to the last step, in the same place in both windows.
  const steps = [...(NATIVE && !S.repeat ? ['server'] : []), ...dots()], active = steps.indexOf(currentStep === 'wait' ? 'programs' : currentStep);
  ui.dots.hidden = active < 0;
  ui.dots.setAttribute('aria-valuemax', String(steps.length));
  ui.dots.setAttribute('aria-valuenow', String(active + 1));
  // The dots stay and only change class, so the active pill glides from one dot to the next.
  if (ui.dots.children.length !== steps.length) ui.dots.innerHTML = '<span></span>'.repeat(steps.length);
  [...ui.dots.children].forEach((dot, n) => { dot.className = n === active ? 'active' : n < active ? 'finished' : ''; });
  // The old step fades out while the new one comes in (no hard cut).
  const alt = ui.layerEl;
  if (alt) {
    alt.inert = true;
    alt.querySelectorAll('button, input, a, [tabindex]').forEach(item => { item.tabIndex = -1; });
    if (lowMotion()) alt.remove();
    else { alt.classList.remove('o-step', 'o-step-soft'); alt.classList.add('o-step-off'); setTimeout(() => alt.remove(), 160); }
  }
  ui.layerEl = null;
  const content = { name: stepName, programs: stepPrograms, wait: stepWait, plugins: stepPlugins, mac: stepMac, orbi: stepOrbi, save: stepSave }[currentStep];
  if (content) {
    ui.layerEl = h('div', 'ob-layer o-step');
    ui.layerEl.append(content());
    root.append(ui.layerEl);
    ui.layerEl.querySelectorAll('.ob-colors, .ob-shapes').forEach(radioKeys);
    const layerEl = ui.layerEl, nr = stepOrder().indexOf(currentStep);
    requestAnimationFrame(() => { if (ui?.layerEl === layerEl) ui.stage.arrange(nr, layerEl.firstElementChild); });
  } else if (currentStep === 'done') {
    ui.layerEl = stepDone();
    root.append(ui.layerEl);
  }
  if (ui.layerEl) focusStep(ui.layerEl);
}

function cancel() {
  if (ui.saving) return;
  if (S.step === 'done') return finish(S.botId);
  finish(); // first: keepTheme must be gone before the stored look comes back
  if (S.theme) applySettings({ theme: store.get().appSettings?.theme || 'dark' });
}

/** Server settings that arrive during setup carry the stored look; the one chosen here stays until it is saved. Put off by
 *  a microtask (before the next frame): applyAppSettings stores first and applies the server's look afterwards. */
function keepTheme() {
  queueMicrotask(() => { if (ui && S.step !== 'done' && S.theme && shownSettings().theme !== S.theme) applySettings({ theme: S.theme }); });
}

/** Provider dialogs have their own keyboard handling above the setup layer. */
function keyLock(event) {
  if (!ui) return;
  if ((event.metaKey || event.ctrlKey) && ['k', 'n', 'b'].includes(event.key.toLowerCase())) {
    event.preventDefault(); event.stopImmediatePropagation(); return;
  }
  if (document.querySelector('.ob ~ .modal.open:not([inert]), .ob ~ .popover:not([inert]), .ob ~ .pop.open:not([inert])')) return;
  if (event.key === 'Tab') { event.stopImmediatePropagation(); trapFocus(event, ui.root); }
  if (event.key !== 'Escape') return;
  event.stopImmediatePropagation();
  // Escape ends an IME composition first. In a text field it only leaves the field (a second
  // Escape ends the setup), so a stray key while typing does not throw the step away.
  if (composing(event)) return;
  event.preventDefault();
  if (event.target.closest?.('input:not([type=checkbox]):not([type=radio]):not([type=button]), textarea, [contenteditable=""], [contenteditable="true"]')) {
    const card = event.target.closest('.ob') || ui.root;
    if (!card.hasAttribute('tabindex')) card.tabIndex = -1;
    card.focus({ preventScroll: true });
    return;
  }
  cancel();
}

function start({ repeat = false, bot } = {}) {
  if (ui) return;
  S = load(repeat, bot);
  if (S.step === 'save') S.step = S.saveFrom || 'orbi'; // resume before any write
  if (!stepOrder().includes(S.step)) S.step = 'welcome';
  if (S.step === 'welcome' && (NATIVE || repeat)) S.step = 'name';
  if (S.theme) applySettings({ theme: S.theme });
  const root = h('div', 'ob');
  root.setAttribute('role', 'dialog');
  root.setAttribute('aria-modal', 'true');
  root.setAttribute('aria-label', t('OrbitBot einrichten', 'Set up OrbitBot'));
  const intro = S.step === 'welcome';
  const app = document.querySelector('.app');
  ui = { root, previous: document.activeElement, wasInert: app?.inert, scene: intro && !lowMotion() ? 'middle' : 'ring', stage: new Stage(intro) };
  if (app) app.inert = true;
  root.tabIndex = -1;
  root.append(ui.stage.root);
  ui.back = h('button', 'round ob-back', svg('back', 16));
  ui.back.type = 'button';
  ui.back.setAttribute('aria-label', t('Zurück', 'Back'));
  ui.dots = h('div', 'ob-dots');
  ui.dots.setAttribute('role', 'progressbar');
  ui.dots.setAttribute('aria-label', t('Fortschritt', 'Progress'));
  ui.dots.setAttribute('aria-valuemin', '1');
  ui.cancel = h('button', 'btn quiet ob-cancel', t('Später fortsetzen', 'Continue later'));
  ui.cancel.onclick = cancel;
  // Setup reopens by itself at the next start (freshServer), and there is no other way back: say so here.
  if (!S.repeat) ui.cancel.title = t('Speichert deinen Stand. Die Einrichtung geht beim nächsten Öffnen weiter.', 'Keeps your progress. Setup continues the next time you open OrbitBot.');
  if (!S.repeat) ui.cancel.setAttribute('aria-description', ui.cancel.title);
  root.append(ui.back, ui.dots, ui.cancel);
  document.body.append(root);
  document.body.classList.add('ob-open'); // the window bar (orbitbot.css)
  root.focus({ preventScroll: true });
  addEventListener('keydown', keyLock, true);
  addEventListener('orbit:theme', keepTheme);
  save();
  render();
  if (!intro) ui.stage.static(); // already in place: no fly-in after the app's own window
  if (ui.scene === 'middle') {
    // Opening (point of light, morph through several shapes) for FIRST_SPLIT seconds, then the crowd splits.
    setTimeout(() => {
      if (ui?.root !== root) return;
      ui.scene = 'ring';
      if (S.step === 'welcome') { ui.stage.setKey('welcome'); if (ui.welcome) visible(ui.welcome); }
    }, Math.round(FIRST_SPLIT * 1000));
  }
}

function finish(botId) {
  document.documentElement.classList.add('ob-clear');
  const { root, previous, wasInert } = ui;
  ui.step.abort();
  ui.stage.destroy();
  ui = null;
  removeEventListener('keydown', keyLock, true);
  removeEventListener('orbit:theme', keepTheme);
  root?.remove();
  document.body.classList.remove('ob-open');
  const app = document.querySelector('.app');
  if (app) app.inert = wasInert;
  if (previous?.isConnected && previous !== document.body) previous.focus({ preventScroll: true });
  if (document.activeElement === document.body) (app?.querySelector('#openSearch') || app?.querySelector('textarea:not(:disabled)'))?.focus({ preventScroll: true });
  if (botId && app && !lowMotion()) {
    app.classList.add('o-overview-shifting');
    const end = event => {
      if (event.target !== app || event.animationName !== 'o-overview-shifting') return; // a child's own animation must not end this one
      app.classList.remove('o-overview-shifting'); app.removeEventListener('animationend', end);
    };
    app.addEventListener('animationend', end);
  }
  // A wide window shows the details beside the chat; a narrow one keeps the chat free.
  if (botId) selectChat('bot', botId).then(() => { if (!S.repeat && innerWidth >= 1400) nav.setPanel('overview'); }).catch(() => {});
}

/** The server creates its primary Orbi on first start. Setup counts as open while there is no
 *  Orbi, or only that primary and the user never wrote to it, unless finished in this browser. */
async function freshServer(state) {
  const bots = Array.isArray(state.bots) ? state.bots : [];
  const done = state.appSettings?.setupDone;
  if (typeof done === 'boolean') return done ? null : { bot: bots.find(bot => bot.primary) || bots[0] };
  // Servers before setupDone: open while the auto-created primary Orbi is untouched.
  try { if (localStorage.getItem(DONE_KEY) === '1') return null; } catch {}
  if (bots.length === 0) return { bot: null };
  if (bots.length !== 1 || !bots[0].primary) return null;
  const messages = await api(`bots/${encodeURIComponent(bots[0].id)}/messages?limit=200`, 'GET', undefined, true).catch(() => null);
  return Array.isArray(messages) && !messages.some(message => message.role === 'user') ? { bot: bots[0] } : null;
}

async function maybeStart(state) {
  const fresh = await freshServer(state).catch(() => null);
  if (fresh && !ui) start(fresh);
  // The setup covers the app on its own (and lifts the curtain when it ends): see onboarding.css.
  else if (!ui) document.documentElement.classList.add('ob-clear');
}

// ---------------------------------------------------------------- native notifications (Mac app only)

function initNotifications() {
  if (!NATIVE) return;
  // Read from the store every time: it follows a change on another device, also one made while the stream was down.
  const settings = () => store.get().appSettings?.notifications;
  // A message from well before this page was opened is here again because something on it changed (its steps, an
  // answered card), not because it is new. What came while the Mac slept is younger than the page. The margin covers
  // a Mac clock that differs from the server's, and an answer that was still being written when the page opened.
  const since = Date.now() - 10 * 60_000;
  const reported = new Set();
  const name = id => botById(id)?.name || 'OrbitBot';
  const plain = text => plainPreview(serverText(text));
  // Direct and group messages are numbered apart; a card that waits is noted apart from the words.
  const note = key => {
    reported.add(key);
    if (reported.size > 500) reported.delete(reported.values().next().value);
  };
  // A finished Auftrag and the Orbi's answer about it are one piece of news. While the owner of a direct chat still
  // works, the Auftrag notice waits for the end of its turn and is dropped when the Orbi said it in words.
  const spoke = new Set(), held = new Map(), busy = new Set();
  store.subscribe(state => queueMicrotask(() => { // after the listeners below saw the event that changed the state
    for (const bot of state.bots || []) {
      if (bot.working) { busy.add(bot.id); continue; }
      if (!busy.delete(bot.id)) continue;
      // The turn is over: what it said counts for this turn only.
      const notice = held.get(bot.id), said = spoke.delete(bot.id);
      held.delete(bot.id);
      if (notice && !said && settings()?.enabled && !(document.hasFocus() && !document.hidden)) native('notify', notice).catch(() => {});
    }
  }));
  onServerEvent(event => {
    const group = event.type === 'groupMessage', message = event.message;
    if ((!group && event.type !== 'message') || !message || message.at < since) return;
    if (message.msgKind === 'interim') return; // still at work; the answer it may become has the same number and is announced then
    // Not how a group shares out its work (as the sound does), and nothing the user wrote.
    if (group ? !message.sender || message.kind || ['route', 'member'].includes(message.msgKind) : message.role !== 'bot') return;
    const waits = !group && waitsForUser(message.card);
    const id = `${group ? 'group' : 'bot'}:${message.id}`, key = waits ? `ask:${id}` : id;
    if (reported.has(key) || reported.has(`ask:${id}`) && !waits) return;
    const body = waits ? plainPreview(cardNoticeBody(message.card)) : plain(message.text) || (message.attachments || []).map(file => file.name).join(', ');
    if (body && !group && !waits) spoke.add(message.botId); // said, whether it is announced or read right here
    // Read right here (window in front) or switched off: the same message sent again is no news later either.
    if (body) note(key);
    const prefs = settings();
    if (!body || !prefs?.enabled || (document.hasFocus() && !document.hidden) || !(group ? prefs.group : waits ? prefs.approval : prefs.direct)) return;
    const chat = group && groupById(message.groupId);
    const title = !group ? name(message.botId) : chat ? `${name(message.sender)} in ${chat.name}` : name(message.sender);
    native('notify', { title, body, chat: group ? `group:${message.groupId}` : `bot:${message.botId}` }).catch(() => {});
  });
  // A click on a notification: its chat, in front of settings and pages.
  window.addEventListener('orbit:open-chat', event => {
    const [, type, id] = String(event.detail?.chat || '').match(/^(bot|group):(.+)$/) || [];
    if (!type || document.querySelector('.ob, .modal.open, dialog[open]')) return; // setup or another dialog is in front
    window.dispatchEvent(new CustomEvent('orbit:close-settings'));
    selectChat(type, id);
  });
  // Missions: only live events with a status change count (a fetch or a replay carries none).
  const announced = new Set();
  onMissions((view, changed, eventId) => {
    if (document.hasFocus() && !document.hidden) return;
    const notification = noticeFor({ mission: view, changed, eventId }, settings(), announced, name);
    if (!notification) return;
    const [kind, owner] = String(view.chatKey || '').split(':');
    if (kind === 'bot' && botById(owner)?.working) held.set(owner, { ...notification, chat: view.chatKey });
    else native('notify', { ...notification, chat: view.chatKey }).catch(() => {});
  });
}

// ---------------------------------------------------------------- boot

window.addEventListener('orbit:open-setup', event => {
  event.preventDefault();
  const { appSettings, bots } = store.get();
  start({ repeat: appSettings?.setupDone !== false, bot: bots.find(bot => bot.primary) || bots[0] });
});
const stopp = store.subscribe(state => {
  if (!state.serverState || !('bots' in state.serverState)) return;
  stopp();
  maybeStart(state);
});
if (store.get().serverState?.bots) { stopp(); maybeStart(store.get()); }
initNotifications();
