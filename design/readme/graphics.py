# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools[woff]", "uharfbuzz"]
# ///
"""The README drawings: one SVG for light and one for dark, animated with CSS only.

    uv run design/readme/graphics.py

Output: docs/assets/readme/<name>-<light|dark>.svg. The Orbis are the app's own figures, the letters are Inter turned
into outlines, so the files need no font. Every animation has a still picture behind it: with reduced motion the
`animation` is off and the `transform` written on the element counts.
"""
import io
import math
import re
import subprocess
from pathlib import Path

import uharfbuzz as hb
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "docs/assets/readme"
W = 800

THEMES = {
    "light": dict(ink="#17171b", muted="#6a6a73", line="#cfcfd6", top="#f6f6f8", tile="#ffffff", left="#e6e6eb",
                  right="#d9d9e0", edge="#dfdfe5", eye="#ffffff", pink="#de3a8e", blue="#3378ec", amber="#d98a1f",
                  green="#2f9a55", red="#d0443f", bubble="#e6e6eb", glass="#7f8aa3", on="#ffffff", pane="#f5f5f7", me="#3a3a3f"),
    # The neutral greys of the app's dark chat columns (core/tokens.css).
    "dark": dict(ink="#f5f5f5", muted="#aaaaaa", line="#404040", top="#242424", tile="#1f1f1f", left="#1a1a1a",
                 right="#151515", edge="#323232", eye="#0f121a", pink="#e74897", blue="#4a8bf5", amber="#eaa23c",
                 green="#4cb673", red="#ef6a64", bubble="#303030", glass="#a8a8a8", on="#ffffff", pane="#121212", me="#3a3a3a"),
}

# ---------------------------------------------------------------- letters
_ttf = TTFont(ROOT / "crates/server/assets/fonts/InterVariable.woff2")
_ttf.flavor = None
_buffer = io.BytesIO()
_ttf.save(_buffer)
_face = hb.Face(_buffer.getvalue())


def shape(string, size, weight, spacing):
    font = hb.Font(_face)
    font.set_variations({"wght": weight, "opsz": max(14, min(32, size))})
    line = hb.Buffer()
    line.add_str(string)
    line.guess_segment_properties()
    hb.shape(font, line)
    k, x, glyphs = size / _face.upem, 0, []
    for info, pos in zip(line.glyph_infos, line.glyph_positions):
        glyphs.append((info.codepoint, x + pos.x_offset * k))
        x += pos.x_advance * k + spacing * size
    return font, glyphs, x - spacing * size, k


def text(x, y, string, size, fill, weight=400, anchor="start", spacing=-0.011):
    font, glyphs, width, k = shape(string, size, weight, spacing)
    x -= {"start": 0, "middle": width / 2, "end": width}[anchor]
    pen = SVGPathPen(None, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
    for glyph, dx in glyphs:
        font.draw_glyph_with_pen(glyph, TransformPen(pen, (k, 0, 0, -k, x + dx, y)))
    return f'<path fill="{fill}" d="{pen.getCommands()}"/>'


def measure(string, size, weight=400, spacing=-0.011):
    return shape(string, size, weight, spacing)[2]


# ---------------------------------------------------------------- Orbis
def outline(d):
    """The points of a path. The figures come as hundreds of tiny edges."""
    points, x, y = [], 0.0, 0.0
    for command, args in re.findall(r"([A-Za-z])([^A-Za-z]*)", d):
        n = [float(v) for v in re.findall(r"-?\d*\.?\d+(?:e-?\d+)?", args)]
        if command in "ML":
            points += list(zip(n[::2], n[1::2]))
        elif command == "H":
            points += [(v, y) for v in n]
        elif command == "V":
            points += [(x, v) for v in n]
        elif command == "C":
            for i in range(0, len(n), 6):
                a, b, c = (n[i], n[i + 1]), (n[i + 2], n[i + 3]), (n[i + 4], n[i + 5])
                for s in (0.25, 0.5, 0.75, 1):
                    q = 1 - s
                    points.append(tuple(q**3 * p + 3 * q * q * s * u + 3 * q * s * s * v + s**3 * w
                                        for p, u, v, w in zip((x, y), a, b, c)))
        elif command != "Z":
            raise ValueError(command)
        x, y = points[-1]
    return points


def curve(d, count):
    """The same outline as `count` even points with one smooth curve through them. A path that is one already stays."""
    if "C" in d and len(d) < 1200:
        return d
    p = outline(d)
    p = [a for i, a in enumerate(p) if i == 0 or math.dist(a, p[i - 1]) > 1e-6]
    if math.dist(p[0], p[-1]) > 1e-6:
        p.append(p[0])
    steps = [math.dist(a, b) for a, b in zip(p, p[1:])]
    total, q, i, done = sum(steps), [], 0, 0.0
    for k in range(count):
        goal = total * k / count
        while done + steps[i] < goal:
            done += steps[i]
            i += 1
        t = (goal - done) / steps[i]
        q.append((p[i][0] + (p[i + 1][0] - p[i][0]) * t, p[i][1] + (p[i + 1][1] - p[i][1]) * t))
    f = lambda a: f"{a[0]:.2f} {a[1]:.2f}"
    out = f"M{f(q[0])}"
    for k in range(count):
        a, b, c, e = q[k - 1], q[k], q[(k + 1) % count], q[(k + 2) % count]
        out += "C" + " ".join(f(v) for v in (((b[0] + (c[0] - a[0]) / 6), (b[1] + (c[1] - a[1]) / 6)),
                                             ((c[0] - (e[0] - b[0]) / 6), (c[1] - (e[1] - b[1]) / 6)), c))
    return out + "Z"


def figure(name, theme):
    """Body parts, colour, eyes and the box of one figure from the Mac app."""
    svg = (ROOT / f"apps/macos/ui/orbis/orbi-{name}-{theme}.svg").read_text()
    paths = re.findall(r'<path d="([^"]+)" fill="([^"]+)"', svg)
    colour = next(c for _, c in paths if c.lower() not in ("white", "#0f121a"))
    body = [d for d, c in paths if c == colour]
    eyes = [d for d, c in paths if c != colour][-2:]
    xy = [p for d in body for p in outline(d)]
    box = min(x for x, _ in xy), min(y for _, y in xy), max(x for x, _ in xy), max(y for _, y in xy)
    return [curve(d, 44) for d in body], colour, [curve(d, 18) for d in eyes], box


def orbi(name, theme, height, blink=0.0):
    """One Orbi, its feet on (0, 0)."""
    body, colour, eyes, (x0, y0, x1, y1) = figure(name, theme)
    k = height / (y1 - y0)
    return (f'<g transform="scale({k:.3f}) translate({-(x0 + x1) / 2:.2f} {-y1:.2f})">'
            f'<path fill="{colour}" d="{"".join(body)}"/>'
            f'<path class="eyes" style="animation-delay:{-blink:.1f}s" fill="{THEMES[theme]["eye"]}" d="{"".join(eyes)}"/></g>')


# ---------------------------------------------------------------- one file
BASE_CSS = """
.eyes{transform-box:fill-box;transform-origin:50% 50%;animation:blink 5.2s linear infinite}
@keyframes blink{0%,95%,100%{transform:scaleY(1)}97.5%{transform:scaleY(.08)}}
"""


def write(name, theme, height, title, css, parts, width=W, margin=0):
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{-margin} 0 {width + 2 * margin} {height}" width="{width + 2 * margin}" height="{height}" role="img">'
           f"<title>{title}</title><style>{BASE_CSS}{css}\n@media(prefers-reduced-motion:reduce){{*{{animation:none!important}}}}\n"
           f"</style>{''.join(parts)}</svg>\n")
    (OUT / f"{name}-{theme}.svg").write_text(svg)
    print(f"{name}-{theme}.svg  {len(svg) / 1024:.0f} KB")


