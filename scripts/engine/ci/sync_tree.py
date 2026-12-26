#!/usr/bin/env python3
"""Brings a built Chromium tree (macOS or Linux) to this checkout's series without touching any path whose type, mode,
symlink target and bytes already match, so siso rebuilds only what the change touched.

  sync_tree.py --src <chromium src> --base <series base> --platform mac|linux [--cpu arm64|x64]
               [--preflight] [--backup-dir DIR]

1. Refuses a series with a patch series.py can't inventory (one that deletes, renames, copies or only changes a mode:
   series.py reads only +++ lines, so capture-base and check can't cover it either), an overlapping or symlink-escaping
   tree/base (pathguard.py), or a base whose .ardia-series-target is missing or for another target; --preflight stops
   there (allowing an uncreated base before Step 4's capture-base runs).
2. Drops untracked layer outputs from the base, then adds to the base each file the series now changes that the base
   lacks and the series never touched on this tree (not in the ledger; a seed captures every file its series touched),
   copied from the tree, where it is still as step 3 left it.
3. Materializes the whole series from the base into a scratch dir (series.py materialize --until <last step>): every
   touched file, and every file under the layers' own directories, as the series leaves them.
4. Reconciles the tree over the union of what the series touches now, what it touched last time (the ledger,
   .ardia-ci-touched.json beside src) and what sits under the layers' directories: writes a path only when it differs
   (copying any overwritten file under --backup-dir/<timestamp>/<relpath> first when given), removes what the series no
   longer makes there along with emptied parent directories, and puts a path the series stopped touching back to the
   base (or chromium's git HEAD), or removes it when neither has it or the ledger marks it as a layer output.
5. Verifies the tree against the materialized series, byte for byte, then writes the ledger.
"""

import argparse
import datetime
import filecmp
import json
import os
import pathlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[2]
SERIES = REPO / "engine" / "patches" / "series.py"
UNSUPPORTED = re.compile(r"^(?:\+\+\+ /dev/null(?:\s|$)|(?:rename|copy) (?:from|to) |(?:old|new) mode )", re.M)

sys.path.insert(0, str(HERE))
sys.path.insert(0, str(REPO / "engine" / "patches" / "build"))
import pathguard  # noqa: E402
import series_inventory  # noqa: E402
from target_config import configuration  # noqa: E402


def files_under(root, rel_dirs):
    found = set()
    for rel in rel_dirs:
        top = pathlib.Path(root, rel)
        if not top.is_dir() or top.is_symlink():
            continue
        for dirpath, dirnames, names in os.walk(top):
            for name in names + [d for d in dirnames if os.path.islink(os.path.join(dirpath, d))]:
                found.add(str(pathlib.Path(dirpath, name).relative_to(root)))
    return found


def same(a, b):
    if not os.path.lexists(a) or not os.path.lexists(b):
        return os.path.lexists(a) == os.path.lexists(b)
    sa, sb = os.lstat(a), os.lstat(b)
    if stat.S_IFMT(sa.st_mode) != stat.S_IFMT(sb.st_mode):
        return False
    if stat.S_ISLNK(sa.st_mode):
        return os.readlink(a) == os.readlink(b)
    if not stat.S_ISREG(sa.st_mode):
        return False
    return (sa.st_mode & 0o7777) == (sb.st_mode & 0o7777) and sa.st_size == sb.st_size and filecmp.cmp(a, b, shallow=False)


def place(source, target):
    target = pathlib.Path(target)
    if target.is_dir() and not target.is_symlink():
        sys.exit(f"sync: {target} is a directory where the series puts a file; reseed the tree")
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(f".{target.name}.ci-sync")
    if os.path.lexists(tmp):
        os.unlink(tmp)
    if os.path.islink(source):
        os.symlink(os.readlink(source), tmp)
    else:
        shutil.copyfile(source, tmp)
        os.chmod(tmp, os.stat(source).st_mode & 0o7777)
    os.replace(tmp, target)


