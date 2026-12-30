import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
STUBS = TESTS / "passwords_replace"
SOURCE = ROOT / "ac_passwords_replace.cc"


class PasswordsReplaceTests(unittest.TestCase):
    def run_scenarios(self, windows):
        with tempfile.TemporaryDirectory(prefix="ardia-passwords-replace-") as directory:
            build = pathlib.Path(directory) / "build"
            build.mkdir()
            (build / "build_config.h").write_text(
                "#pragma once\n"
                "#define BUILDFLAG(flag) (BUILDFLAG_INTERNAL_##flag())\n"
                f"#define BUILDFLAG_INTERNAL_IS_WIN() ({int(windows)})\n"
            )
            executable = pathlib.Path(directory) / "replace"
            compiled = subprocess.run([
                "clang++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-Wno-missing-field-initializers", "-g",
                "-fsanitize=address,undefined", "-fno-omit-frame-pointer",
                "-I", directory, "-I", str(STUBS), "-I", str(ROOT.parents[2]),
                str(SOURCE), str(STUBS / "scenarios.cc"), "-o", str(executable),
            ], capture_output=True, text=True, timeout=180)
            self.assertEqual(compiled.returncode, 0, compiled.stderr)
            result = subprocess.run([str(executable)], capture_output=True, text=True, timeout=60)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("passwords replace scenarios passed", result.stdout)

    @unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
    def test_replace_changes_only_the_exact_profile_login(self):
        self.run_scenarios(windows=False)

    @unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
    def test_windows_writes_synced_passwords_with_its_default_features(self):
        self.run_scenarios(windows=True)

    def test_replace_reaches_only_the_password_stores(self):
        text = SOURCE.read_text()
        self.assertIn("ProfilePasswordStoreFactory::GetForProfile", text)
        self.assertIn("AccountPasswordStoreFactory::GetForProfile", text)
        for other in ("PasswordsPrivateDelegate", "SavedPasswordsPresenter",
                      "ChangeCredential", "AddPassword(", "Reauth"):
            self.assertNotIn(other, text)
        self.assertRegex(text, r"AC_PROFILE_CALL\(ac_passwords_replace, ardia::Sensitive\{")
        passwords = (ROOT / "ac_passwords.cc").read_text()
        self.assertNotIn("ac_passwords_replace", passwords)
        self.assertEqual(len(re.findall(r"^AC_PROFILE_CALL\(ac_passwords_replace\b", text, re.M)), 1)

    def test_one_place_decides_whether_password_reads_can_be_partial(self):
        readers = sorted(
            path.name for path in ROOT.rglob("*")
            if path.suffix in (".cc", ".h", ".mm") and TESTS not in path.parents
            and "kSkipUndecryptablePasswords" in path.read_text()
        )
        self.assertEqual(
            readers, ["ac_password_login_revision.h"],
            "ask ardia::PasswordReadsCanBePartial() instead of the Chromium feature: "
            "Windows reads whole lists with the feature on",
        )


if __name__ == "__main__":
    unittest.main()
