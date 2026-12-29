#!/usr/bin/env python3
"""Check that every Chromium patch has a lifecycle class in spec/engine/patch-lifecycle.json.

  patch-lifecycle-check.py               every patch in engine/patches/series and scripts/windows/engine/series-win has
                                         one valid entry, and no entry names a patch that is gone
  patch-lifecycle-check.py --base REV    also refuse more retire-phase-4 patches than REV has. A new one is fine when
                                         another goes; each one beyond that needs "override": "#<issue>: <reason>"
  patch-lifecycle-check.py --report      print the counts by class and OS and the files each retire-phase-4 patch changes

Classes and their fields are in spec/engine/headless-patch-retirement.md. Exits 1 with one line per problem.
"""

import argparse
import collections
import json
import pathlib
import re
import subprocess
import sys

REPO = pathlib.Path(__file__).resolve().parents[2]
MANIFEST = "spec/engine/patch-lifecycle.json"
SERIES = {"engine/patches/series": "engine/patches", "scripts/windows/engine/series-win": "scripts/windows/engine/patches"}
PHASE_4 = "retire-phase-4"
FIELDS = {
    PHASE_4: {"group", "gate"},
    "retire-now-candidate": {"issue"},
    "upstream-candidate": {"upstream"},
    "permanent-core": {"area"},
}
SYSTEMS = ("mac", "linux", "win")
FORMATS = {"issue": r"#\d+", "override": r"#\d+: \S.*", "upstream": r"chromium|helium"}


def unique(pairs):
    repeated = [name for name, count in collections.Counter(name for name, _ in pairs).items() if count > 1]
    if repeated:
        raise ValueError(f"listed twice: {', '.join(repeated)}")
    return dict(pairs)


def load(text):
    try:
        manifest = json.loads(text, object_pairs_hook=unique)
    except ValueError as error:
        raise ValueError(f"{MANIFEST}: {error}") from error
    patches = manifest.get("patches") if isinstance(manifest, dict) else None
    if not isinstance(patches, dict) or not all(isinstance(entry, dict) for entry in patches.values()):
        raise ValueError(f"{MANIFEST}: expected an object named patches with one object for each patch")
    return patches


def listed(root):
    found = {}
    for series, folder in SERIES.items():
        for number, line in enumerate((root / series).read_text(encoding="utf-8").splitlines(), 1):
            fields = line.split("#", 1)[0].split()
            if fields and fields[0] == "chromium":
                selector = "win" if series.endswith("series-win") else fields[2] if len(fields) > 2 else "all"
                systems = SYSTEMS if selector == "all" else tuple(selector.split(","))
                if not set(systems) <= set(SYSTEMS):
                    raise ValueError(f"{series}:{number}: unknown OS {selector}")
                if fields[1] in found:
                    raise ValueError(f"{series}:{number}: {fields[1]} is already in a series")
                found[fields[1]] = (f"{folder}/{fields[1]}", systems)
    return found


def entry_problems(name, entry):
    kind = entry.get("class")
    if not isinstance(kind, str) or kind not in FIELDS:
        return [f"{name}: class must be one of {', '.join(FIELDS)}"]
    required = {"class", "why"} | FIELDS[kind]
    allowed = required | ({"override"} if kind == PHASE_4 else set())
    problems = [f"{name}: {kind} needs {field}" for field in sorted(required - set(entry))]
    problems += [f"{name}: {kind} takes no {field}" for field in sorted(set(entry) - allowed)]
    for field in sorted(set(entry) & allowed):
        value = entry[field]
        if not isinstance(value, str) or not re.fullmatch(FORMATS.get(field, r"\S.*"), value):
            problems.append(f"{name}: {field} is empty or malformed: {value!r}")
    return problems


def coverage_problems(names, patches):
    problems = [f"{name}: not classified; add it to {MANIFEST}" for name in sorted(set(names) - set(patches))]
    problems += [f"{name}: in {MANIFEST} but in no series; remove the entry" for name in sorted(set(patches) - set(names))]
    return problems + [problem for name, entry in patches.items() for problem in entry_problems(name, entry)]


def ratchet_problems(base, patches):
    before = {name for name, entry in base.items() if entry.get("class") == PHASE_4}
    now = {name for name, entry in patches.items() if entry.get("class") == PHASE_4}
    unexcused = sorted(name for name in now - before if "override" not in patches[name])
    excused = len(now - before) - len(unexcused)
    if not unexcused or len(now) <= len(before) + excused:
        return []
    return [f'{PHASE_4} grew from {len(before)} to {len(now)}: {", ".join(unexcused)}. Fix it in the shell or drop another '
            'windowing patch, or add "override": "#<issue>: <reason>"']


def base_patches(root, rev):
    git = ["git", "-C", str(root)]
    subprocess.run([*git, "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}"], check=True, capture_output=True)
    if not subprocess.run([*git, "ls-tree", "--name-only", rev, "--", MANIFEST], check=True, capture_output=True).stdout:
        return None
    return load(subprocess.run([*git, "show", f"{rev}:{MANIFEST}"], check=True, capture_output=True, text=True).stdout)


def report(root, names, patches):
    print("| Class | Patches | macOS | Linux | Windows |\n|---|---|---|---|---|")
    for kind in FIELDS:
        rows = [names[name][1] for name, entry in patches.items() if entry["class"] == kind]
        print(f"| `{kind}` | {len(rows)} | {' | '.join(str(sum(system in row for row in rows)) for system in SYSTEMS)} |")
    print("\n| Patch | Group | OS | Chromium files |\n|---|---|---|---|")
    retiring = sorted((entry["group"], name) for name, entry in patches.items() if entry["class"] == PHASE_4)
    for group, name in retiring:
        path, systems = names[name]
        text = (root / path).read_text(encoding="utf-8", errors="replace")
        files = dict.fromkeys(re.findall(r"^(?:--- a|\+\+\+ b)/([^\t\r\n]+)", text, re.M))
        print(f"| `{name}` | {group} | {', '.join(systems)} | {', '.join(f'`{file}`' for file in files)} |")


def main(argv=None, root=REPO):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--base", metavar="REV")
    parser.add_argument("--report", action="store_true")
    args = parser.parse_args(argv)
    try:
        patches = load((root / MANIFEST).read_text(encoding="utf-8"))
        base = base_patches(root, args.base) if args.base else None
        names = listed(root)
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    except subprocess.CalledProcessError as error:
        print(f"can't read {args.base}: {error.stderr or error}", file=sys.stderr)
        return 1
    problems = coverage_problems(names, patches) + (ratchet_problems(base, patches) if base is not None else [])
    if problems:
        print("\n".join(problems), file=sys.stderr)
        return 1
    if args.report:
        report(root, names, patches)
    else:
        print(f"OK: {len(names)} patches classified, {sum(entry['class'] == PHASE_4 for entry in patches.values())} {PHASE_4}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
