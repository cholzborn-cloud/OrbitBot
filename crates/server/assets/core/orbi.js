export const O = window.OrbiCore;

const ES = 68 / 240, PS = 34 / 42, FOOT = 84;
// The forms are not drawn about their own middle (Freddy's ears, Citrus' leaf, Sunee's rays ...). Per form:
// [x, y] centre of the resting shape in the engine's 240-unit space and the scale that keeps the widest side
// inside 95 % of the box. draw() moves that centre to the middle of the box, so every form sits centred.
// Measured with getBBox on the resting geometry; tests/web/unit/orbi-centre.test.js re-measures it on pixels.
const CENTRE = {
  strobi: [0, 0, 1], freddy: [11.6, -11.3, 1], citrus: [1.2, 12.1, 1], nova: [0, 2.8, .99], rundi: [0, 0, 1],
  sunee: [16.4, 11.9, .85], kirby: [5.7, 3.3, .95], cloudee: [7.5, -.2, 1], cubee: [-4.3, -7.1, 1], onee: [1.1, 4.9, 1],
  rauti: [4.7, 7.5, 1], trixi: [1.4, 16.4, 1], tropi: [-.2, 14.3, 1], mopsi: [11.8, -10.4, 1], dosi: [1.4, -9, .88],
};
// The same point for the two poses that turn or slump the body, so that CENTRE (the idle look) is not off there:
// FRONT while the head looks straight ahead (working, waiting, done, following the pointer), picked so that the rest
// pose and the mean of each loop all stay close; SLEEP for the slumped sleeping pose.
const FRONT = {
  strobi: [-.3, .7], freddy: [-.7, -13], citrus: [0, 5.1], nova: [-.4, 1], rundi: [-.3, .7], sunee: [-.5, 3.5], kirby: [-.1, -1.2],
  cloudee: [-3.7, .2], cubee: [0, -1.2], onee: [0, 4.3], rauti: [-.3, 1.8], trixi: [1.8, 11], tropi: [1.2, 7], mopsi: [-.8, -10.6], dosi: [0, -1],
};
// Three tall forms reach further down once the head turns away from straight ahead: their middle moves with it.
const TURN = { citrus: 5.5, trixi: 8, tropi: 5.7 };
const SLEEP = {
  strobi: [7.5, 15.7], freddy: [23.5, 1.5], citrus: [7.7, 21.8], nova: [7.7, 16.3], rundi: [7.5, 15.7], sunee: [28.2, 19.7], kirby: [13.8, 16.4],
  cloudee: [14, 14.8], cubee: [2.5, 16], onee: [7.8, 18.6], rauti: [13, 16.9], trixi: [2.5, 28.6], tropi: [2.9, 23.6], mopsi: [25, 4.1], dosi: [9, 16.3],
};
// Half the width and height of each resting form as a share of its size: a group stack is centred by what is seen of it.
const HALF = {
  strobi: [.426, .426], freddy: [.382, .334], citrus: [.36, .468], nova: [.371, .473], rundi: [.428, .428], sunee: [.465, .475], kirby: [.426, .418],
  cloudee: [.377, .282], cubee: [.391, .4], onee: [.359, .328], rauti: [.392, .432], trixi: [.406, .457], tropi: [.316, .449], mopsi: [.405, .403], dosi: [.391, .466],
};
const figures = new Set();
let uid = 0;
const r2 = value => Math.round(value * 100) / 100;
// Figma "Orbi" components: white eyes in light mode, #0f121a in dark mode, on every palette colour.
// A very light custom colour keeps dark eyes so they stay visible.
const eyeOf = body => document.documentElement.dataset.theme === 'light' && O.luminance(body) < .75 ? '#fff' : '#0f121a';
// Figma draws every Orbi at rest looking up and to the left: eyes in the upper left of the face,
// slanted by the curve of the body. Fitted to the Figma eye boxes (Strobi 06.01/06.14, 13 more forms).
const REST_PITCH = 22, REST_YAW = -22, EYE_W = 1, EYE_H = 1.02, EYE_GAP = .96;
const colorOf = figure => figure.color || O.BASE_COLORS[figure.shape][document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'];
// Asked once: this runs for every figure in every frame, and WebKit keeps each new matchMedia() list and evaluates all of
// them again before every paint: 1800 new ones a second at rest, about half of what the page needed then.
const lessMotion = matchMedia('(prefers-reduced-motion: reduce)');
const reduced = () => document.documentElement.dataset.motion === 'reduce'
  || (document.documentElement.dataset.motion !== 'allow' && lessMotion.matches);


// ---- Working / waiting / done animations -------------------------------------------------------
// The bundled engine (orbicore.js) only knows normal, lebendig, blick and schlaeft. The three status
// animations are a port of the old Orbit app (orbi/behavior.ts stepRich + orbi/arbeit.ts): the same fixed
// working loop for every Orbi (same time = same movement), a slow sway while waiting for the person,
// and a small hop with ^^ eyes when a run is done. Waiting and done come to rest again (restUntil), so that an
// approval nobody answers does not keep the frame loop drawing for hours.
const RICH = new Set(['working', 'waiting', 'done']);
const REASON = { lx: 0, ly: 0, yaw: 0, tilt: 0, es: 1, sy: 1, y: 0, blink: 0, flipX: 0 };
const READ = { d: 1.5, lx: -.55, lx2: .6, ly: .55, es: 1.22, sy: .93, tilt: -3 };
const SEQUENCE = [
  { d: 1.0, ly: -.05, es: 1.1 }, { d: .8, lx: -.5, ly: -.4, tilt: 5 }, { d: .7, lx: .6, ly: -.15, yaw: 11, tilt: -4 },
  { d: 1.1, lx: -.6, ly: .05, yaw: -26, tilt: 5, es: 1.05 }, { d: .6, lx: -.9, ly: .3, yaw: -15 }, { d: .8, ly: -.6, es: 1.15 },
  { d: .7, lx: .9, ly: .1, yaw: 15 }, { d: .45, ly: .05, sy: .88, es: 1.05 }, { d: .9, ly: -.2, es: 1.1, flip: 360, hop: 7, sy: 1.03 },
  { d: .35, ly: .05, sy: .9 }, { d: .8, ly: -.05, es: 1.1 }, { d: .5, ly: -.5, y: -3.5, sy: 1.04, blink: .9 },
  { d: .8, lx: .8, ly: .05, yaw: 9, blink: .55 }, { d: .9, lx: -.9, yaw: -9, blink: .55 }, { d: .6, lx: .3, ly: -.5 },
  READ, READ, READ, { d: .9, lx: -.7, ly: -.7, tilt: 8 }, { d: 1.0, lx: .6, ly: .2, yaw: 30, tilt: -6 },
  { d: .7, lx: -.3, ly: -.3, yaw: 8 }, { d: .9, ly: -.05, es: 1.1 },
];
const BLINK = [2.9, 12.0, 15.8, 18.5], BLINK_DURATION = .17;
// Waiting sways three times, 20 s apart, then stands still (SWAY = one sway there and back, in seconds).
const SWAY = 3.4, SWAY_EVERY = 20, SWAY_ROUNDS = 3;
const JOY = 2; // seconds from `done` to standing still again
const HOP = 14; // height of the joyful hop, in the units of workTarget (about a fifth of the figure)
const WORK_DURATION = SEQUENCE.reduce((sum, step) => sum + step.d, 0);

function workTarget(now) {
  const t = ((now % WORK_DURATION) + WORK_DURATION) % WORK_DURATION;
  let from = 0;
  for (const step of SEQUENCE) {
    if (t < from + step.d) {
      const goal = { ...REASON, ...step }, u = (t - from) / step.d;
      if (step.flip) { goal.flipX = step.flip * u; goal.y = -(step.hop ?? 0) * 4 * u * (1 - u); }
      if (step.lx2 !== undefined) goal.lx = (step.lx ?? 0) + (step.lx2 - (step.lx ?? 0)) * u;
      const blink = BLINK.find(b => t >= b && t < b + BLINK_DURATION);
      if (blink !== undefined) goal.blink = Math.max(goal.blink, Math.sin(((t - blink) / BLINK_DURATION) * Math.PI));
      return goal;
    }
    from += step.d;
  }
  return REASON;
}

/** How far a pose is from standing still and straight (the sum of everything that moves it). */
const off = p => Math.abs(p.lx) + Math.abs(p.ly) + Math.abs(p.tilt) + Math.abs(p.x || 0) + Math.abs(p.y || 0) + Math.abs(p.happy || 0)
  + Math.abs((p.sx ?? 1) - 1) + Math.abs((p.sy ?? 1) - 1) + Math.abs((p.es || 1) - 1) + Math.abs(p.blink || 0);

/** Damped spring in small steps (OrbiBehavior.spring). */
function spring(s, target, dt, response, damping) {
  const omega = (2 * Math.PI) / response;
  for (let rest = dt; rest > 1e-9;) {
    const h = Math.min(rest, 1 / 240);
    s.vel += (omega * omega * (target - s.v) - 2 * damping * omega * s.vel) * h;
    s.v += s.vel * h;
    rest -= h;
  }
}

class Behavior extends O.Behavior {
  constructor(state) {
    super(state);
    this.st = { v: 0, vel: 0 };
    this.yaw = 0;
    this.restUntil = 0;
  }

  setState(state) { super.setState(state); this.restUntil = 0; this.hold = 0; }

  still() {
    return { es: 1, flipX: 0, flipY: 0, happy: 0, ...super.still() };
  }

  step(now, mouse) {
    const dt = this.started ? Math.min(.05, Math.max(.001, now - this.last)) : .016;
    if (!RICH.has(this.state)) {
      const p = super.step(now, mouse);
      // Leaving a status animation: its extras fade out instead of snapping.
      const settle = 1 - Math.exp(-8 * dt);
      p.es = (p.es ?? 1) + (1 - (p.es ?? 1)) * settle;
      p.happy = (p.happy ?? 0) * (1 - settle);
      p.x *= 1 - settle;
      p.flipX = 0;
      p.flipY = (p.flipY ?? 0) * (1 - settle);
      // The open chat rests like every other figure; a blink now and then comes from the idle life below.
      if (this.state === 'blick' && !mouse) { p.y = 0; p.blink = 0; }
      return p;
    }
    this.last = now;
    const p = this.pose;
    if (!this.started) {
      this.started = true;
      this.t0 = now;
      this.sx = { v: p.lx, vel: 0 };
      this.sy = { v: p.ly, vel: 0 };
      this.st = { v: p.tilt, vel: 0 };
    }
    const t = now - this.t0 - (this.hold || 0);
    let lx = 0, ly = 0, tilt = 0, es = 1, x = 0, y = 0, sx = 1, sy = 1, k = 10;
    let springy = true, resp = .15, damp = .75, yawTarget = 0, happyTarget = 0, blinkTarget = 0, flipTarget = 0;
    let restAt = 0; // set once the animation has nothing more to do until then
    if (this.state === 'working') {
      const z = workTarget(now);
      ({ lx, ly, tilt, es, y, sy } = z);
      yawTarget = z.yaw; flipTarget = z.flipX; blinkTarget = z.blink; sx = 1 + (1 - z.sy) * .6;
      resp = .24; damp = .8;
    } else if (this.state === 'waiting') {
      // Waiting for the person: a slow sway there and back, a few times, then it stands still and looks at them.
      const round = Math.floor(t / SWAY_EVERY), u = (t - round * SWAY_EVERY) / SWAY;
      const sway = round < SWAY_ROUNDS && u < 1 ? Math.sin(u * 2 * Math.PI) * Math.sin(u * Math.PI) : 0;
      x = sway * 5; tilt = sway * 2.5; lx = sway * .9; k = 8; springy = false;
      if (round >= SWAY_ROUNDS) restAt = Infinity; else if (u >= 1) restAt = this.t0 + (round + 1) * SWAY_EVERY;
    } else {
      // Done: a short crouch, one small hop with ^^ eyes and a soft landing, then it rests again.
      resp = .3; damp = .8;
      happyTarget = t > .12 && t < 1.45 ? 1 : 0;
      if (t < 0) {} // held back while its row is still on the way (holdJoy)
      else if (t < .12) { sy = .84; sx = 1.1; }
      else if (t < .54) { y = -HOP * Math.sin(((t - .12) / .42) * Math.PI); sy = 1.03; sx = .98; }
      else if (t < .66) { sy = .9; sx = 1.07; }
      ly = t >= 0 && t < 1.45 ? -.15 : 0;
      if (t > JOY) restAt = Infinity;
    }
    const ease = (v, target, rate) => v + (target - v) * (1 - Math.exp(-rate * dt));
    if (springy) {
      spring(this.sx, lx, dt, resp, damp); spring(this.sy, ly, dt, resp, damp); spring(this.st, tilt, dt, resp, damp);
      p.lx = this.sx.v; p.ly = this.sy.v; p.tilt = this.st.v;
    } else {
      p.lx = ease(p.lx, lx, k); p.ly = ease(p.ly, ly, k); p.tilt = ease(p.tilt, tilt, k);
      this.sx = { v: p.lx, vel: 0 }; this.sy = { v: p.ly, vel: 0 }; this.st = { v: p.tilt, vel: 0 };
    }
    p.es = ease(p.es ?? 1, es, k); p.x = ease(p.x, x, k);
    p.sx = ease(p.sx, sx, 30); p.sy = ease(p.sy, sy, 30);
    p.y = ease(p.y, y, this.state === 'working' ? 25 : this.state === 'done' ? 40 : k);
    this.yaw = ease(this.yaw, yawTarget, 8);
    p.flipX = flipTarget; p.flipY = this.yaw; p.pitch = 0; p.sleep = 0;
    p.happy = ease(p.happy ?? 0, happyTarget, 14);
    p.blink = ease(p.blink, blinkTarget, this.state === 'working' ? 40 : 60);
    // Rest only once the picture really is the rest picture: a hidden window skips frames, and the few steps after
    // it must not leave the figure leaning or with half closed eyes.
    this.restUntil = 0;
    if (restAt && off({ ...p, lx: p.lx - lx, ly: p.ly - ly, tilt: p.tilt - tilt }) < .02 && Math.abs(this.yaw) < .2) {
      Object.assign(p, { lx, ly, tilt, es, x: 0, y: 0, sx: 1, sy: 1, happy: 0, blink: 0, flipY: 0 });
      this.yaw = 0;
      this.restUntil = restAt;
    }
    this.settled = false;
    this.untilNext = .03;
    return p;
  }
}

// Pointer position for hover-driven following. A figure inside a `data-follow-host` element looks at the
// pointer while the pointer is over that host. This is decided here from the pointer position every frame
// and not from pointerenter/pointerleave: a figure is redrawn (its SVG replaced) on every frame, and an
// element removed under the pointer can swallow the "leave" so the figure kept following the cursor
// everywhere (WebKit/Mac app). Pointer position and "left the window" are the only state.
const pointer = { x: -1e9, y: -1e9 };
const pointerOut = () => { pointer.x = pointer.y = -1e9; };
window.addEventListener('pointermove', event => {
  if (event.pointerType === 'touch') pointerOut(); else { pointer.x = event.clientX; pointer.y = event.clientY; }
}, { passive: true });
window.addEventListener('pointerup', event => { if (event.pointerType === 'touch') pointerOut(); }, { passive: true });
window.addEventListener('blur', pointerOut);
document.documentElement.addEventListener('mouseleave', pointerOut);
const overHost = host => {
  if (pointer.x < -1e8 || !host.isConnected) return false;
  const rect = host.getBoundingClientRect();
  return pointer.x >= rect.left && pointer.x <= rect.right && pointer.y >= rect.top && pointer.y <= rect.bottom;
};

export const orb = (shape, size, extra = '') => `<span class="orbi" data-orbi="${shape}" data-size="${size}" ${extra}></span>`;

export function mountAll(root = document) {
  // A group stack's size comes as data-stack: an inline style attribute would break the page's CSP.
  root.querySelectorAll('.stack[data-stack]').forEach(stack => { stack.style.setProperty('--stack', `${stack.dataset.stack}px`); centreStack(stack); });
  root.querySelectorAll('.orbi[data-orbi]').forEach(mount);
}

/** The boxes of the members fill the stack evenly, the forms in them do not (a flat cloud below a tall one): move the
    whole stack so that the forms together stand in its middle. The places are those of .stack in orbitbot.css. */
function centreStack(stack) {
  const size = +stack.dataset.stack, members = [...stack.querySelectorAll(':scope > .orbi')];
  if (members.length < 2) return;
  const shift = [0, 1].map(axis => {
    let from = Infinity, to = -Infinity;
    members.slice(0, 3).forEach((member, i) => {
      const box = +member.dataset.size, end = size - box;
      const place = [[0, 0], [end, members.length === 2 ? end : size * .06], [size * .18, end]][i][axis];
      const middle = place + box / 2, half = (HALF[O.shapeOf(member.dataset.orbi)]?.[axis] ?? .45) * box;
      from = Math.min(from, middle - half); to = Math.max(to, middle + half);
    });
    return r2(size / 2 - (from + to) / 2);
  });
  stack.style.translate = `${shift[0]}px ${shift[1]}px`;
}

export function mount(element) {
  if (element._orbi) return element._orbi;
  const figure = {
    el: element,
    shape: O.shapeOf(element.dataset.orbi),
    color: element.dataset.color || null,
    size: +element.dataset.size || 44,
    state: element.dataset.state || 'normal',
    follow: 'follow' in element.dataset,
    host: element.closest('[data-follow-host]'),
    id: `oc${uid++}`,
    morph: null,
    clock: 0,
    pose: null,
    calm: RICH.has(element.dataset.state) ? 0 : 1,
  };
  figure.b = new Behavior(figure.state);
  element._orbi = figure;
  figures.add(figure);
  figure.pose = figure.b.still();
  draw(figure, figure.pose);
  return figure;
}

export function setState(figure, state) {
  if (figure.state === state) return;
  const smooth = RICH.has(state) || RICH.has(figure.state);
  figure.state = state;
  figure.act = null;
  figure.b.setState(state);
  // Into or out of a status animation the frame loop carries on from the current pose; otherwise redraw at once.
  if (!smooth || reduced() || !figure.el.isConnected) { figure.pose = figure.b.still(); draw(figure, figure.pose); }
}

// Eye geometry for one pose. `f` scales the head turn and gaze (1 = full), `es` the eye size.
function eyeGeometry(shape, fast, pose, calm, f, es, draw = O.renderGeometry) {
  const expression = O.neutralExpression(shape);
  // The Figma rest gaze (up and to the left) fades out while the Orbi follows the pointer,
  // otherwise both add up and it looks far over the pointer or behind itself.
  expression[0] += REST_PITCH * calm + (-pose.ly * 22 + Math.abs(pose.lx) * 16) * f - pose.pitch + (pose.flipX || 0);
  expression[1] += REST_YAW * calm + (pose.lx * 22 + (pose.flipY || 0)) * f;
  expression[3] *= EYE_W * es;
  expression[4] *= EYE_W * es;
  expression[5] *= EYE_H * es;
  expression[6] *= EYE_H * es;
  expression[7] *= EYE_GAP;
  return draw(shape, expression, 1 - .94 * pose.blink, pose.lx * 12 * f, pose.ly * 12 * f, fast);
}

// Large eyes and a strong head turn must not make the two eyes run into each other (old app: augenFrei, esGrenze).
const REST = { lx: 0, ly: 0, pitch: 0, blink: 0 };
const eyeSpan = geometry => geometry.leftVisible && geometry.rightVisible && geometry.leftBox && geometry.rightBox
  ? [geometry.rightBox.x0 - geometry.leftBox.x1, Math.max(geometry.leftBox.x1 - geometry.leftBox.x0, geometry.rightBox.x1 - geometry.rightBox.x0)] : null;
const restGaps = new Map(), esLimits = new Map();
function eyesFree(shape, geometry) {
  const span = eyeSpan(geometry);
  if (!span) return true;
  if (!restGaps.has(shape)) restGaps.set(shape, eyeSpan(eyeGeometry(shape, true, REST, 1, 1, 1))?.[0] ?? 0);
  return span[0] >= Math.min(.85 * restGaps.get(shape), .3 * span[1]) - .05;
}
function esLimit(shape) {
  if (!esLimits.has(shape)) {
    let low = 1, high = 1.5;
    if (eyesFree(shape, eyeGeometry(shape, true, REST, 1, 1, 1))) for (let i = 0; i < 10; i++) {
      const mid = (low + high) / 2;
      if (eyesFree(shape, eyeGeometry(shape, true, REST, 1, 1, mid))) low = mid; else high = mid;
    }
    esLimits.set(shape, low);
  }
  return esLimits.get(shape);
}

/** Closed smiling eye (an arch) in the box of the open eye, for the done animation. */
function happyEye(box, max) {
  const s = Math.min((box.x1 - box.x0) * 1.3, max), cx = (box.x0 + box.x1) / 2, cy = (box.y0 + box.y1) / 2;
  return svg`<path stroke-width="${r2(s * .4)}" d="${`M${r2(cx - s / 2)} ${r2(cy + s * .2)}Q${r2(cx)} ${r2(cy - s * .7)} ${r2(cx + s / 2)} ${r2(cy + s * .2)}`}"/>`;
}

/** How many pixels a point of the figure moves at most from the pose that is drawn to `pose` (too much rather than too
 *  little). REACH: pixels per unit of each part of a pose in a figure of 36 px, measured at the point furthest out. */
const UNSEEN = .05, REACH = { lx: 20, ly: 7.4, tilt: .55, x: .37, y: .37, sx: 32, sy: 32, es: 3.6, blink: 3.6, happy: 16, flipX: .27, flipY: .27, pitch: .27, sleep: 16, face: 16 };
function shift(figure, pose) {
  let sum = Math.abs(figure.calm - figure.drawnCalm) * 12;
  for (const part in REACH) sum += Math.abs((pose[part] ?? 0) - (figure.pose[part] ?? 0)) * REACH[part];
  return sum * figure.size / 36;
}

function draw(figure, pose, moving = false) {
  const body = colorOf(figure), calm = (figure.calm ?? 1) * (1 - (pose.face || 0)), fast = figure.size <= 100;
  const es = Math.min(pose.es ?? 1, RICH.has(figure.state) ? esLimit(figure.shape) : 1);
  // The gaze is tried out with the eyes alone; the body, most of the work, is drawn once for the one that fits.
  const free = f => eyesFree(figure.shape, eyeGeometry(figure.shape, fast, pose, calm, f, es, O.eyesGeometry));
  const gaze = RICH.has(figure.state) && !pose.flipX && pose.blink < .5 ? [1, .8, .6, .4, .2].find(free) ?? 0 : 1;
  // Many pictures of a working figure would show it in the same place: it holds a look, or a spring runs out by
  // hundredths of a pixel. The next one is drawn as soon as something is to be seen.
  if (moving && figure.state === 'working' && !figure.act && !figure.morph && gaze === figure.gaze && shift(figure, pose) < UNSEEN) return;
  Object.assign(figure, { pose, gaze, drawnCalm: figure.calm });
  const geometry = eyeGeometry(figure.shape, fast, pose, calm, gaze, es);
  const centre = CENTRE[figure.shape] || [0, 0, 1];
  const front = 1 - calm, sleep = pose.sleep || 0;
  const at = [0, 1].map(i => centre[i] * (1 - front - sleep) + (FRONT[figure.shape]?.[i] ?? centre[i]) * front + (SLEEP[figure.shape]?.[i] ?? centre[i]) * sleep);
  at[1] += (TURN[figure.shape] || 0) * front * Math.min(1, Math.abs(pose.lx) / .6);
  const transform = `translate(${r2(50 + pose.x * PS)} ${r2(FOOT + pose.y * PS)}) rotate(${r2(pose.tilt)}) scale(${r2(pose.sx)} ${r2(pose.sy)}) translate(-50 -${FOOT}) rotate(${r2(-pose.lx * 26)} 50 50)`;
  const inner = figure.morph
    ? morphHtml(figure)
    : svg`<g fill="${body}">${pathsHtml(geometry, 'back')}<path d="${geometry.head}"/><g clip-path="${`url(#${figure.id})`}" fill="${eyeOf(body)}">${eyesHtml(geometry, pose.happy ?? 0, eyeOf(body))}</g>${pathsHtml(geometry, 'front')}</g>`;
  const sleeping = figure.state !== 'schlaeft' ? [] : [[68, 24, 13, 0], [76, 12, 17, .45]].map(([x, y, size, offset]) => {
    const progress = ((figure.clock / O.SLEEP_PERIOD + offset) % 1 + 1) % 1;
    return svg`<text x="${x}" y="${r2(y + 6 - 10 * progress)}" font-size="${size}" font-weight="${600}" fill="${'#aab4c4'}" fill-opacity="${r2(.75 * Math.sin(Math.PI * progress))}">z</text>`;
  });
  // overflow: a hop, a sway or a stretch leaves the box for a moment; cut off at its edge it looks broken.
  paint(figure, svg`<svg width="${figure.size}" height="${figure.size}" viewBox="${'10 10 80 80'}" overflow="${'visible'}"><defs><clipPath id="${figure.id}"><path d="${figure.morph?.d || geometry.head}"/></clipPath></defs><g transform="${transform}"><g transform="${`translate(50 50) scale(${r2(ES * centre[2])}) translate(${r2(-at[0])} ${r2(-at[1])})`}">${inner}</g></g>${sleeping}</svg>`);
}

/** The markup of a picture in pieces: `marks` holds its text, with VALUE where the next one of `values` belongs.
 *  EVERY attribute value has to be a ${}, so that the values are those of the elements, one after the other. Pictures (or
 *  lists of them) put into a picture become part of it. */
const VALUE = null;
class Picture {
  marks = [];
  values = [];
  get html() { let next = 0; return this.marks.map(mark => mark === VALUE ? this.values[next++] : mark).join(''); }
}
function svg(strings, ...holes) {
  const out = new Picture(), { marks, values } = out;
  strings.forEach((string, i) => {
    marks.push(string);
    if (i === holes.length) return;
    const hole = holes[i];
    if (hole instanceof Picture || Array.isArray(hole)) for (const part of [hole].flat()) { marks.push(...part.marks); values.push(...part.values); }
    else { marks.push(VALUE); values.push(String(hole)); }
  });
  return out;
}

/** Shows a picture in the figure. As long as only values in it change (a path, a transform), they are set on the elements
 *  that stand there. A new SVG costs a processor core at 60 a second, and even at 6 a second WebKit keeps so much of the
 *  thrown away ones that the page grew by 50 MB a minute while six Orbis worked: see pathsHtml. */
function paint(figure, picture) {
  const { marks, values } = picture, before = figure.picture, root = figure.el.firstElementChild;
  figure.picture = picture;
  if (root && root === figure.svg && before.marks.length === marks.length && marks.every((mark, i) => mark === before.marks[i])) {
    // A figure that follows the pointer is drawn on every frame. While nothing moves no value changes and nothing is set.
    if (values.every((value, i) => value === before.values[i])) return;
    figure.attributes ??= [root, ...root.querySelectorAll('*')].flatMap(element => [...element.attributes]);
    if (figure.attributes.length === values.length) { // else somebody gave the picture an attribute of their own
      values.forEach((value, i) => { if (value !== before.values[i]) figure.attributes[i].value = value; });
      return;
    }
  }
  figure.el.innerHTML = picture.html;
  figure.svg = figure.el.firstElementChild;
  figure.attributes = null;
}

/** The parts of the body behind or before the head (ears, rays, a leaf). A turning head brings parts from one side to the
 *  other: both sides always have room for all of them, the rest stays empty, so that the picture is never built anew. */
function pathsHtml(geometry, side) {
  return Array.from({ length: geometry.back.length + geometry.front.length }, (_, i) => svg`<path d="${geometry[side][i] ?? ''}"/>`);
}

function eyesHtml(geometry, happy, ink) {
  const open = svg`<path d="${geometry.leftVisible ? geometry.left : ''}"/><path d="${geometry.rightVisible ? geometry.right : ''}"/>`;
  if (happy <= .02) return open;
  // ^^ eyes never wider than 62 % of the distance between the eye centres, or they overlap.
  const boxes = [geometry.leftVisible && geometry.leftBox, geometry.rightVisible && geometry.rightBox];
  const max = geometry.leftBox && geometry.rightBox ? .62 * Math.abs((geometry.rightBox.x0 + geometry.rightBox.x1) / 2 - (geometry.leftBox.x0 + geometry.leftBox.x1) / 2) : Infinity;
  return svg`<g opacity="${r2(1 - happy)}">${open}</g><g fill="${'none'}" stroke="${ink}" stroke-linecap="${'round'}" opacity="${r2(happy)}">${boxes.filter(Boolean).map(box => happyEye(box, max))}</g>`;
}

/** A shape morph; with `von`/`nach` (gestalt extras) it keeps the eyes and body parts, blended
 *  like the old app's FormSvg. */
function morphHtml(figure) {
  const { d, c, from, to, e = 0 } = figure.morph;
  if (!from || !to) return svg`<path d="${d}" fill="${c}"/>`;
  const parts = (paths, opacity) => paths.map(path => svg`<path d="${path}" opacity="${r2(opacity)}"/>`);
  return svg`<g fill="${c}">${parts(from.back, 1 - e)}${parts(to.back, e)}<path d="${d}"/><g clip-path="${`url(#${figure.id})`}" fill="${eyeOf(c)}">${parts(from.eyes, 1 - e)}${parts(to.eyes, e)}</g>${parts(from.front, 1 - e)}${parts(to.front, e)}</g>`;
}

// Idle life: every few seconds ONE resting figure in sight blinks or glances aside. Between two of these nothing
// is drawn.
const BLINK_TIME = .17, BLINK_GAP = .12, GLANCE_TIME = 1.3, YES_TIME = BLINK_TIME, DROP_TIME = 1.1, SQUASH_TIME = .12, life = { next: 0, open: 0 };
// `yes` and `drop` answer something the person just did: they also play while the figure works or the pointer is on it.
const ANSWERS = new Set(['yes', 'drop']);
const LENGTH = { blink: BLINK_TIME, double: 2 * BLINK_TIME + BLINK_GAP, glance: GLANCE_TIME, yes: YES_TIME, drop: DROP_TIME };
const resting = figure => (figure.state === 'normal' || figure.state === 'blick' || figure.b.restUntil === Infinity) && !figure.follow && !figure.morph;

/** Lets a resting figure blink or glance once, now or in `delay` seconds. Ends by itself; a new state or the
 *  pointer over it ends it at once; nothing happens with reduced motion. */
export function liven(figure, kind = 'glance', delay = 0) {
  if (!figure || reduced() || !ANSWERS.has(kind) && !resting(figure)) return;
  figure.act = { kind, delay, from: null, side: Math.random() < .5 ? -1 : 1 };
}

/** The joyful hop of a `done` figure starts `seconds` later: its row is still on the way up. */
export function holdJoy(figure, seconds) { if (figure?.state === 'done' && !figure.b.started) figure.b.hold = seconds; } // never once it has begun

function stopAct(figure) {
  if (!figure.act) return;
  figure.act = null;
  figure.b.restUntil = 0; // one more step draws the figure without it
}

function pickOne(now) {
  if (now < life.next) return;
  life.next = now + 4 + Math.random() * 5;
  if (!document.hasFocus()) return;
  const seen = [...figures].filter(figure => {
    if (!figure.el.isConnected || !resting(figure) || figure.act || figure.el.checkVisibility?.({ visibilityProperty: true }) === false) return false;
    const r = figure.el.getBoundingClientRect();
    return r.width && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth;
  });
  // The open Orbi (its row and the chat head) is the one the person is with: it blinks more often, now and then twice.
  const open = seen.filter(figure => figure.state === 'blick');
  if (open.length && Math.random() < .4) {
    const kind = ++life.open % 5 ? 'blink' : 'double';
    open.forEach(figure => liven(figure, kind));
    return;
  }
  const figure = seen[Math.floor(Math.random() * seen.length)];
  if (figure) liven(figure, Math.random() < .7 ? 'blink' : 'glance');
}

/** Lays the running blink or glance over a pose; drops it once it is over. */
function perform(figure, pose, now) {
  const act = figure.act;
  if (!act) return pose;
  act.from ??= now + act.delay;
  const t = now - act.from;
  if (t < 0) return pose;
  const length = LENGTH[act.kind];
  if (t >= length) { figure.act = null; return pose; }
  if (act.kind === 'drop') {
    // Set down: a short squash, and it looks at the person who put it there.
    if (t < SQUASH_TIME) { const down = Math.sin((t / SQUASH_TIME) * Math.PI); pose.sy = (pose.sy ?? 1) * (1 - .08 * down); pose.sx = (pose.sx ?? 1) * (1 + .05 * down); }
    const u = Math.min(1, t / .15, (length - t) / .3);
    pose.face = u * u * (3 - 2 * u);
    return pose;
  }
  const again = act.kind === 'double' ? t - BLINK_TIME - BLINK_GAP : -1;
  const shut = t < BLINK_TIME ? t : again >= 0 && again < BLINK_TIME ? again : -1;
  if (shut >= 0) pose.blink = Math.max(pose.blink || 0, Math.sin((shut / BLINK_TIME) * Math.PI));
  if (act.kind === 'glance') {
    // There, hold, back: a quarter of the time each way, eased at both ends.
    const u = t / length, away = Math.min(1, Math.min(u, 1 - u) / .25), way = away * away * (3 - 2 * away);
    pose.lx += act.side * .55 * way; pose.tilt += act.side * 3 * way;
  }
  return pose;
}

O.trackPointer();
O.subscribe(now => {
  // Two passes: first every rect is read and every pose computed, then all figures draw. Drawing
  // replaces the SVG, so a read after a draw would force a layout once per figure and frame.
  const draws = [];
  if (!reduced()) pickOne(now);
  for (const figure of figures) {
    if (!figure.el.isConnected) {
      figures.delete(figure);
      continue;
    }
    if (reduced()) {
      figure.act = null;
      const still = figure.b.still();
      if (figure.pose?.blink !== still.blink || figure.pose?.lx !== still.lx) draws.push([figure, still]);
      continue;
    }
    if (figure.host) figure.follow = overHost(figure.host);
    const calm = figure.calm ?? 1;
    if (figure.follow && !ANSWERS.has(figure.act?.kind)) stopAct(figure);
    const rested = figure.pose && off(figure.pose) < .005;
    // An idle figure is skipped only once the gaze is back in its rest look (after the pointer left or a status animation ended).
    if ((figure.state === 'normal' || figure.state === 'blick') && !figure.act && !figure.follow && !figure.morph && calm > .995 && rested) continue;
    // A status animation that has come to rest (or pauses until its next round) is not drawn either.
    if (!figure.act && !figure.morph && figure.b.restUntil > now && calm < .005) continue;
    const mouse = figure.follow ? O.mouseLook(figure.el.getBoundingClientRect()) : null;
    // Status animations own the whole pose; the Figma rest gaze is only for the idle look.
    figure.calm = calm + (((mouse || RICH.has(figure.state)) ? 0 : 1) - calm) * 0.12;
    figure.clock = now;
    draws.push([figure, perform(figure, { ...figure.b.step(now, mouse) }, now)]);
  }
  for (const [figure, pose] of draws) draw(figure, pose, true);
}, { maxFps: 60 });

window.addEventListener('orbit:theme', () => {
  figures.forEach(figure => draw(figure, figure.pose || figure.b.still()));
});