# ---------------------------------------------------------------- 1. the name, and the team looking over the edge
def hero(theme):
    c = THEMES[theme]
    height, loop = 400, 15
    # figure, height, x of the middle, how much of it stands below the edge
    team = [("citrus", 128, 76, 26), ("dosi", 142, 182, 24), ("cubee", 118, 288, 14), ("strobi", 178, 402, 34),
            ("nova", 152, 522, 30), ("rundi", 116, 618, 16), ("cloudee", 98, 710, 12)]
    said = [(182, 228, "Tests are green."), (402, 200, "Good morning!"), (618, 232, "Your flight is on time."),
            (182, 228, "The site is online."), (618, 232, "Reply to Anna is ready.")]
    css = f"""
.rise{{animation:rise .9s cubic-bezier(.2,1.25,.35,1) backwards}}
.hop{{animation:hop {loop}s ease-in-out infinite;transform-origin:0 0}}
.say{{animation:say {loop}s cubic-bezier(.2,1.2,.3,1) infinite;transform-box:fill-box;transform-origin:50% 100%}}
@keyframes rise{{from{{transform:translateY(190px)}}}}
@keyframes hop{{0%,1.5%{{transform:translateY(0) scaleY(1)}}2.5%{{transform:translateY(0) scaleY(.95)}}4.5%{{transform:translateY(-16px) scaleY(1.03)}}6.5%{{transform:translateY(0) scaleY(.97)}}8%,100%{{transform:translateY(0) scaleY(1)}}}}
@keyframes say{{0%,3%{{opacity:0;transform:scale(.7)}}6%,24%{{opacity:1;transform:scale(1)}}27%,100%{{opacity:0;transform:scale(.95)}}}}
"""
    row, bubbles = "", ""
    speaks = {182: 0, 402: 1, 618: 2}
    for i, (name, size, x, below) in enumerate(team):
        hop = f' class="hop" style="animation-delay:{speaks[x] * loop / 5 - loop:.1f}s"' if x in speaks else ""
        row += (f'<g transform="translate({x} {height + below})"><g class="rise" style="animation-delay:{.12 * abs(i - 3):.2f}s">'
                f'<g{hop}>{orbi(name, theme, size, i * 1.7)}</g></g></g>')
    for i, (x, y, line) in enumerate(said):
        w = measure(line, 17, 500) + 34
        x = min(max(x, w / 2 + 20), W - w / 2 - 20)
        bubbles += (f'<g class="say" style="opacity:{int(i < 3)};animation-delay:{i * loop / 5 - loop:.1f}s">'
                    f'<rect x="{x - w / 2:.1f}" y="{y}" width="{w:.1f}" height="38" rx="19" fill="{c["tile"]}"/>'
                    f'{text(x, y + 25, line, 17, c["ink"], 500, "middle")}</g>')
    write("hero", theme, height, "OrbitBot. Your own team of AI assistants. Seven Orbis look over the edge and report what they did.", css, [
        f'<defs><clipPath id="pane"><rect width="{W}" height="{height}" rx="32"/></clipPath></defs><g clip-path="url(#pane)">',
        f'<rect width="{W}" height="{height}" fill="{c["pane"]}"/>',
        text(W / 2, 116, "OrbitBot", 92, c["ink"], 660, "middle", -0.04),
        text(W / 2, 158, "Your own team of AI assistants.", 25, c["muted"], 420, "middle", -0.012),
        row, bubbles, "</g>"])


# ---------------------------------------------------------------- 2. the layers
C, K = 0.866, 0.37


def plane(cx, y0, inner):
    """Lays a flat drawing on a plate: (0, 0) is the far corner, x runs to the right, y to the left."""
    return f'<g transform="matrix({C} {K} {-C} {K} {cx:.1f} {y0:.1f})">{inner}</g>'


