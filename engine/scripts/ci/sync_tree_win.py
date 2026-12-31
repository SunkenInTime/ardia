#!/usr/bin/env python3
"""Brings a built Windows tree to this checkout's series and keeps the mtime of every file that ends up byte for byte
as it was, so siso rebuilds only what the change touched.

  sync_tree_win.py --src <chromium src> --build-root <AC_CHROMIUM_BUILD> [--dry-run]

series_win.py has its own ledger (.series-win-applied) and undoes patches with `rewind`, which rewrites the files of
every patch after the point where the recorded plan and this checkout's plan part, even when the reapplied bytes are
the same. So this records type, mode, size, mtime and SHA-256 of every path any patch (engine/patches and
engine/windows/patches) or layer directory (src/ardia, src/chrome/browser/ardia) can write, runs series_win.py
rewind and 04-series.sh --apply under the chromium lock, then sets the recorded mtime back on every file whose type,
mode and bytes are unchanged. --dry-run only lists the paths it would watch.
"""

import argparse
import hashlib
import os
import pathlib
import re
import stat
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "scripts/build/linux"))
import interruptible

REPO = pathlib.Path(__file__).resolve().parents[3]
WIN = REPO / "engine" / "windows"
LAYER_DIRS = ("ardia", "chrome/browser/ardia")
TARGET = re.compile(r"^\+\+\+ (?:b/)?([^\t\r\n]+)", re.M)


def watched(src):
    paths = set()
    for folder in (REPO / "engine" / "patches", WIN / "patches"):
        for patch in sorted(folder.glob("*.patch")):
            for rel in TARGET.findall(patch.read_text(encoding="utf-8", errors="surrogateescape")):
                if rel != "/dev/null":
                    paths.add(rel)
    paths.add("components/neterror/resources/game/game.html")
    for rel in LAYER_DIRS:
        top = src / rel
        if top.is_dir():
            for dirpath, dirnames, names in os.walk(top):
                for name in names + [d for d in dirnames if os.path.islink(os.path.join(dirpath, d))]:
                    paths.add(str(pathlib.Path(dirpath, name).relative_to(src)))
    return sorted(paths)


def snapshot(src, rel):
    path = src / rel
    try:
        st = os.lstat(path)
    except FileNotFoundError:
        return rel, None
    if stat.S_ISLNK(st.st_mode):
        return rel, ("link", os.readlink(path), st.st_mtime_ns)
    if not stat.S_ISREG(st.st_mode):
        return rel, None
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return rel, ("file", st.st_mode & 0o7777, st.st_size, h.hexdigest(), st.st_mtime_ns)


def record(src, paths):
    with interruptible.Pool((os.cpu_count() or 8) * 2) as pool:
        return {rel: snap for rel, snap in pool.ordered(lambda r: snapshot(src, r), paths) if snap}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--src", required=True)
    p.add_argument("--build-root", required=True)
    p.add_argument("--dry-run", action="store_true")
    a = p.parse_args()
    src = pathlib.Path(a.src).resolve()
    paths = watched(src)
    if a.dry_run:
        print("\n".join(paths))
        return
    before = record(src, paths)
    env = dict(os.environ, AC_CHROMIUM_BUILD=a.build_root, CHROMIUM_SRC=str(src))
    locked = str(REPO / "scripts" / "dev" / "agent" / "locked")
    for command in ([sys.executable, "-B", str(WIN / "series_win.py"), "rewind"], [str(WIN / "04-series.sh"), "--apply"]):
        result = subprocess.run([locked, "chromium", "--", *command], env=env)
        if result.returncode:
            sys.exit(f"sync_tree_win: {' '.join(command)} exited {result.returncode}")
    after = record(src, sorted(set(paths) | set(watched(src))))
    kept, changed = 0, []
    for rel, now in sorted(after.items()):
        old = before.get(rel)
        if old and old[:-1] == now[:-1]:
            if old[-1] != now[-1]:
                st = os.lstat(src / rel)
                os.utime(src / rel, ns=(st.st_atime_ns, old[-1]), follow_symlinks=False)
            kept += 1
        elif old != now:
            changed.append(rel)
    gone = sorted(set(before) - set(after))
    print(f"sync_tree_win: {kept} files kept their mtime, {len(changed)} changed, {len(gone)} removed")
    for rel in (changed + gone)[:200]:
        print(f"  {rel}")


if __name__ == "__main__":
    interruptible.run(main)