def remove(target):
    if os.path.lexists(target):
        if os.path.isdir(target) and not os.path.islink(target):
            sys.exit(f"sync: {target} is a directory where the series expects none; reseed the tree")
        os.unlink(target)


def prune_empty_parents(root, target):
    root = pathlib.Path(root)
    current = pathlib.Path(target).parent
    while current != root and root in current.parents:
        if current.is_symlink() or not current.is_dir():
            break
        try:
            current.rmdir()
        except OSError:
            break
        current = current.parent


def written_dirs(inventory, previous):
    dirs = set(inventory["dirs"])
    earlier = (set(previous["paths"]) | set(previous.get("layer_paths", []))) if previous else set()
    for rel in set(inventory["files"]) | earlier:
        parent = os.path.dirname(rel)
        if parent:
            dirs.add(parent)
    return sorted(dirs)


def guard_writes(tree, base, inventory, previous, backup_dir=None):
    if pathguard.overlaps(str(base), str(tree)) or pathguard.overlaps(str(tree), str(base)):
        sys.exit(f"sync: {base} overlaps {tree}: use a separate base directory")
    pathguard.require_tree_writable(str(tree), written_dirs(inventory, previous), "sync_tree.py")
    base_files = list(inventory["files"]) + list(inventory.get("layer_files", [])) + list(previous.get("layer_paths", []) if previous else [])
    pathguard.require_tree_writable(str(base), written_dirs({"files": base_files, "dirs": []}, None), "sync_tree.py")
    if backup_dir is not None:
        if pathguard.overlaps(str(backup_dir), str(tree)) or pathguard.overlaps(str(backup_dir), str(base)):
            sys.exit(f"sync: {backup_dir} overlaps {tree} or {base}: use a separate backup directory")
        pathguard.require_tree_writable(str(backup_dir), [], "sync_tree.py")


def drop_from_base(base, layer_paths):
    dropped = []
    for rel in sorted(set(layer_paths)):
        target = pathlib.Path(base, rel)
        if os.path.lexists(target) and not (target.is_dir() and not target.is_symlink()):
            os.unlink(target)
            prune_empty_parents(base, target)
            dropped.append(rel)
    return dropped


def reconcile(tree, want, inventory, previous, original_of, backup_dir=None):
    desired = set(inventory["files"]) | files_under(want, inventory["dirs"])
    owned_now = files_under(tree, inventory["dirs"])
    earlier = set(previous["paths"]) if previous else set()
    earlier_layer = set(previous.get("layer_paths", [])) if previous else set()
    changed, removed, restored, backed_up = [], [], [], []
    backup_run = None

    def save_backup(target, rel):
        nonlocal backup_run
        if backup_dir is None or not os.path.lexists(target) or (target.is_dir() and not target.is_symlink()):
            return
        if backup_run is None:
            stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%S-%fZ")
            backup_run = pathlib.Path(backup_dir) / stamp
        place(target, backup_run / rel)
        backed_up.append(rel)

    for rel in sorted(desired | owned_now | earlier):
        target, wanted = pathlib.Path(tree, rel), pathlib.Path(want, rel)
        if rel in desired or rel in owned_now:
            if rel in desired and os.path.lexists(wanted):
                if not same(wanted, target):
                    save_backup(target, rel)
                    place(wanted, target)
                    changed.append(rel)
            elif os.path.lexists(target):
                remove(target)
                prune_empty_parents(tree, target)
                removed.append(rel)
            continue
        original = None if rel in earlier_layer else original_of(rel)
        if original is None:
            if os.path.lexists(target):
                remove(target)
                prune_empty_parents(tree, target)
                removed.append(rel)
        elif not same(original, target):
            save_backup(target, rel)
            place(original, target)
            restored.append(rel)
    return {
        "paths": sorted(desired),
        "changed": changed,
        "removed": removed,
        "restored": restored,
        "backed_up": backed_up,
        "backup_dir": str(backup_run) if backup_run else None,
    }