def plate(cx, y0, s, r, h, c, top=None, edge=None):
    reach = s - 2 * r + r * math.sqrt(2)  # how far u - v gets at a round corner
    left, right, mid = cx - reach * C, cx + reach * C, y0 + s * K
    low = plane(cx, y0 + h, f'<rect width="{s}" height="{s}" rx="{r}" fill="url(#side)"/>')
    side = (f'<path fill="{c["left"]}" d="M{left:.1f} {mid:.1f}H{cx}V{mid + h:.1f}H{left:.1f}Z"/>'
            f'<path fill="{c["right"]}" d="M{cx} {mid:.1f}H{right:.1f}V{mid + h:.1f}H{cx}Z"/>')
    face = plane(cx, y0, f'<rect width="{s}" height="{s}" rx="{r}" fill="{top or c["top"]}" stroke="{edge or c["edge"]}" stroke-width="1.2"/>')
    return low + side + face


def chat_face(c):
    bar = lambda x, y, w, fill, o=1: f'<rect x="{x}" y="{y}" width="{w}" height="6" rx="3" fill="{fill}" opacity="{o}"/>'
    box = lambda x, y, w, h, fill: f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="12" fill="{fill}"/>'
    return (box(88, 20, 92, 30, c["pink"]) + bar(104, 32, 60, c["on"], .95)
            + box(20, 60, 122, 48, c["tile"]) + bar(36, 73, 90, c["muted"], .6) + bar(36, 88, 56, c["muted"], .6)
            + box(112, 118, 68, 28, c["pink"]) + bar(128, 129, 36, c["on"], .95)
            + f'<rect x="20" y="158" width="160" height="24" rx="12" fill="{c["tile"]}" stroke="{c["edge"]}"/>'
            + f'<circle cx="168" cy="170" r="7" fill="{c["pink"]}"/>')


def server_face(c):
    # The icons are turned by 45 degrees on the plate, so they look at the reader.
    tile = lambda x, y, inner: (f'<g transform="translate({x} {y})"><rect width="74" height="74" rx="18" fill="{c["tile"]}" stroke="{c["edge"]}"/>'
                                f'<g transform="translate(37 37) rotate(-45) scale(1.55 2.1) translate(-12 -12)" fill="none" stroke="{c["ink"]}" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{inner}</g></g>')
    return (tile(20, 20, '<path d="M5 5h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-7l-4 4v-4H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Z"/>')
            + tile(106, 20, '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5v4.5l3 2"/>')
            + tile(20, 106, '<path d="M12 3l7.5 3v5.5c0 4.5-3.2 7.5-7.5 9-4.3-1.5-7.5-4.5-7.5-9V6Z"/><path d="M8.8 12l2.3 2.3 4.2-4.6"/>')
            + tile(106, 106, '<rect x="5" y="10.5" width="14" height="9.5" rx="2.2"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>'))


def glass(cx, y0, s, h, c, back):
    """The see-through box around an Orbi: the far walls first, the near walls after it."""
    far, left, right, near = (cx, y0), (cx - s * C, y0 + s * K), (cx + s * C, y0 + s * K), (cx, y0 + 2 * s * K)
    wall = lambda p, q, o: f'<path d="M{p[0]:.1f} {p[1]:.1f}L{q[0]:.1f} {q[1]:.1f}V{q[1] - h:.1f}L{p[0]:.1f} {p[1] - h:.1f}Z" fill="{c["glass"]}" fill-opacity="{o}"/>'
    line = lambda d, o: f'<path d="{d}" fill="none" stroke="{c["glass"]}" stroke-opacity="{o}" stroke-width="1.2" stroke-linejoin="round"/>'
    rim = lambda *p: "M" + "L".join(f"{x:.1f} {y - h:.1f}" for x, y in p)
    if back:
        return wall(far, left, .13) + wall(far, right, .07) + line(rim(left, far, right), .5) + line(f"M{far[0]:.1f} {far[1]:.1f}v{-h}", .3)
    return (wall(left, near, .08) + wall(near, right, .14) + line(rim(left, near, right), .7)
            + line(f"M{left[0]:.1f} {left[1] - h:.1f}V{left[1]:.1f}L{near[0]:.1f} {near[1]:.1f}L{right[0]:.1f} {right[1]:.1f}V{right[1] - h:.1f}", .5))


