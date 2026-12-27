#!/usr/bin/env python3
"""Refuse to open a prebuilt-engines tables PR from an incomplete push-to-main Engine CI run.

  tables_complete.py --rows-json <toJSON of the jobs' outputs> --wanted <json list> [--wanted <json list> ...]

The tables job runs this before commit-tables.sh opens an issue or pull request. --wanted is every platform this run
set out to publish (plan.py's build and macrunner): a platform whose engine key changed and isn't published yet, so a
fresh engine-<key12>/windows-engine-<key12> release was expected. Each one must carry a row-<platform>= in the jobs'
outputs, and every row (fresh or reused) must name the SHA-256 its <asset>.published.json marker records on the
release the row names.

A built platform can still finish without a row: a concurrent run can merge its key into main and publish it, so this
run's locked recheck finds nothing to do. That platform isn't stale, so when its current engine key is already pinned
on main (the committed prebuilt table or prebuilt.json already resolves it) a missing row does not defer the others.

Exit 0 (every built platform produced a row or is already pinned, and every row is SHA-verified) lets commit-tables
open the PR. Exit 3 (a built platform produced no row and isn't pinned on main, e.g. its builder was cancelled by
post-job concurrency, or its release has no finished publish yet) defers: the run opens nothing and a later complete
run or a re-run does it, so the tables never advance one platform while another is left on a stale key. Exit 1 (a row
names the wrong release tag for its key, or a SHA-256 that its published.json doesn't record) fails loudly: the tables
would be inconsistent and a maintainer looks.
"""

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys

ROW = re.compile(r"(?P<key>[0-9a-f]{40})\t(?P<tag>[A-Za-z0-9._-]+)\t(?P<sha>[0-9a-f]{64})(?:\t[0-9a-f]{40})?")
DEFER = 3
ASSETS = {
    "mac-arm64": ("engine", "ArdiaCore-{k}.tar.xz"),
    "mac-x64": ("engine", "ArdiaCore-{k}-mac-x64.tar.xz"),
    "linux-x64": ("engine", "ArdiaCore-{k}-linux-x64.tar.xz"),
    "linux-arm64": ("engine", "ArdiaCore-{k}-linux-arm64.tar.xz"),
    "win-x64": ("windows-engine", "ardia-chromium-win-x64.zip"),
    "win-arm64": ("windows-engine", "ardia-chromium-win-arm64.zip"),
}
FAMILIES = {"mac-arm64": "macos", "mac-x64": "macos", "linux-x64": "linux",
            "linux-arm64": "linux", "win-x64": "win", "win-arm64": "win"}
TABLES = {
    "mac-arm64": "packages/ardiacore/prebuilt-engines.tsv",
    "mac-x64": "packages/ardiacore/prebuilt-engines-mac-x64.tsv",
    "linux-x64": "packages/ardiacore/prebuilt-engines-linux.tsv",
    "linux-arm64": "packages/ardiacore/prebuilt-engines-linux-arm64.tsv",
}
WINDOWS_PIN = "scripts/windows/engine/prebuilt.json"


def fail(message):
    print(f"::error::tables_complete: {message}", file=sys.stderr)
    raise SystemExit(1)


GH_RETRY = os.path.join(os.path.dirname(os.path.abspath(__file__)), "gh_retry.py")


class Releases:
    def __init__(self, repo):
        self.repo = repo
        self.cache = {}

    def retry(self, *args):
        return subprocess.run(["python3", "-I", GH_RETRY, *args], capture_output=True, text=True)

    def release(self, tag):
        if tag not in self.cache:
            done = self.retry("release-json", self.repo, tag)
            if done.returncode == 0:
                self.cache[tag] = json.loads(done.stdout) if done.stdout.strip() else None
            elif done.returncode == 1:
                self.cache[tag] = None
            else:
                fail(f"could not reach GitHub to check release {tag}; refusing to defer on an error we can't confirm is a missing release: {(done.stderr or '').strip()[:240]}")
        return self.cache[tag]

    def published_sha(self, tag, asset):
        release = self.release(tag)
        if not release:
            return None
        assets = {a.get("name"): a for a in release.get("assets", []) if isinstance(a, dict)}
        marker = f"{asset}.published.json"
        for name in (asset, marker):
            entry = assets.get(name)
            if not (entry and entry.get("state") == "uploaded" and isinstance(entry.get("size"), int) and entry["size"] > 0):
                return None
        digest = assets[asset].get("digest", "")
        if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
            fail(f"{tag} holds {asset} without a SHA-256 digest; check it by hand")
        done = self.retry("read", "--", "gh", "release", "download", tag, "-R", self.repo, "-p", marker, "-O", "-")
        if done.returncode != 0:
            fail(f"could not read {marker} from {tag}, which lists it as uploaded; refusing to defer on an error we can't confirm is a missing asset: {(done.stderr or '').strip()[:240]}")
        try:
            recorded = json.loads(done.stdout).get("sha256", "")
        except json.JSONDecodeError:
            recorded = ""
        if recorded != digest[len("sha256:"):]:
            fail(f"{tag}'s {marker} records {recorded[:12] or 'nothing'} but {asset}'s digest is {digest[7:19]}; check it by hand")
        return recorded


