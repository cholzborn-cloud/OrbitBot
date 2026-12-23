#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES: the licence texts of everything the programs contain that is not ours.

Usage: third-party-notices.py                  write THIRD-PARTY-NOTICES
       third-party-notices.py --check          only say whether it is up to date (exit 1 if not)
       third-party-notices.py --cua <folder>   write apps/macos/licenses/cua-driver-THIRD-PARTY.txt from
                                               a checkout of trycua/cua at the tag of the bundled version

The programs are the Mac app and the servers it carries (orbitbotd and botctl): two for Linux and one
that runs straight on the Mac.
Build and development dependencies and procedural macros are not part of a program.
A package without a licence text stops the script: add the text to share/release/licenses and to SUPPLIED.
Only the Python standard library and `cargo metadata` are used.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TEXTS = ROOT / "share/release/licenses"
ASSETS = ROOT / "crates/server/assets"
OUTPUT = ROOT / "THIRD-PARTY-NOTICES"
CUA_OUTPUT = ROOT / "apps/macos/licenses/cua-driver-THIRD-PARTY.txt"
MAC = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
# (manifest, packages that are built from it, targets)
PROGRAMS = [
    ("apps/macos/Cargo.toml", None, MAC),
    ("Cargo.toml", ["orbitbot-server"],
     ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl", "aarch64-apple-darwin"]),
]
# Parts that are not Rust packages: (name, where it is, files with the licence).
PARTS = [
    ("Avatar Lab engine (@bible-strong/avatar-core), https://github.com/smontlouis/bible-strong-avatar-lab",
     "bundled in orbicore.js, which draws the Orbis", [TEXTS / "avatar-core-MIT.txt"]),
    ("Inter", "InterVariable.woff2", [ASSETS / "fonts/INTER-OFL-1.1.txt"]),
    ("Gravity UI Icons", "icons of the web UI and the Mac app", [ASSETS / "GRAVITY-UI-LICENSE.txt"]),
    ("noVNC 1.6.0, https://github.com/novnc/noVNC/tree/v1.6.0", "novnc.min.js",
     [ASSETS / "NOVNC-LICENSE.txt", ASSETS / "NOVNC-MPL-2.0.txt"]),
    ("pako", "part of novnc.min.js", [TEXTS / "pako-MIT.txt"]),
    ("DES by Dave Zimmerman and Jef Poskanzer", "part of novnc.min.js", [TEXTS / "novnc-des-js.txt"]),
    ("musl", "C library in the Linux servers", [TEXTS / "musl-COPYRIGHT.txt"]),
]
# Packages whose archive on crates.io has no licence text; the text comes from their repository.
MPL = ASSETS / "NOVNC-MPL-2.0.txt"
SUPPLIED = [
    (re.compile(r"(objc2(-.+)?|objc-sys|block2|dispatch2)$"), TEXTS / "objc2-MIT.txt"),
    (re.compile(r"alloc-stdlib$"), TEXTS / "alloc-stdlib-BSD-3-Clause.txt"),
    (re.compile(r"(selectors|uniffi(_.+)?)$"), MPL),
    (re.compile(r"include_dir$"), TEXTS / "include_dir-MIT.txt"),
    (re.compile(r"jsonschema-regex$"), TEXTS / "jsonschema-MIT.txt"),
    (re.compile(r"rquickjs-(core|sys)$"), TEXTS / "rquickjs-MIT.txt"),
    (re.compile(r"(uuid-simd|vsimd)$"), TEXTS / "nugine-simd-MIT.txt"),
]
NAMES = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
CODE = {".rs", ".c", ".h", ".py", ".js"}
RULE = "=" * 78


def text_of(path):
    lines = path.read_text(encoding="utf-8", errors="replace").strip().splitlines()
    return "\n".join(line.rstrip() for line in lines)


def metadata(manifest, target):
    command = ["cargo", "metadata", "--format-version", "1", "--locked",
               "--manifest-path", str(manifest), "--filter-platform", target]
    return json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout)