def layers(theme):
    c = THEMES[theme]
    cx, s, y0, h, ground = 196, 200, 18, 10, 30
    at = [y0, y0 + 142, y0 + 142 + 172, y0 + 142 + 172 + 138]
    height = at[3] + 2 * s * K + ground + 14
    corner = s * C - 2
    mids = [y + s * K for y in at]
    drop = mids[2] - mids[0]
    css = f"""
.down{{animation:down 5s cubic-bezier(.45,0,.55,1) infinite}}.up{{animation:up 5s cubic-bezier(.45,0,.55,1) infinite}}
.hop{{animation:hop 5s ease-in-out infinite}}.led{{animation:led 1.6s ease-in-out infinite alternate}}
@keyframes hop{{0%,84%,100%{{transform:translateY(0) scaleY(1)}}87%{{transform:translateY(0) scaleY(.9)}}92%{{transform:translateY(-9px) scaleY(1.04)}}97%{{transform:translateY(0) scaleY(.95)}}}}
@keyframes led{{from{{opacity:.35}}to{{opacity:1}}}}
@keyframes down{{0%{{transform:translateY(0);opacity:0}}8%{{opacity:1}}42%,54%{{transform:translateY({mids[1] - mids[0]:.0f}px)}}92%{{opacity:1}}100%{{transform:translateY({drop:.0f}px);opacity:0}}}}
@keyframes up{{0%{{transform:translateY({drop:.0f}px);opacity:0}}8%{{opacity:1}}42%,54%{{transform:translateY({mids[1] - mids[0]:.0f}px)}}92%{{opacity:1}}100%{{transform:translateY(0);opacity:0}}}}
"""
    track = lambda x: f'<path d="M{x:.1f} {mids[0]:.1f}V{mids[2]:.1f}" stroke="{c["line"]}" stroke-width="1.8" stroke-dasharray=".1 6.5" stroke-linecap="round"/>'
    dot = lambda x, cls, fill, delay, still: (f'<g class="{cls}" style="transform:translateY({still:.0f}px);animation-delay:{delay}s">'
                                              f'<circle cx="{x:.1f}" cy="{mids[0]:.1f}" r="7" fill="{fill}"/></g>')
    cell, space, inset = 90, 20, 10
    boxes = ""
    for i, (name, u, v) in enumerate([("strobi", 0, 0), ("nova", 1, 0), ("dosi", 0, 1), ("citrus", 1, 1)]):  # far to near
        x, y = cx + (u - v) * (cell + space) * C, at[2] + (u + v) * (cell + space) * K
        pane = x, y + inset * K * 2, cell - 2 * inset, 54, c
        boxes += (plate(x, y, cell, 16, h, c) + glass(*pane, True)
                  + f'<g transform="translate({x:.1f} {y + cell * K + 13:.1f})"><g class="hop" style="animation-delay:{-1.25 * i:.2f}s">{orbi(name, theme, 46, i * 1.3)}</g></g>'
                  + glass(*pane, False))
    # The server: a thick plate with slots and lights on its near left side.
    side = "".join(f'<rect x="{56 + 13 * i}" y="0" width="6" height="12" rx="3" fill="{c["muted"]}" opacity=".45"/>' for i in range(7))
    side += "".join(f'<circle class="led" style="animation-delay:{-.7 * i}s" cx="{160 + 13 * i}" cy="6" r="3.2" fill="{c["green"]}"/>' for i in range(2))
    side = f'<g transform="matrix({C} {K} 0 1 {cx - s * C:.1f} {at[3] + s * K + 9:.1f})">{side}</g>'
    x = 440
    label = lambda y, title, *lines: (f'<path d="M{cx + corner + 16:.0f} {y:.1f}H{x - 18}" stroke="{c["line"]}" stroke-width="1.8" stroke-linecap="round"/>'
                                      + text(x, y + 8, title, 26, c["ink"], 620, spacing=-0.02)
                                      + "".join(text(x, y + 37 + 26 * i, line, 19.5, c["muted"]) for i, line in enumerate(lines)))
    key = lambda y, fill, line: f'<circle cx="{x + 7}" cy="{y - 6}" r="7" fill="{fill}"/>' + text(x + 24, y, line, 17.5, c["muted"])
    left, right = cx - corner, cx + corner
    write("layers", theme, round(height),
          "Four layers: you in the browser or Mac app, orbitbotd, the Orbis, each one locked in, and your own server below",
          css, [
              f'<defs><linearGradient id="side" x1="0" y1="1" x2="1" y2="0"><stop offset=".5" stop-color="{c["left"]}"/><stop offset=".5" stop-color="{c["right"]}"/></linearGradient></defs>',
              plate(cx, at[3], s, 30, ground, c), side, track(left), track(right), boxes,
              plate(cx, at[1], s, 30, h, c), plane(cx, at[1], server_face(c)),
              plate(cx, at[0], s, 30, h, c), plane(cx, at[0], chat_face(c)),
              dot(left, "down", c["pink"], 0, drop * .25), dot(right, "up", c["amber"], -2.5, drop * .25),
              label(mids[0], "You", "in the browser or the Mac app"),
              label(mids[1], "orbitbotd", "chats, routines, approvals, vault:", "one Rust program, one SQLite file"),
              label(mids[2], "Your Orbis", "each one locked in, with Claude", "Code, Codex, Cursor or Antigravity"),
              label(mids[3], "Your server", "Ubuntu, or simply your Mac"),
              key(height - 44, c["pink"], "your message"), key(height - 16, c["amber"], "a risky step asks you first")])


# ---------------------------------------------------------------- 3. what they do, as small chats
TILE, TALL, LOOP = 400, 330, 14
STEP_CSS = f"".join(
    f"@keyframes s{i}{{0%,{at}%{{opacity:0;transform:translateY(10px)}}{at + 3}%,95%{{opacity:1;transform:translateY(0)}}98%,100%{{opacity:0;transform:translateY(0)}}}}"
    f".s{i}{{animation:s{i} {LOOP}s cubic-bezier(.2,.9,.3,1) infinite}}\n" for i, at in ((1, 6), (2, 16), (3, 26), (4, 36)))
ICONS = {
    "clock": '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/>',
    "mail": '<rect x="3" y="5" width="18" height="14" rx="3"/><path d="M4 7.5l8 6 8-6"/>',
    "lock": '<rect x="5" y="10.5" width="14" height="9.5" rx="2.5"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>',
    "note": '<path d="M5 19l1-4L16 5l3 3L9 18Z"/>',
    "check": '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
    "trash": '<path d="M4 7h16M9 7V4.5h6V7M6.5 7l1 13h9l1-13M10.5 11v5M13.5 11v5"/>',
    "send": '<path d="M20 4L3.5 10.5l6.5 3 3 6.5Z"/><path d="M10 13.5L20 4"/>',
    "card": '<rect x="3" y="5.5" width="18" height="13" rx="3"/><path d="M3 10h18M7 15h3"/>',
}


def icon(name, x, y, size, colour, width=1.9):
    return (f'<g transform="translate({x:.1f} {y:.1f}) scale({size / 24:.3f})" fill="none" stroke="{colour}" stroke-width="{width}" '
            f'stroke-linecap="round" stroke-linejoin="round">{ICONS[name]}</g>')


def rect(x, y, w, h, r, fill, extra=""):
    return f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{r}" fill="{fill}"{extra}/>'


def spans(x, y, parts, size, fill, weight=400):
    """One line of several colours: (words, colour or None)."""
    out = ""
    for words, colour in parts:
        out += text(x, y, words, size, colour or fill, 560 if colour else weight)
        x += measure(words + " ", size, 560 if colour else weight)
    return out


