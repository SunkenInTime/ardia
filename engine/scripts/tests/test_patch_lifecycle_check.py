#!/usr/bin/env python3
import contextlib
import importlib.util
import io
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "scripts/lib"))
import scratch_git  # noqa: E402, F401

SPEC = importlib.util.spec_from_file_location("patch_lifecycle_check", HERE.parent / "patch-lifecycle-check.py")
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

CORE = {"class": "permanent-core", "area": "privacy", "why": "a"}
WINDOWING = {"class": "retire-phase-4", "group": "wayland", "why": "a", "gate": "b"}


class PatchLifecycleCheck(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name)
        self.series(["chromium a.patch", "chromium b.patch linux", "layer engine/chromium"], ["chromium w.patch"])
        self.patches = {"a.patch": dict(CORE), "b.patch": dict(WINDOWING), "w.patch": dict(CORE)}

    def write(self, path, text):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def series(self, shared, windows):
        self.write("engine/patches/series", "# note\n" + "\n".join(shared) + "\n")
        self.write("engine/windows/series-win", "\n".join(windows) + "\n")

    def run_check(self, *argv, text=None):
        self.write(check.MANIFEST, text if text is not None else json.dumps({"patches": self.patches}))
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = check.main(list(argv), root=self.root)
        return code, out.getvalue() + err.getvalue()

    def assert_refused(self, message, *argv, text=None):
        code, output = self.run_check(*argv, text=text)
        self.assertEqual(code, 1, output)
        self.assertIn(message, output)

    def commit(self):
        self.run_check()
        git = ["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@example.com"]
        for command in (["init", "-q"], ["add", "."], ["commit", "-qm", "base"]):
            subprocess.run([*git, *command], check=True, capture_output=True)

    def add_windowing(self, **fields):
        self.series(["chromium a.patch", "chromium b.patch linux", "chromium c.patch"], ["chromium w.patch"])
        self.patches["c.patch"] = {**WINDOWING, **fields}

    def test_a_complete_manifest_passes(self):
        self.assertEqual(self.run_check(), (0, "OK: 3 patches classified, 1 retire-phase-4\n"))

    def test_an_unclassified_patch_in_either_series_fails(self):
        for name in ("a.patch", "w.patch"):
            with self.subTest(name):
                entry = self.patches.pop(name)
                self.assert_refused(f"{name}: not classified")
                self.patches[name] = entry

    def test_a_retired_patch_still_in_the_manifest_fails(self):
        self.series(["chromium a.patch"], ["chromium w.patch"])
        self.assert_refused("b.patch: in spec/engine/patch-lifecycle.json but in no series")

    def test_a_commented_out_patch_counts_as_retired(self):
        self.series(["chromium a.patch", "# chromium b.patch linux"], ["chromium w.patch"])
        self.assert_refused("b.patch: in spec/engine/patch-lifecycle.json but in no series")

    def test_a_series_line_with_an_unknown_os_fails(self):
        self.series(["chromium a.patch linx", "chromium b.patch linux"], ["chromium w.patch"])
        self.assert_refused("engine/patches/series:2: unknown OS linx")

    def test_a_patch_name_used_twice_in_the_series_files_fails(self):
        for shared, windows in ((["a.patch", "b.patch", "a.patch"], ["w.patch"]), (["a.patch", "b.patch"], ["w.patch", "a.patch"])):
            with self.subTest(windows=windows):
                self.series([f"chromium {name}" for name in shared], [f"chromium {name}" for name in windows])
                self.assert_refused("a.patch is already in a series")

    def test_invalid_entries_fail(self):
        cases = {
            "class must be one of": {"class": "later", "why": "a"},
            "class must be": {"class": ["permanent-core"], "why": "a"},
            "retire-phase-4 needs gate": {"class": "retire-phase-4", "group": "wayland", "why": "a"},
            "permanent-core takes no override": {**CORE, "override": "#1: a"},
            "why is empty": {**CORE, "why": " "},
            "issue is empty or malformed": {"class": "retire-now-candidate", "issue": "soon", "why": "a"},
            "upstream is empty or malformed": {"class": "upstream-candidate", "upstream": "webkit", "why": "a"},
            "override is empty or malformed": {**WINDOWING, "override": "because"},
        }
        for message, entry in cases.items():
            with self.subTest(message):
                self.patches["a.patch"] = entry
                self.assert_refused(message)

    def test_a_patch_listed_twice_fails(self):
        entry = json.dumps(CORE)
        self.assert_refused("listed twice: a.patch", text=f'{{"patches": {{"a.patch": {entry}, "a.patch": {entry}}}}}')

    def test_a_manifest_of_another_shape_fails(self):
        for text in ("[]", "{}", '{"patches": {"a.patch": "permanent-core"}}', "{"):
            with self.subTest(text):
                self.assert_refused("spec/engine/patch-lifecycle.json: ", text=text)

    def test_windowing_patches_cannot_grow(self):
        self.commit()
        self.add_windowing()
        self.assert_refused("retire-phase-4 grew from 1 to 2: c.patch", "--base", "HEAD")

    def test_moving_a_patch_into_the_windowing_class_counts_as_growth(self):
        self.commit()
        self.patches["a.patch"] = dict(WINDOWING)
        self.assert_refused("retire-phase-4 grew from 1 to 2: a.patch", "--base", "HEAD")

    def test_an_override_allows_only_its_own_patch(self):
        self.commit()
        self.add_windowing(override="#12: a crash no shell change can fix")
        self.assertEqual(self.run_check("--base", "HEAD")[0], 0)
        self.patches["a.patch"] = dict(WINDOWING)
        self.assert_refused("grew from 1 to 3: a.patch", "--base", "HEAD")

    def test_a_swap_and_an_override_can_be_combined_but_one_more_fails(self):
        self.commit()
        self.series(["chromium a.patch", "chromium c.patch", "chromium d.patch"], ["chromium w.patch"])
        del self.patches["b.patch"]
        self.patches["c.patch"] = dict(WINDOWING)
        self.patches["d.patch"] = {**WINDOWING, "override": "#12: a crash no shell change can fix"}
        self.assertEqual(self.run_check("--base", "HEAD")[0], 0)
        self.patches["a.patch"] = dict(WINDOWING)
        self.assert_refused("grew from 1 to 3: a.patch, c.patch", "--base", "HEAD")

    def test_shrinking_and_replacing_pass(self):
        self.commit()
        self.series(["chromium a.patch", "chromium c.patch"], ["chromium w.patch"])
        del self.patches["b.patch"]
        self.patches["c.patch"] = dict(WINDOWING)
        self.assertEqual(self.run_check("--base", "HEAD")[0], 0)
        self.patches["c.patch"] = dict(CORE)
        self.assertEqual(self.run_check("--base", "HEAD")[0], 0)

    def test_a_base_without_a_manifest_passes_and_an_unknown_base_fails(self):
        self.commit()
        git = ["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@example.com"]
        subprocess.run([*git, "rm", "-q", "--cached", check.MANIFEST], check=True, capture_output=True)
        subprocess.run([*git, "commit", "-qm", "no manifest"], check=True, capture_output=True)
        self.assertEqual(self.run_check("--base", "HEAD")[0], 0)
        self.assert_refused("can't read missing", "--base", "missing")

    def test_the_report_counts_each_os_and_names_the_files(self):
        self.write("engine/patches/b.patch", "--- a/ui/ozone/x.cc\n+++ b/ui/ozone/x.cc\n--- a/ui/old.cc\n+++ /dev/null\n"
                   "--- a/ui/a b.cc\t\n+++ b/ui/a b.cc\t\n")
        code, output = self.run_check("--report")
        self.assertEqual(code, 0, output)
        self.assertIn("| `permanent-core` | 2 | 1 | 1 | 2 |", output)
        self.assertIn("| `b.patch` | wayland | linux | `ui/ozone/x.cc`, `ui/old.cc`, `ui/a b.cc` |", output)


if __name__ == "__main__":
    unittest.main()
