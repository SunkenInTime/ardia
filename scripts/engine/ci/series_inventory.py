#!/usr/bin/env python3
"""What engine/patches/series touches on one platform, as JSON, read with series.py's own parser.

  series_inventory.py --platform mac|linux [--cpu arm64|x64]

Prints {"files": [...], "dirs": [...], "created": [...], "patches": [...], "last": "<last step>"}: every file and
directory the series' steps touch, the files its patches create, its patches in order and its last step. It loads
series.py as a module and changes nothing; it lives here, not in series.py, because series.py is an engine-key input
and a new subcommand there would move every platform's key.
"""

import argparse
import importlib.util
import json
import os
import pathlib
import sys

SERIES = pathlib.Path(__file__).resolve().parents[3] / "engine" / "patches" / "series.py"


def load(platform, cpu):
    sys.path.insert(0, str(SERIES.parent / "build"))
    spec = importlib.util.spec_from_file_location("ardia_series", SERIES)
    series = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(series)
    target = series.configuration(platform, cpu)
    os.environ.update(target)
    series.TARGET_OS = target["AC_TARGET_OS"]
    series.TARGET_CPU = target["AC_TARGET_CPU"]
    return series


def inventory(platform, cpu=None, src=None):
    series = load(platform, cpu)
    steps = series.read_series()
    paths = series.touched(steps)
    created = set()
    for step in steps:
        created |= step.created()
    return {
        "files": sorted(p for p, is_dir in paths if not is_dir),
        "dirs": sorted(p for p, is_dir in paths if is_dir),
        "created": sorted(created),
        "patches": [step.name for step in steps if step.kind == "chromium"],
        "steps": [step.name for step in steps],
        "layer_files": sorted(series.layer_outputs(steps, src)) if src else [],
        "last": steps[-1].name if steps else "",
    }


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--platform", choices=["mac", "linux"], required=True)
    p.add_argument("--cpu", choices=["arm64", "x64"])
    a = p.parse_args()
    json.dump(inventory(a.platform, a.cpu), sys.stdout)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