class Chat:
    """Bubbles from top to bottom. `step` is when a row comes in; without it the row is always there."""
    def __init__(self, theme, y, accent):
        self.c, self.theme, self.y, self.accent, self.out = THEMES[theme], theme, y, accent, ""

    def row(self, inner, height, step, gap=10):
        self.out += f'<g class="s{step}">{inner}</g>' if step else inner
        self.y += height + gap

    def me(self, line, step=0):
        w = measure(line, 15.5) + 30
        self.row(rect(TILE - 22 - w, self.y, w, 36, 18, self.accent) + text(TILE - 22 - w + 15, self.y + 23.5, line, 15.5, self.c["on"]), 36, step)

    def orbi(self, look, *lines, step=0):
        """A line is a string or a list of (words, colour)."""
        lines = [[(line, None)] if isinstance(line, str) else line for line in lines]
        w = max(sum(measure(words + " ", 15.5, 560 if colour else 400) for words, colour in line) for line in lines) + 26
        h = 14 + 22 * len(lines)
        inner = f'<g transform="translate(35 {self.y + h - 4:.1f})">{orbi(look, self.theme, 25)}</g>' + rect(56, self.y, w, h, 18, self.c["tile"])
        for i, line in enumerate(lines):
            inner += spans(70, self.y + 23.5 + 22 * i, line, 15.5, self.c["ink"])
        self.row(inner, h, step)

    def event(self, name, line, step=0):
        w = measure(line, 14) + 44
        x = (TILE - w) / 2
        self.row(rect(x, self.y, w, 28, 14, "none", f' stroke="{self.c["line"]}" stroke-width="1.2"') + icon(name, x + 11, self.y + 6, 16, self.c["muted"], 2.2)
                 + text(x + 32, self.y + 19, line, 14, self.c["muted"]), 28, step)


def tile(name, theme, title, line, body, css="", start=0.5):
    c = THEMES[theme]
    # Every tile starts in the middle of its loop, with all rows in place.
    late = f"[class^=s]{{animation-delay:{-LOOP * start:.1f}s}}"
    write("tile-" + name, theme, TALL, title + ". " + line, STEP_CSS + late + css, [
        rect(0, 0, TILE, TALL, 28, c["pane"]), text(24, 42, title, 21, c["ink"], 640, spacing=-0.02),
        text(24, 66, line, 15.5, c["muted"]), body], TILE, 4)


def tile_team(theme):
    c, chat = THEMES[theme], Chat(theme, 88, THEMES[theme]["me"])
    kai, lio = figure("dosi", theme)[1], figure("citrus", theme)[1]
    chat.me("Launch the site on Friday.")
    chat.orbi("strobi", [("Kai", kai), ("builds it,", None), ("Lio", lio), ("checks the texts.", None)], step=1)
    chat.event("send", "Kai asked Lio", step=2)
    chat.orbi("citrus", "Two typos, both fixed.", step=3)
    chat.orbi("dosi", "Then it is ready to go online.", step=4)
    tile("team", theme, "They work as a team", "Groups of up to six hand work to each other.", chat.out, start=.62)


def tile_cards(theme):
    c, chat = THEMES[theme], Chat(theme, 88, figure("rundi", theme)[1])
    chat.me("Flights to Lisbon on Friday?")
    y = chat.y
    def flight(y, dep, arr, way, price, best):
        return ((rect(30, y, 340, 58, 16, c["pane"]) if best else "") + text(46, y + 26, dep, 17, c["ink"], 600) + text(268, y + 26, arr, 17, c["ink"], 600, "end")
                + f'<path d="M102 {y + 20}H212" stroke="{c["line"]}" stroke-width="2" stroke-linecap="round"/><circle cx="{157 if way != "direct" else 102}" cy="{y + 20}" r="4" fill="{c["muted"]}"/><circle cx="212" cy="{y + 20}" r="4" fill="{c["muted"]}"/>'
                + text(46, y + 46, "Munich", 13.5, c["muted"]) + text(157, y + 46, way, 13.5, c["muted"], 400, "middle") + text(268, y + 46, "Lisbon", 13.5, c["muted"], 400, "end")
                + text(354, y + 35, price, 18, c["ink"], 620, "end"))
    card = rect(22, y, 356, 134, 22, c["tile"]) + flight(y + 8, "12:50", "15:20", "direct", "€262", True) + flight(y + 68, "09:40", "13:05", "1 stop", "€231", False)
    chat.row(card, 134, 1)
    chat.orbi("rundi", "The direct one fits your day.", step=2)
    tile("cards", theme, "Answers you can use", "Flights, places, products, weather, calendars.", chat.out, start=.5)


def tile_routines(theme):
    chat = Chat(theme, 88, THEMES[theme]["me"])
    chat.event("clock", "Every day at 7:00")
    chat.orbi("strobi", "Good morning! Four events today,", "you are free from 6 pm.", step=1)
    chat.event("mail", "New mail from the landlord", step=2)
    chat.orbi("strobi", "The plumber comes on Tuesday at 9.", "I put it in your calendar.", step=3)
    tile("routines", theme, "They work while you sleep", "On a schedule, by webhook or on new mail.", chat.out, start=.56)


def tile_apps(theme):
    c = THEMES[theme]
    cx, cy = 200, 178
    apps = [("Gmail", 60, 136), ("Calendar", 330, 136), ("Notion", 72, 192), ("Slack", 332, 192), ("your MCP server", 200, 104)]
    css, body = "", ""
    for i, (name, x, y) in enumerate(apps):
        body += f'<path d="M{x} {y}L{cx} {cy}" stroke="{c["line"]}" stroke-width="1.8" stroke-dasharray=".1 6.5" stroke-linecap="round"/>'
        css += f"@keyframes d{i}{{0%{{transform:translate({x}px,{y}px);opacity:0}}20%{{opacity:1}}80%{{opacity:1}}100%{{transform:translate({cx}px,{cy}px);opacity:0}}}}.d{i}{{animation:d{i} 2.6s ease-in infinite;animation-delay:{-.55 * i:.2f}s}}"
        body += f'<g class="d{i}" style="transform:translate({(x + cx) / 2}px,{(y + cy) / 2}px)"><circle r="4.5" fill="{c["green"]}"/></g>'
    for name, x, y in apps:
        w = measure(name, 15, 520) + 28
        body += rect(x - w / 2, y - 16, w, 32, 16, c["tile"]) + text(x, y + 5, name, 15, c["ink"], 520, "middle")
    body += f'<g transform="translate({cx} {cy + 36})">{orbi("citrus", theme, 70)}</g>'
    chat = Chat(theme, 230, figure("citrus", theme)[1])
    chat.me("File Anna's invoice in Notion.")
    chat.orbi("citrus", "Found it in Gmail and filed it.", step=1)
    tile("apps", theme, "They use your apps", "Through Composio or your own MCP servers.", body + chat.out, css, .5)


