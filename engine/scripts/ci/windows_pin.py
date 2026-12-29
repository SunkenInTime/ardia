#!/usr/bin/env python3
"""The engine/windows/prebuilt.json Engine CI's two Windows engines of one key make, or why it can't be made yet.

  windows_pin.py --key <win key> --tag <release> --release-json <file> --source <tag commit> --repo <checkout>
                 --out <prebuilt.json>

The release must be a published prerelease holding ardia-chromium-win-x64.zip and ardia-chromium-win-arm64.zip as
complete, non-empty uploads with SHA-256 digests and their .sha256, each with the .published.json publish.sh uploads
last naming that digest (their contents come in as <file>.x64 and <file>.arm64 beside --release-json). --source is the
commit the release's tag resolves to: it must be a commit in --repo whose Windows engine key is --key, and the Chromium
version is read from engine/windows/helium-pins.ini's [chromium] section at that commit. Prints written=true, or written=false and reason=.
"""

import argparse
import configparser
import json
import pathlib
import re
import subprocess
import sys

CPUS = ("x64", "arm64")


def refuse(reason):
    print(f"written=false\nreason={reason}")
    sys.exit(0)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--key", required=True)
    p.add_argument("--tag", required=True)
    p.add_argument("--release-json", required=True)
    p.add_argument("--repo", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--source", required=True)
    a = p.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", a.key) or a.tag != f"windows-engine-{a.key[:12]}":
        sys.exit("windows_pin: bad --key or --tag")
    release = json.loads(pathlib.Path(a.release_json).read_text())
    if not isinstance(release, dict) or release.get("prerelease") is not True or release.get("draft") is not False:
        refuse(f"{a.tag} isn't a published prerelease")
    assets = {asset.get("name"): asset for asset in release.get("assets") or [] if isinstance(asset, dict)}
    engines = {}
    for cpu in CPUS:
        name = f"ardia-chromium-win-{cpu}.zip"
        for part in (name, f"{name}.sha256", f"{name}.published.json"):
            asset = assets.get(part) or {}
            size = asset.get("size")
            if asset.get("state") != "uploaded" or not isinstance(size, int) or isinstance(size, bool) or size <= 0:
                refuse(f"{a.tag} has no finished {part} yet")
        digest = assets[name].get("digest")
        if not isinstance(digest, str) or not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
            refuse(f"{a.tag}'s {name} has no SHA-256 digest")
        try:
            recorded = json.loads(pathlib.Path(f"{a.release_json}.{cpu}").read_text()).get("sha256")
        except (OSError, ValueError, AttributeError):
            recorded = None
        if recorded != digest.removeprefix("sha256:"):
            refuse(f"{a.tag}'s {name}.published.json doesn't name its digest")
        engines[cpu] = {"asset": name, "sha256": digest.removeprefix("sha256:")}
    source = a.source
    kind = subprocess.run(["git", "-C", a.repo, "cat-file", "-t", source], capture_output=True, text=True).stdout.strip()
    if not re.fullmatch(r"[0-9a-f]{40}", source) or kind != "commit":
        refuse(f"{a.tag}'s tag doesn't point at a commit in this checkout")
    keyed = subprocess.run([f"{a.repo}/engine/engine-key.sh", "--platform", "win", source], capture_output=True, text=True)
    if keyed.returncode != 0 or keyed.stdout.strip() != a.key:
        refuse(f"the Windows key of {source[:12]} isn't {a.key[:12]}")
    pins = subprocess.run(["git", "-C", a.repo, "show", f"{source}:engine/windows/helium-pins.ini"],
                          capture_output=True, text=True)
    ini = configparser.ConfigParser()
    try:
        ini.read_string(pins.stdout if pins.returncode == 0 else "")
        version = ini.get("chromium", "version", fallback="").strip()
    except configparser.Error:
        version = ""
    if not re.fullmatch(r"[0-9]+(\.[0-9]+){3}", version):
        refuse(f"engine/windows/helium-pins.ini at {source[:12]} names no Chromium version")
    pin = {"release": a.tag, "chromium": version, "source": source, "key": a.key, **engines}
    lines = ["{"] + [f'  "{k}": {json.dumps(pin[k])},' for k in ("release", "chromium", "source", "key")]
    lines += [f'  "x64": {json.dumps(engines["x64"]).replace("{", "{ ").replace("}", " }")},',
              f'  "arm64": {json.dumps(engines["arm64"]).replace("{", "{ ").replace("}", " }")}', "}"]
    pathlib.Path(a.out).write_text("\n".join(lines) + "\n")
    print("written=true")


if __name__ == "__main__":
    main()
