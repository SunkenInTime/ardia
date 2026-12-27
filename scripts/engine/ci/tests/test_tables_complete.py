import json
import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest

CI = pathlib.Path(__file__).resolve().parents[1]
SCRIPT = CI / "tables_complete.py"
WORKFLOW = CI.parents[2] / ".github/workflows/engine-ci.yml"

KEYS = {
    "mac-arm64": "a1" * 20, "mac-x64": "a2" * 20, "linux-x64": "b1" * 20,
    "linux-arm64": "b2" * 20, "win-x64": "c1" * 20, "win-arm64": "c1" * 20,
}
SHAS = {platform: str(index) * 64 for index, platform in enumerate(KEYS, start=1)}
ASSETS = {
    "mac-arm64": ("engine", "ArdiaCore-{k}.tar.xz"),
    "mac-x64": ("engine", "ArdiaCore-{k}-mac-x64.tar.xz"),
    "linux-x64": ("engine", "ArdiaCore-{k}-linux-x64.tar.xz"),
    "linux-arm64": ("engine", "ArdiaCore-{k}-linux-arm64.tar.xz"),
    "win-x64": ("windows-engine", "ardia-chromium-win-x64.zip"),
    "win-arm64": ("windows-engine", "ardia-chromium-win-arm64.zip"),
}
TABLE_PATHS = {
    "mac-arm64": "packages/ardiacore/prebuilt-engines.tsv",
    "mac-x64": "packages/ardiacore/prebuilt-engines-mac-x64.tsv",
    "linux-x64": "packages/ardiacore/prebuilt-engines-linux.tsv",
    "linux-arm64": "packages/ardiacore/prebuilt-engines-linux-arm64.tsv",
}
WINDOWS_PIN_PATH = "scripts/windows/engine/prebuilt.json"
UNPINNED = {"macos": "d0" * 20, "linux": "e0" * 20, "win": "f0" * 20}
FAKE_ENGINE_KEY = '#!/bin/sh\n[ "$1" = --platform ] || exit 2\ncat "$(dirname "$0")/../keys/$2"\n'

FAKE_GH = r'''#!/usr/bin/env python3
import json, os, pathlib, sys
state = pathlib.Path(os.environ["GH_FIXTURE"])
releases = json.loads((state / "releases.json").read_text())
args = sys.argv[1:]
def flag(name):
    return args[args.index(name) + 1] if name in args else None
if args[:1] == ["api"]:
    tag = args[-1].rsplit("/", 1)[-1]
    release = releases.get(tag)
    forced = os.environ.get("GH_FAKE_STATUS")
    if "-i" in args:
        if forced:
            sys.stdout.write("HTTP/2 " + forced + "\r\n\r\n"); sys.exit(0)
        if release is None:
            sys.stdout.write("HTTP/2 404 Not Found\r\n\r\n"); sys.exit(0)
        sys.stdout.write("HTTP/2 200 OK\r\n\r\n" + json.dumps(release["release"])); sys.exit(0)
    if release is None:
        sys.stderr.write("gh: Not Found (HTTP 404)\n"); sys.exit(1)
    print(json.dumps(release["release"]))
elif args[:2] == ["release", "download"]:
    release = releases.get(args[2]) or {}
    content = (release.get("markers") or {}).get(flag("-p"))
    if content is None:
        sys.stderr.write("gh: release asset not found (HTTP 404)\n"); sys.exit(1)
    sys.stdout.write(json.dumps(content))
else:
    sys.exit(9)
'''


def tag_asset(platform, key):
    kind, asset_fmt = ASSETS[platform]
    return f"{kind}-{key[:12]}", asset_fmt.format(k=key[:12])