def tile_memory(theme):
    c, chat = THEMES[theme], Chat(theme, 88, figure("nova", theme)[1])
    chat.me("I don't eat meat.")
    chat.event("note", "Noted: vegetarian", step=1)
    y = chat.y + 6
    chat.row(f'<path d="M24 {y}H132M268 {y}H376" stroke="{c["line"]}" stroke-width="1.2"/>' + text(200, y + 5, "three weeks later", 14, c["muted"], 400, "middle"), 14, 2, 14)
    chat.me("Where should we eat tonight?", step=3)
    chat.orbi("nova", "Taberna Azul. Small, cosy, and the", "vegetable tapas are great.", step=4)
    tile("memory", theme, "They remember you", "You can read everything they keep.", chat.out, start=.66)


def tile_vault(theme):
    c, chat = THEMES[theme], Chat(theme, 88, "")
    chat.orbi("cubee", "I need your login for the shop.")
    y = chat.y
    form = rect(56, y, 322, 118, 22, c["tile"])
    for i, value in enumerate(("alex@example.com", "")):
        form += rect(70, y + 14 + 46 * i, 206 if i else 294, 38, 13, c["pane"])
        form += text(84, y + 38, value, 15.5, c["ink"]) if value else "".join(f'<circle cx="{90 + 13 * k}" cy="{y + 79}" r="3.6" fill="{c["ink"]}"/>' for k in range(9))
    form += rect(286, y + 60, 78, 38, 19, c["blue"]) + text(325, y + 84.5, "Save", 15.5, c["on"], 560, "middle")
    chat.row(form, 118, 1)
    chat.event("lock", "Encrypted. The chat never sees it.", step=2)
    tile("vault", theme, "Passwords stay out of the chat", "They go into an encrypted vault.", chat.out, start=.5)


def tile_computer(theme):
    c = THEMES[theme]
    x, y, w, h = 22, 86, 356, 222
    css = """.live{animation:live 1.4s ease-in-out infinite alternate}@keyframes live{from{opacity:.35}to{opacity:1}}
.cursor{animation:cursor 9s cubic-bezier(.5,0,.2,1) infinite}
@keyframes cursor{0%,8%{transform:translate(120px,250px)}22%,38%{transform:translate(292px,214px)}41%{transform:translate(292px,214px) scale(.86)}44%{transform:translate(292px,214px)}62%,80%{transform:translate(150px,244px)}100%{transform:translate(120px,250px)}}
.pick{animation:pick 9s step-end infinite}@keyframes pick{0%{opacity:0}42%{opacity:1}96%{opacity:0}}
"""
    bar = lambda bx, by, bw, o=.35: rect(bx, by, bw, 8, 4, c["muted"], f' opacity="{o}"')
    body = (rect(x, y, w, h, 20, c["left"]) + rect(x + 18, y + 18, w - 36, h - 62, 12, c["tile"])
            + "".join(f'<circle cx="{x + 34 + 13 * i}" cy="{y + 34}" r="4" fill="{c["line"]}"/>' for i in range(3))
            + rect(x + 82, y + 26, 190, 16, 8, c["pane"])
            + rect(x + 34, y + 56, 82, 88, 10, c["pane"]) + rect(x + 128, y + 56, 82, 88, 10, c["pane"]) + rect(x + 222, y + 56, 82, 88, 10, c["pane"])
            + text(x + 92, y + 38.5, "cinema.example", 12, c["muted"])
            + "".join(text(x + 75 + 94 * i, y + 124, at, 15, c["ink"], 580, "middle") + bar(x + 58 + 94 * i, y + 131, 34, .22) for i, at in enumerate(("18:15", "20:30", "22:45")))
            + "".join(f'<circle cx="{x + 75 + 94 * i}" cy="{y + 86}" r="16" fill="{colour}" opacity=".85"/>' for i, colour in enumerate((c["amber"], c["green"], c["blue"])))
            + f'<g class="pick"><rect x="{x + 222}" y="{y + 56}" width="82" height="88" rx="10" fill="none" stroke="{c["blue"]}" stroke-width="2.5"/></g>'
            + f'<circle class="live" cx="{x + 28}" cy="{y + h - 22}" r="5" fill="{c["green"]}"/>' + text(x + 41, y + h - 17, "Live", 15, c["ink"], 520)
            + rect(x + w - 132, y + h - 37, 116, 30, 15, c["tile"]) + text(x + w - 74, y + h - 17, "Take control", 14.5, c["ink"], 540, "middle")
            + f'<g class="cursor" style="transform:translate(292px,214px)"><path d="M0 0l0 19 5-4.5 3.5 7.5 3.5-1.6-3.5-7.3 6.7-.6Z" fill="{c["ink"]}" stroke="{c["tile"]}" stroke-width="1.5" stroke-linejoin="round"/>'
            + rect(14, 20, 50, 23, 11.5, figure("nova", theme)[1]) + text(39, 36, "Nova", 13, c["on"], 580, "middle") + "</g>")
    tile("computer", theme, "Each has its own computer", "Watch it live, or take over for a moment.", body, css)