def check_base_target(base, platform, cpu, allow_missing=False):
    marker = pathlib.Path(base, ".ardia-series-target")
    if not marker.exists():
        if allow_missing:
            return
        sys.exit(f"sync: {base} has no .ardia-series-target (run `series.py capture-base --platform {platform} --cpu {cpu}` first)")
    try:
        recorded = json.loads(marker.read_text())
    except (ValueError, OSError) as error:
        sys.exit(f"sync: {marker}: invalid base identity: {error}")
    if recorded != {"platform": platform, "cpu": cpu}:
        sys.exit(f"sync: {base} belongs to {recorded}; use a separate base for {platform}/{cpu}")


def tracked_in_git(tree, rel):
    return subprocess.run(
        ["git", "-C", str(tree), "cat-file", "-e", f"HEAD:{rel}"],
        capture_output=True,
    ).returncode == 0


def write_ledger(ledger, paths, layer_paths=(), complete=True):
    record = {"paths": sorted(paths), "layer_paths": sorted(layer_paths)}
    if not complete:
        record["complete"] = False
    handle, tmp_ledger = tempfile.mkstemp(prefix=ledger.name + ".", suffix=".tmp", dir=ledger.parent)
    try:
        with os.fdopen(handle, "w") as f:
            f.write(json.dumps(record) + "\n")
        os.replace(tmp_ledger, ledger)
    except BaseException:
        if os.path.lexists(tmp_ledger):
            os.unlink(tmp_ledger)
        raise


def hydrate_base(tree, base, inventory, previous, is_tracked=None):
    earlier = set(previous["paths"]) if previous else set()
    created = set(inventory["created"])
    layer_files = set(inventory.get("layer_files", []))
    hydrated = []
    for rel in inventory["files"]:
        if rel in created or rel in earlier or rel in layer_files or os.path.lexists(pathlib.Path(base, rel)):
            continue
        if is_tracked is not None and not is_tracked(rel):
            continue
        source = pathlib.Path(tree, rel)
        if not os.path.lexists(source) or (source.is_dir() and not source.is_symlink()):
            continue
        place(source, pathlib.Path(base, rel))
        hydrated.append(rel)
    return hydrated


def verify_synced(tree, want, inventory):
    filecmp.clear_cache()
    expected = set(inventory["files"]) | files_under(want, inventory["dirs"])
    actual = files_under(tree, inventory["dirs"])
    differ = []
    for rel in sorted(expected | actual):
        if not same(pathlib.Path(want, rel), pathlib.Path(tree, rel)):
            differ.append(rel)
    if differ:
        preview = "\n".join(f"  {rel}" for rel in differ[:50])
        sys.exit(f"sync: {len(differ)} path(s) differ after reconcile:\n{preview}")


def require_unique_last_step(inventory):
    last = inventory.get("last", "")
    if not last:
        sys.exit("sync: series has no steps to materialize")
    steps = inventory.get("steps")
    if steps is not None and steps.count(last) != 1:
        sys.exit(f"sync: last series step {last!r} appears {steps.count(last)} times; materialize --until would stop early")
    if inventory.get("patches", []).count(last) > 1:
        sys.exit(f"sync: last series step {last!r} appears {inventory['patches'].count(last)} times in patches; materialize --until would stop early")