class TablesCompleteTest(unittest.TestCase):
    def setUp(self):
        self.tmp = pathlib.Path(tempfile.mkdtemp(prefix="tables-complete-test-"))
        write(self.tmp / "bin/gh", FAKE_GH, 0o755)
        self.releases = {}
        self.checkout = self.build_checkout()

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def build_checkout(self, *, keys=None, tables=None, win_pin=None):
        keys = {**UNPINNED, **(keys or {})}
        tables = tables or {}
        root = self.tmp / "repo"
        write(root / "engine/engine-key.sh", FAKE_ENGINE_KEY, 0o755)
        for family, key in keys.items():
            write(root / "keys" / family, key + "\n")
        for platform, path in TABLE_PATHS.items():
            lines = "".join(f"{key}\tengine-{key[:12]}\t{SHAS.get(platform, '9' * 64)}\n" for key in tables.get(platform, []))
            write(root / path, "# header\n" + lines)
        write(root / WINDOWS_PIN_PATH, json.dumps({"key": win_pin or "0f" * 20}))
        return root

    def release(self, platform, *, key=None, sha=None, marker_sha=None, missing_marker=False, no_digest=False):
        key = key or KEYS[platform]
        sha = sha or SHAS[platform]
        tag, asset = tag_asset(platform, key)
        marker = f"{asset}.published.json"
        entry = self.releases.setdefault(tag, {"release": {"assets": [], "prerelease": True, "draft": False}, "markers": {}})
        entry["release"]["assets"].append({"name": asset, "state": "uploaded", "size": 10,
                                           "digest": "" if no_digest else f"sha256:{sha}"})
        if not missing_marker:
            entry["release"]["assets"].append({"name": marker, "state": "uploaded", "size": 10, "digest": f"sha256:{'c' * 64}"})
            entry["markers"][marker] = {"sha256": sha if marker_sha is None else marker_sha}

    def rows(self, platforms, overrides=None):
        overrides = overrides or {}
        out = {}
        for platform in platforms:
            if platform in overrides:
                out[f"row-{platform}"] = overrides[platform]
                continue
            tag, _ = tag_asset(platform, KEYS[platform])
            out[f"row-{platform}"] = f"{KEYS[platform]}\t{tag}\t{SHAS[platform]}"
        return out

    def run_gate(self, rows, *wanted, env_extra=None):
        write(self.tmp / "gh/releases.json", json.dumps(self.releases))
        env = dict(os.environ, PATH=f"{self.tmp}/bin:{os.environ['PATH']}", GITHUB_REPOSITORY="o/r",
                   GH_FIXTURE=str(self.tmp / "gh"), GH_TOKEN="fixture", GH_RETRY_NO_SLEEP="1")
        if env_extra:
            env.update(env_extra)
        argv = ["python3", "-I", str(SCRIPT), "--rows-json", json.dumps({"job": rows}), "--checkout", str(self.checkout)]
        for group in wanted:
            argv += ["--wanted", json.dumps(group)]
        return subprocess.run(argv, env=env, capture_output=True, text=True)

    def test_a_complete_run_with_all_six_rows_sha_verified_opens(self):
        for platform in KEYS:
            self.release(platform)
        result = self.run_gate(self.rows(KEYS), ["linux-x64", "win-x64", "linux-arm64"], ["mac-arm64", "win-arm64", "mac-x64"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("every row is SHA-verified", result.stdout)

    def test_a_built_platform_with_no_row_defers_and_opens_nothing(self):
        for platform in ("mac-arm64", "mac-x64", "linux-x64", "linux-arm64"):
            self.release(platform)
        result = self.run_gate(self.rows(["mac-arm64", "mac-x64", "linux-x64", "linux-arm64"]),
                               ["linux-x64", "win-x64", "linux-arm64"], ["mac-arm64", "win-arm64", "mac-x64"])
        self.assertEqual(result.returncode, 3, result.stdout + result.stderr)
        self.assertIn("win-x64", result.stdout)
        self.assertIn("win-arm64", result.stdout)
        self.assertIn("deferring", result.stdout)

    def test_a_built_platform_with_no_row_already_pinned_on_main_does_not_block_the_others(self):
        for platform in ("mac-arm64", "mac-x64", "linux-x64", "linux-arm64"):
            self.release(platform)
        self.checkout = self.build_checkout(keys={"win": "c1" * 20}, win_pin="c1" * 20)
        result = self.run_gate(self.rows(["mac-arm64", "mac-x64", "linux-x64", "linux-arm64"]),
                               ["linux-x64", "win-x64", "linux-arm64"], ["mac-arm64", "win-arm64", "mac-x64"])
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("every row is SHA-verified", result.stdout)

    def test_a_row_whose_publish_is_unfinished_defers(self):
        self.release("linux-x64", missing_marker=True)
        result = self.run_gate(self.rows(["linux-x64"]), ["linux-x64"])
        self.assertEqual(result.returncode, 3, result.stdout + result.stderr)
        self.assertIn("has no finished", result.stdout)

    def test_a_row_whose_release_is_gone_defers(self):
        result = self.run_gate(self.rows(["linux-x64"]), ["linux-x64"])
        self.assertEqual(result.returncode, 3, result.stdout + result.stderr)

    def test_an_unverifiable_github_error_fails_rather_than_defers(self):
        result = self.run_gate(self.rows(["linux-x64"]), ["linux-x64"],
                               env_extra={"GH_FAKE_STATUS": "500 Internal Server Error"})
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("could not reach GitHub", result.stderr)

    def test_a_row_sha_the_published_json_contradicts_fails(self):
        self.release("linux-x64")
        row = f"{KEYS['linux-x64']}\tengine-{KEYS['linux-x64'][:12]}\t{'e' * 64}"
        result = self.run_gate(self.rows(["linux-x64"], overrides={"linux-x64": row}), ["linux-x64"])
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("::error::", result.stderr)
        self.assertIn("refusing to open an inconsistent tables PR", result.stderr)

    def test_a_release_whose_digest_and_marker_disagree_fails(self):
        self.release("linux-x64", marker_sha="f" * 64)
        result = self.run_gate(self.rows(["linux-x64"]), ["linux-x64"])
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("check it by hand", result.stderr)

    def test_a_row_tag_that_does_not_match_its_key_fails(self):
        row = f"{KEYS['linux-x64']}\twindows-engine-{KEYS['linux-x64'][:12]}\t{SHAS['linux-x64']}"
        result = self.run_gate(self.rows(["linux-x64"], overrides={"linux-x64": row}), ["linux-x64"])
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("belongs to engine-", result.stderr)

    def test_an_asset_without_a_digest_fails(self):
        self.release("linux-x64", no_digest=True)
        result = self.run_gate(self.rows(["linux-x64"]), ["linux-x64"])
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("without a SHA-256 digest", result.stderr)

    def test_reused_rows_with_no_built_platforms_are_verified_and_open(self):
        self.release("mac-arm64")
        result = self.run_gate(self.rows(["mac-arm64"]), [], [])
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_malformed_row_fails(self):
        result = self.run_gate({"row-linux-x64": "not-a-row"}, ["linux-x64"])
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("malformed", result.stderr)


class TablesJobWiringTest(unittest.TestCase):
    def test_the_tables_job_gates_commit_tables_on_the_completeness_check(self):
        text = WORKFLOW.read_text()
        tables = text.split("\n  tables:\n", 1)[1]
        self.assertIn("tables_complete.py --rows-json", tables)
        self.assertIn("BUILD: ${{ needs.plan.outputs.build }}", tables)
        self.assertIn("MACRUNNER: ${{ needs.plan.outputs.macrunner }}", tables)
        self.assertIn('--wanted "$BUILD" --wanted "$MACRUNNER"', tables)
        self.assertIn('0) echo "open=true"', tables)
        self.assertIn('3) echo "open=false"', tables)
        self.assertIn('*) exit "$code"', tables)
        gate = tables.index("tables_complete.py")
        guard = tables.index("steps.ready.outputs.open == 'true'")
        commit = tables.index("commit-tables.sh --rows-json")
        self.assertLess(gate, guard, "the completeness check must run before commit-tables is gated")
        self.assertLess(guard, commit, "commit-tables must run only when the completeness check says to open")
        self.assertLess(tables.index('0) echo "open=true"'), guard, "exit 0 must open and exit 3 must defer before the gate guard")


def write(path, text, mode=0o644):
    path = pathlib.Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    os.chmod(path, mode)
    return path


if __name__ == "__main__":
    unittest.main()