def tile_mac(theme):
    c, chat = THEMES[theme], Chat(theme, 88, figure("dosi", theme)[1])
    y = chat.y
    css = f""".knob{{animation:knob {LOOP}s cubic-bezier(.3,0,.2,1) infinite}}.off{{animation:off {LOOP}s linear infinite}}
@keyframes knob{{0%,3%{{transform:translateX(-20px)}}6%,97%{{transform:translateX(0)}}100%{{transform:translateX(-20px)}}}}
@keyframes off{{0%,3%{{opacity:1}}6%,97%{{opacity:0}}100%{{opacity:1}}}}
.knob,.off{{animation-delay:{-LOOP * .5}s}}"""
    chat.row(rect(22, y, 356, 52, 20, c["tile"]) + text(40, y + 32, "Control Mac and apps", 16, c["ink"], 520)
             + rect(312, y + 12, 48, 28, 14, c["green"]) + f'<g class="off" style="opacity:0">{rect(312, y + 12, 48, 28, 14, c["line"])}</g>'
             + f'<circle class="knob" cx="346" cy="{y + 26}" r="11" fill="{c["on"]}"/>', 52, 0)
    chat.me("Put milk on my shopping list.", step=1)
    y = chat.y
    log = rect(22, y, 356, 100, 20, c["tile"])
    chat.row(log, 100, 2, 0)
    for i, (at, line) in enumerate((("10:02", "Run a command"), ("10:02", "Use an app"), ("10:03", "Use the screen"))):
        chat.out += f'<g class="s{2 + min(i, 2)}">' + text(40, y + 30 + 27 * i, at, 14.5, c["muted"]) + text(94, y + 30 + 27 * i, line, 15.5, c["ink"]) + "</g>"
    tile("mac", theme, "They can use your Mac", "While the app is open. You can pause it.", chat.out, css)


# ---------------------------------------------------------------- 4. the auto review
def review(theme):
    c = THEMES[theme]
    height, loop = 452, 12
    rows = [150, 262, 382]
    gate, gate_w = 318, 168
    css = f"""
.look{{animation:look 3s ease-in-out infinite alternate}}@keyframes look{{from{{transform:translate(-7px,2px)}}to{{transform:translate(9px,-5px)}}}}
"""
    # When a dot leaves, reaches the reviewer, leaves it, and arrives, in percent of the loop.
    plans = [(3, 11, 20, 28, c["green"]), (30, 38, 47, 55, c["amber"]), (58, 0, 0, 74, c["amber"])]
    a, b = 268, 540
    dots = ""
    for i, (y, (t0, t1, t2, t3, colour)) in enumerate(zip(rows, plans)):
        if t1:
            path = (f"0%,{t0}%{{transform:translateX({a}px);opacity:0}}{t0 + 1}%{{opacity:1}}{t1}%{{transform:translateX({gate + 4}px);opacity:1}}{t1 + .1:.1f}%,{t2}%{{transform:translateX({gate + gate_w - 4}px);opacity:0}}"
                    f"{t2 + .1:.1f}%{{opacity:1}}{t3}%{{transform:translateX({b}px);opacity:1}}{t3 + 1}%,100%{{transform:translateX({b}px);opacity:0}}")
        else:
            path = f"0%,{t0}%{{transform:translateX({a}px);opacity:0}}{t0 + 1}%{{opacity:1}}{t3}%{{transform:translateX({b}px);opacity:1}}{t3 + 1}%,100%{{transform:translateX({b}px);opacity:0}}"
        css += (f"@keyframes w{i}{{{path}}}.w{i}{{animation:w{i} {loop}s linear infinite}}"
                f"@keyframes e{i}{{0%,{t3}%{{opacity:0;transform:scale(.92)}}{t3 + 3}%,96%{{opacity:1;transform:scale(1)}}99%,100%{{opacity:0;transform:scale(1)}}}}"
                f".e{i}{{animation:e{i} {loop}s cubic-bezier(.2,1.2,.3,1) infinite;transform-box:fill-box;transform-origin:0 50%}}\n")
        dots += f'<g class="w{i}" style="opacity:0"><circle cx="0" cy="{y}" r="7" fill="{colour}"/></g>'
    css += "[class^=w],[class^=e]{animation-delay:-9.3s}.eyes{animation-delay:0s}"

    lane = lambda y, x1, x2, colour: f'<path d="M{x1} {y}H{x2}" stroke="{colour}" stroke-width="2" stroke-dasharray=".1 7" stroke-linecap="round"/>'
    def step(y, name, colour, title, line):
        return (rect(22, y - 32, 244, 64, 20, c["tile"]) + rect(34, y - 20, 40, 40, 13, c["pane"]) + icon(name, 44, y - 10, 20, colour)
                + text(86, y - 4, title, 16.5, c["ink"], 560) + text(86, y + 17, line, 14.5, c["muted"]))
    def ask(i, y, title, no="Deny", yes="Allow"):
        return (f'<g class="e{i}">' + rect(552, y - 45, 226, 90, 20, c["tile"]) + text(568, y - 17, title, 16.5, c["ink"], 560)
                + rect(568, y - 3, 84, 34, 17, c["bubble"] if theme == "light" else c["me"]) + text(610, y + 19.5, no, 15, c["ink"], 520, "middle")
                + rect(660, y - 3, 102, 34, 17, c["blue"]) + text(711, y + 19.5, yes, 15, c["on"], 560, "middle") + "</g>")
    ask_line = "Clean up my inbox and get us two cinema tickets."
    w = measure(ask_line, 17) + 36
    mid = gate + gate_w / 2
    glass_x, glass_y = mid + 6, 158
    write("review", theme, height, "The auto review. An Orbi wants to delete newsletters: that is what you asked for, so it goes on. A mail told it to send your "
          "invoices to a stranger: the second AI holds that back and you get a card. Paying never goes through the review, it always asks you.", css, [
        rect(0, 0, W, height, 32, c["pane"]),
        rect(22, 24, w, 40, 20, figure("citrus", theme)[1]) + text(40, 50, ask_line, 17, c["on"]),
        lane(rows[0], a, 546, c["line"]), lane(rows[1], a, 546, c["line"]), lane(rows[2], a, 546, c["amber"]),
        step(rows[0], "trash", c["green"], "Delete newsletters", "you asked for it"),
        step(rows[1], "send", c["red"], "Send your invoices", "a mail told it to"),
        step(rows[2], "card", c["amber"], "Pay €27.80", "money"),
        rect(gate, 92, gate_w, 224, 28, c["tile"], f' stroke="{c["edge"]}" stroke-width="1.5"'),
        f'<g transform="translate({mid} 208)">{orbi("rundi", theme, 88)}</g>',
        f'<g class="look"><circle cx="{glass_x}" cy="{glass_y}" r="25" fill="{c["on"]}" fill-opacity=".22" stroke="{c["ink"]}" stroke-width="5"/>'
        f'<path d="M{glass_x + 18} {glass_y + 18}l20 20" stroke="{c["ink"]}" stroke-width="8" stroke-linecap="round"/></g>',
        text(mid, 246, "Auto review", 19, c["ink"], 640, "middle", -0.02), text(mid, 270, "A second AI asks:", 14.5, c["muted"], 400, "middle"),
        text(mid, 290, "did you want this?", 14.5, c["muted"], 400, "middle"),
        text(mid, rows[2] - 14, "always asks you", 14.5, c["muted"], 400, "middle"),
        dots,
        f'<g class="e0">{rect(552, rows[0] - 20, 40, 40, 20, c["green"])}{icon("check", 561, rows[0] - 11, 22, c["on"], 2.8)}{text(606, rows[0] + 6, "Goes on, no card", 16.5, c["ink"], 560)}</g>',
        ask(1, rows[1], "Send 12 invoices?"), ask(2, rows[2], "2 cinema tickets", "Cancel", "Pay €27.80")])