def run_series(env, *args):
    p = subprocess.run([sys.executable, "-B", str(SERIES), *args], env=env, capture_output=True, text=True)
    if p.returncode:
        sys.exit(f"series.py {' '.join(args)} failed:\n{p.stdout}{p.stderr}")
    return p.stdout


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--src", required=True)
    p.add_argument("--base", required=True)
    p.add_argument("--platform", choices=["mac", "linux"], required=True)
    p.add_argument("--cpu", choices=["arm64", "x64"])
    p.add_argument("--preflight", action="store_true",
                   help="only check that every directory the sync would write in is safe to write, and write nothing")
    p.add_argument("--backup-dir",
                   help="save overwritten files under <dir>/<timestamp>/<relpath> before replacing them")
    a = p.parse_args()
    try:
        target = configuration(a.platform, a.cpu)
    except ValueError as error:
        sys.exit(f"sync: {error}")
    target_os, target_cpu = target["AC_TARGET_OS"], target["AC_TARGET_CPU"]
    src, base = pathlib.Path(a.src).resolve(), pathlib.Path(a.base).resolve()
    backup_dir = pathlib.Path(a.backup_dir).resolve() if a.backup_dir else None
    ledger = src.parent / ".ardia-ci-touched.json"
    env = dict(os.environ, CHROMIUM_SRC=str(src), AC_SERIES_BASE=str(base), AC_TARGET_OS=target_os,
               AC_TARGET_CPU=target_cpu, AC_CHROMIUM_BUILD=str(src.parents[2]))
    platform_args = ["--platform", target_os, "--cpu", target_cpu]
    previous = json.loads(ledger.read_text()) if ledger.exists() else None
    earlier_layer_paths = list(previous.get("layer_paths", [])) if previous else []
    inventory = series_inventory.inventory(target_os, target_cpu, src=str(src))
    require_unique_last_step(inventory)
    for patch in inventory["patches"]:
        text = (REPO / "engine" / "patches" / patch).read_text(encoding="utf-8", errors="surrogateescape")
        if UNSUPPORTED.search(text):
            sys.exit(f"sync: {patch} deletes, renames, copies or changes a mode, which series.py can't inventory")
    guard_writes(src, base, inventory, previous, backup_dir=backup_dir)
    pathguard.require_tree_writable(str(src.parent), [ledger.name], "sync_tree.py")
    check_base_target(base, target_os, target_cpu, allow_missing=a.preflight)
    if a.preflight:
        print(f"sync: {src} and {base} are safe to write")
        return
    patched_or_tracked = set(inventory["files"]) - set(inventory.get("layer_files", []))
    dropped = drop_from_base(base, set(inventory.get("layer_files", [])) | (set(earlier_layer_paths) - patched_or_tracked))
    had_complete_ledger = previous is not None and previous.get("complete", True)
    hydrated = hydrate_base(
        src,
        base,
        inventory,
        previous,
        is_tracked=None if had_complete_ledger else (lambda rel: tracked_in_git(src, rel)),
    )
    with tempfile.TemporaryDirectory(prefix="ci-sync-") as tmp:
        scratch = pathlib.Path(tmp)
        want = scratch / "want"

        def original_of(rel):
            from_base = base / rel
            if os.path.lexists(from_base):
                return from_base
            shown = subprocess.run(["git", "-C", str(src), "show", f"HEAD:{rel}"], capture_output=True)
            if shown.returncode:
                return None
            out = scratch / "git-head" / rel
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_bytes(shown.stdout)
            listed = subprocess.run(["git", "-C", str(src), "ls-tree", "HEAD", "--", rel], capture_output=True, text=True).stdout.split()
            os.chmod(out, 0o755 if listed and listed[0] == "100755" else 0o644)
            return out

        run_series(env, "materialize", "--until", inventory["last"], str(want), *platform_args)
        earlier = set(previous["paths"]) if previous else set()
        desired = set(inventory["files"]) | files_under(want, inventory["dirs"])
        current_layer_paths = (set(inventory.get("layer_files", [])) | files_under(want, inventory["dirs"])) - patched_or_tracked
        write_ledger(
            ledger,
            earlier | desired,
            set(earlier_layer_paths) | current_layer_paths,
            complete=had_complete_ledger,
        )
        result = reconcile(src, want, inventory, previous, original_of, backup_dir=backup_dir)
        if result["backup_dir"]:
            print(f"sync: backed up {len(result['backed_up'])} overwritten file(s) to {result['backup_dir']}", file=sys.stderr)
        verify_synced(src, want, inventory)
    write_ledger(ledger, result["paths"], current_layer_paths)
    print(f"sync: {len(dropped)} dropped from the base, {len(hydrated)} added to it, {len(result['changed'])} written, "
          f"{len(result['restored'])} put back to the base, {len(result['removed'])} removed")
    for rel in hydrated[:100]:
        print(f"  based {rel}")
    for kind in ("changed", "restored", "removed"):
        for rel in result[kind][:100]:
            print(f"  {kind} {rel}")


if __name__ == "__main__":
    main()
