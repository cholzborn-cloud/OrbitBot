#!/usr/bin/env python3
"""Writes update.json, the file the Mac app reads to find a newer version (ADR 42).

Usage: update-json.py <OrbitBot-x.y.z-arm64.dmg> [<OrbitBot-x.y.z-x86_64.dmg>] > update.json

Version, date and what is new come from crates/server/assets/core/whats-new.js. Attach the file to every
release, next to the DMGs it names, and sign the DMG's app before: size and checksum are taken here.
"""
import hashlib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
# The name of the Mac's processor in the file name and in the app (std::env::consts::ARCH).
PROCESSORS = {"arm64": "aarch64", "x86_64": "x86_64"}
STRING = r"'((?:[^'\\]|\\.)*)'"


def release():
    source = (ROOT / "crates/server/assets/core/whats-new.js").read_text(encoding="utf-8")
    head = re.search(r"version: '(\d+\.\d+\.\d+)', date: '(\d{4}-\d\d-\d\d)'", source)
    block = re.search(r"\n  notes: \[\n(.*?)\n  \],\n", source, re.S)
    if not head or not block:
        sys.exit("whats-new.js: no version, date or notes found")
    notes = {"de": [], "en": []}
    lines = [line for line in block[1].splitlines() if line.strip()]
    for line in lines:
        pair = rf"t\({STRING}, {STRING}\)"
        # The third element is the sign of the web app; the Mac app reads pairs only.
        found = re.fullmatch(rf"\s*\[{pair}, {pair}(?:, '[A-Za-z-]+')?\],", line)
        if not found:
            sys.exit(f"whats-new.js: cannot read this note:\n{line}")
        title_de, title_en, text_de, text_en = (re.sub(r"\\(.)", r"\1", part) for part in found.groups())
        notes["de"].append([title_de, text_de])
        notes["en"].append([title_en, text_en])
    return head[1], head[2], notes


def main(paths):
    version, date, notes = release()
    files = {}
    for path in map(pathlib.Path, paths):
        found = re.fullmatch(r"OrbitBot-(\d+\.\d+\.\d+)-(arm64|x86_64)\.dmg", path.name)
        if not found or found[1] != version:
            sys.exit(f"{path.name} is not a DMG of version {version}")
        digest = hashlib.sha256()
        with path.open("rb") as dmg:
            while part := dmg.read(1 << 20):
                digest.update(part)
        files[PROCESSORS[found[2]]] = {"name": path.name, "sha256": digest.hexdigest(), "size": path.stat().st_size}
    if not files:
        sys.exit(__doc__)
    json.dump({"version": version, "date": date, "notes": notes, "files": files}, sys.stdout, ensure_ascii=False, indent=2)
    print()


main(sys.argv[1:])