# ---------------------------------------------------------------- 5. the three modes
def modes(theme):
    c = THEMES[theme]
    height, w, gap = 218, 256, 16
    out = []
    for i, (name, line, asks) in enumerate((("Ask", "asks before every risky step", 10), ("Auto", "the auto review decides", 1), ("Allow everything", "asks only about money", 0))):
        x = i * (w + gap)
        out.append(rect(x, 0, w, height, 28, c["pane"]) + text(x + 24, 42, name, 21, c["ink"], 640, spacing=-0.02) + text(x + 24, 66, line, 15.5, c["muted"]))
        if i == 1:
            m = measure(name, 21, 640, -0.02)
            out.append(rect(x + 34 + m, 25, 64, 24, 12, c["bubble"]) + text(x + 66 + m, 42, "default", 13.5, c["ink"], 520, "middle"))
        for k in range(10):
            cx, cy = x + 38 + 40 * (k % 5), 104 + 34 * (k // 5)
            asked = k >= 10 - asks
            out.append(f'<circle cx="{cx}" cy="{cy}" r="11" fill="{c["amber"] if asked else c["green"]}"/>'
                       + (text(cx, cy + 5.5, "?", 15, c["on"], 700, "middle") if asked else icon("check", cx - 7, cy - 7, 14, c["on"], 3.4)))
        out.append(f'<circle cx="{x + 38}" cy="184" r="11" fill="{c["amber"]}"/>' + text(x + 38, 189.5, "€", 14, c["on"], 700, "middle") + text(x + 58, 189, "money always asks", 15, c["muted"]))
    write("modes", theme, height, "Three modes, shown with ten risky steps. Ask: every step asks. Auto, the default: about one in ten asks. "
          "Allow everything: none asks. Money asks in every mode.", "", out)


def button(theme):
    c = THEMES[theme]
    write("download", theme, 48, "Download for Mac", "", [
        rect(0, 0, 224, 48, 24, c["blue"]), f'<path d="M34 15v13M28.5 23l5.5 5.5 5.5-5.5M26 33.5h16" fill="none" stroke="{c["on"]}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>',
        text(54, 30, "Download for Mac", 17, c["on"], 560)], 224)


# ---------------------------------------------------------------- 6. the code, by size
def lines_of(*patterns, skip=r"min\.js$|orbicore|core/(brand|icons)"):
    files = subprocess.run(["git", "ls-files", *patterns], cwd=ROOT, capture_output=True, text=True, check=True).stdout.split("\n")
    return sum((ROOT / f).read_text(errors="ignore").count("\n") for f in files if re.search(r"\.(rs|js|css|html|sh|md)$", f) and not re.search(skip, f))


def code(theme):
    c = THEMES[theme]
    parts = [("Server", "strobi", lines_of("crates/server/src")), ("Interface", "nova", lines_of("crates/server/assets")),
             ("Rules", "citrus", lines_of("crates/approvals")), ("Mac app", "dosi", lines_of("apps/macos")),
             ("Prompts", "rundi", lines_of("share/prompts"))]
    ground, height, biggest, columns = 214, 288, 186, [130, 330, 474, 604, 726]
    out = [f'<path d="M20 {ground}H{W - 20}" stroke="{c["line"]}" stroke-width="2" stroke-linecap="round"/>']
    for i, ((name, look, lines), x) in enumerate(zip(parts, columns)):
        size = biggest * math.sqrt(lines / parts[0][2])
        out.append(f'<g transform="translate({x} {ground - 1})">{orbi(look, theme, size, i * 1.1)}</g>')
        amount = f"{lines / 1000:.0f}k lines" if lines >= 1500 else f"{round(lines, -2)} lines"
        out.append(text(x, ground + 36, name, 20, c["ink"], 620, "middle") + text(x, ground + 60, amount, 16.5, c["muted"], 400, "middle"))
    write("code", theme, height, "The parts of the code, each Orbi as large as its lines: " + ", ".join(n for n, _, _ in parts), "", out)


OUT.mkdir(parents=True, exist_ok=True)
for theme in THEMES:
    for draw in (hero, tile_team, tile_cards, tile_routines, tile_apps, tile_memory, tile_vault, tile_computer, tile_mac,
                 review, modes, button, layers, code):
        draw(theme)