def linked(data, roots):
    """The packages from a registry or git that the root packages link, direct or indirect."""
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    members = set(data["workspace_members"])
    if roots is None:
        todo = list(members)
    else:
        todo = [i for i in members if packages[i]["name"] in roots]
        if len(todo) != len(roots):
            sys.exit(f"third-party-notices: {roots} not found in the workspace")
    seen = set()
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        if any("proc-macro" in target["kind"] for target in packages[current]["targets"]):
            continue  # runs in the compiler, is not part of the program
        seen.add(current)
        todo.extend(dep["pkg"] for dep in nodes[current]["deps"]
                    if any(kind["kind"] is None for kind in dep["dep_kinds"]))
    return [packages[i] for i in seen if packages[i]["source"] is not None]


def licence_files(package):
    """The licence texts in the package, also those of code it copied in; else the one we supply."""
    folder = Path(package["manifest_path"]).parent
    files = {path for path in folder.rglob("*")
             if path.is_file() and NAMES.match(path.name) and path.suffix not in CODE}
    files.update(path for path in folder.glob("LICENSES/*") if path.is_file())
    if package.get("license_file"):
        named = folder / package["license_file"]
        if named.is_file():
            files.add(named)
    if not any(path.parent == folder or path.parent.name == "LICENSES" for path in files):
        files.update(path for name, path in SUPPLIED if name.match(package["name"]))
    return sorted((path.relative_to(folder).as_posix() if path.is_relative_to(folder) else path.name, path)
                  for path in files)


def rust_packages(programs):
    """Lines with every package, its licence and each licence text once."""
    found = {}
    for manifest, roots, targets in programs:
        for target in targets:
            for package in linked(metadata(manifest, target), roots):
                found[(package["name"], package["version"])] = package
    texts, without, lines = {}, [], []  # texts: text -> packages that ship exactly this text
    for (name, version), package in sorted(found.items()):
        label = f"{name} {version}"
        lines.append(f"  {label}: {package.get('license') or 'see licence file'}")
        files = licence_files(package)
        if not files:
            without.append(label)
        for shown, path in files:
            texts.setdefault(text_of(path), []).append(f"{label} ({shown})")
    if without:
        sys.exit("third-party-notices: no licence text for " + ", ".join(without))
    for text, owners in sorted(texts.items(), key=lambda item: item[1][0]):
        lines += ["", RULE, *owners, RULE, "", text]
    print(f"third-party-notices: {len(found)} packages, {len(texts)} texts")
    return lines


def notices():
    lines = [
        "Third-party notices of OrbitBot",
        "",
        "OrbitBot itself is under the Apache License 2.0 (LICENSE). NOTICE names the parts of other projects;",
        "this file has their licence texts. Written by share/release/third-party-notices.py, do not edit.",
        "",
        "The Rust standard library is part of every program: rust-standard-library.html next to this file.",
        "Cua Driver is in the Mac app only: cua-driver-LICENSE.md and cua-driver-THIRD-PARTY.txt there.",
        "The source code of every package is on https://crates.io, that of the packages under the Mozilla",
        "Public License 2.0 unchanged.",
    ]
    for name, where, files in PARTS:
        lines += ["", RULE, name, f"({where})", RULE]
        for path in files:
            lines += ["", text_of(path)]
    lines += ["", RULE, "Rust packages in the Mac app and in the servers", RULE, ""]
    return lines + rust_packages([(ROOT / manifest, roots, targets) for manifest, roots, targets in PROGRAMS])


def cua_notices(checkout):
    lines = ["Third-party notices of Cua Driver, which the OrbitBot Mac app contains unchanged",
             "", "The source code of every package is on https://crates.io.", "",
             text_of(TEXTS / "cua-driver-THIRD_PARTY_NOTICES.md"),
             "", RULE, "Rust packages in Cua Driver", RULE, ""]
    return lines + rust_packages([(checkout / "libs/cua-driver/rust/Cargo.toml", ["cua-driver"], MAC)])


def main():
    arguments = sys.argv[1:]
    if len(arguments) == 2 and arguments[0] == "--cua":
        CUA_OUTPUT.write_text("\n".join(cua_notices(Path(arguments[1]).resolve())) + "\n", encoding="utf-8")
    elif arguments in ([], ["--check"]):
        text = "\n".join(notices()) + "\n"
        if not arguments:
            OUTPUT.write_text(text, encoding="utf-8")
        elif not OUTPUT.is_file() or OUTPUT.read_text(encoding="utf-8") != text:
            sys.exit("THIRD-PARTY-NOTICES is out of date. Run share/release/third-party-notices.py and commit it.")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
