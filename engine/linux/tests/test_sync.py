import os
import pathlib
import secrets
import shutil
import subprocess
import tempfile
import unittest

from support import core_rs_flags, ROOT, REPO, LINUX

SEALED = REPO / 'crates/sync-vectors/tests/fixtures/sealed-0.2.32.b64'
WORDLIST = REPO / 'crates/sync-core/src/wordlist.rs'
HELPERS = ['ac_linux_sync.cc', 'ac_linux_sync_keys.cc', 'ac_linux_sync_json.cc', 'ac_linux_sync_vault.cc',
           'ac_linux_sync_keystore.cc', 'ac_linux_credentials.cc']


def build(test, directory, name, fixture):
    compiler = shutil.which('clang++') or shutil.which('c++')
    if compiler is None:
        test.skipTest('C++ compiler is unavailable')
    executable = pathlib.Path(directory) / name
    includes, core = core_rs_flags(test, directory)
    flags = ['-Wl,--wrap=readdir'] if fixture == 'sync_scenarios.cc' else []
    compiled = subprocess.run([
        compiler, '-std=c++20', '-Wall', '-Wextra', '-Werror', '-g', '-fsanitize=address,undefined',
        '-fno-omit-frame-pointer', '-I', str(ROOT / 'src'), '-I', str(ROOT.parent / 'desktop' / 'src'), *includes, *[str(LINUX / source) for source in HELPERS],
        str(ROOT / 'tests/fixtures' / fixture), '-o', str(executable), *core, '-ldl', *flags,
    ], capture_output=True, text=True, timeout=300)
    test.assertEqual(compiled.returncode, 0, compiled.stderr)
    return executable


def run(test, command, env=None, timeout=120):
    result = subprocess.run([str(part) for part in command], capture_output=True, text=True, timeout=timeout,
                            env={**os.environ, **(env or {})})
    test.assertEqual(result.returncode, 0, result.stdout + result.stderr)
    return result.stdout


class SyncHelperTests(unittest.TestCase):
    def test_crypto_vault_keystore_core_and_cross_format_exchange(self):
        if shutil.which('node') is None:
            self.skipTest('node is unavailable')
        with tempfile.TemporaryDirectory(prefix='ardia-sync-') as directory:
            root = pathlib.Path(directory)
            for name in ['scratch', 'reference', 'linux']:
                (root / name).mkdir()
            run(self, ['node', ROOT / 'tests/sync_reference.mjs', 'generate', root / 'reference', WORDLIST])
            device = build(self, directory, 'sync_device_tool', 'sync_device_tool.cc')
            self.assertEqual(run(self, [device, root / 'scratch', root / 'linux', 'fixture']), '')
            scenarios = build(self, directory, 'sync_scenarios', 'sync_scenarios.cc')
            fixture_secret = secrets.token_hex(8)
            output = run(self, [scenarios, root / 'scratch', SEALED, root / 'reference', root / 'linux'],
                         env={'ARDIA_FIXTURE_SECRET': fixture_secret})
            self.assertIn('sync scenarios passed', output)
            self.assertIn('mac-vector chain gbcx4r55mk3rlaegbggknyx4ta scope nr4ncp5iyqzqgjn6ol4zksqtne', output)
            self.assertIn('cross-format reference files opened and Linux files written', output)
            verified = run(self, ['node', ROOT / 'tests/sync_reference.mjs', 'verify', root / 'linux'])
            self.assertIn('reference verified 2 Linux files and 1 passwords', verified)
            self.assertNotIn(fixture_secret, output)


if __name__ == '__main__':
    unittest.main()