class Checkout:
    def __init__(self, root):
        self.root = pathlib.Path(root)
        self.keys = {}

    def engine_key(self, family):
        if family not in self.keys:
            done = subprocess.run([str(self.root / "engine/engine-key.sh"), "--platform", family],
                                  cwd=self.root, capture_output=True, text=True)
            if done.returncode != 0:
                fail(f"could not compute main's {family} engine key: {(done.stderr or '').strip()[:240]}")
            self.keys[family] = done.stdout.strip()
        return self.keys[family]

    def pinned(self, platform):
        key = self.engine_key(FAMILIES[platform])
        if platform in TABLES:
            text = (self.root / TABLES[platform]).read_text()
            return any(line.split("\t", 1)[0] == key for line in text.splitlines() if line and line[0] != "#")
        return json.loads((self.root / WINDOWS_PIN).read_text()).get("key") == key


def parse_rows(rows_json):
    rows = {}
    data = json.loads(rows_json)
    for outputs in (data.values() if isinstance(data, dict) else data):
        for name, value in (outputs or {}).items():
            if name.startswith("row-") and value:
                match = ROW.fullmatch(value)
                if not match:
                    fail(f"malformed {name}: {value!r}")
                rows[name[len("row-"):]] = match
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rows-json", required=True)
    parser.add_argument("--wanted", action="append", default=[])
    parser.add_argument("--repo", default=None)
    parser.add_argument("--checkout", default=None)
    args = parser.parse_args()

    repo = args.repo or os.environ.get("GITHUB_REPOSITORY", "ardia-browser/ardia")
    rows = parse_rows(args.rows_json)
    wanted = []
    for group in args.wanted:
        parsed = json.loads(group) if group.strip() else []
        wanted += [p for p in parsed if p not in wanted]

    releases = Releases(repo)
    checkout = Checkout(args.checkout or pathlib.Path(__file__).resolve().parents[3])
    deferred = []
    for platform in wanted:
        if platform in rows or checkout.pinned(platform):
            continue
        deferred.append(f"{platform}: this run built it but published no row and main doesn't pin its current key (its builder didn't finish)")
    for platform, match in sorted(rows.items()):
        if platform not in ASSETS:
            fail(f"unknown platform {platform}")
        key, tag, sha = match.group("key"), match.group("tag"), match.group("sha")
        kind, asset_fmt = ASSETS[platform]
        expected_tag = f"{kind}-{key[:12]}"
        if tag != expected_tag:
            fail(f"{platform} row names {tag} but key {key[:12]} belongs to {expected_tag}")
        asset = asset_fmt.format(k=key[:12])
        recorded = releases.published_sha(tag, asset)
        if recorded is None:
            deferred.append(f"{platform}: {tag} has no finished {asset}.published.json yet")
            continue
        if recorded != sha:
            fail(f"{platform} row names SHA-256 {sha[:12]} but {asset}.published.json records {recorded[:12]}; "
                 "refusing to open an inconsistent tables PR")

    if deferred:
        print("tables_complete: deferring the tables PR until a complete run; a later run or a re-run opens it:")
        for line in deferred:
            print(f"  - {line}")
        raise SystemExit(DEFER)
    print("tables_complete: every built platform published a row and every row is SHA-verified against its published.json")


if __name__ == "__main__":
    main()
