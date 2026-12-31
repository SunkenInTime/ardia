#!/usr/bin/env python3
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

REPO = pathlib.Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO / 'scripts/lib'))
import scratch_git  # noqa: E402, F401

WORKFLOW = (REPO / '.github/workflows/_os-linux.yml').read_text()

MANIFESTS = ('Cargo.toml',)
BINARIES = ('app-host',)


def step_command(name):
    step = WORKFLOW.split(f'      - name: {name}\n', 1)[1].split('\n      - ', 1)[0]
    return textwrap.dedent(step.split('run: |-\n', 1)[1])


def in_tree_crates(names):
    packages = {}
    for manifest in MANIFESTS:
        listed = subprocess.run(['cargo', 'metadata', '--locked', '--format-version', '1', '--no-deps', '--manifest-path', str(REPO / manifest)],
                                check=True, capture_output=True, text=True)
        for package in json.loads(listed.stdout)['packages']:
            packages[package['name']] = package
    seen = set()
    pending = list(names)
    while pending:
        name = pending.pop()
        if name in seen or name not in packages:
            continue
        seen.add(name)
        pending.extend(dep['name'] for dep in packages[name]['dependencies'] if dep.get('path'))
    return sorted(pathlib.Path(packages[name]['manifest_path']).parent.relative_to(REPO).as_posix() for name in seen)


class LinuxWorkflowPathTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which('ostree'), 'needs ostree')
    def test_flatpak_cache_keeps_the_zypak_checkout_and_drops_browser_objects(self):
        with tempfile.TemporaryDirectory() as scratch:
            home = pathlib.Path(scratch)
            state = home / '.cache/ardia-flatpak-state'
            flatpak = home / '.local/share/flatpak'
            tree = home / 'tree'
            disposable = [state / name for name in ('rofiles', 'downloads', 'ccache', 'manifest')] + [flatpak / 'repo/tmp/staging']
            keep = [state / 'git', state / 'checksums', flatpak / 'runtime', flatpak / 'app']
            for directory in disposable + keep + [tree]:
                directory.mkdir(parents=True)
                (directory / 'data').write_text('cached')

            def ostree(*args):
                return subprocess.check_output(['ostree', f'--repo={state / "cache"}', *args], stderr=subprocess.PIPE, text=True).strip()

            ostree('init', '--mode=bare-user-only')
            branch = 'aarch64-dev.ardia.Ardia.json'
            commits = {}
            for stage in ('init', 'build-zypak', 'build-ardia', 'cleanup', 'finish', 'screenshots'):
                (tree / stage).write_text(stage)
                commits[stage] = ostree('commit', f'--branch={branch}/{stage}', f'--subject={stage}', f'--tree=dir={tree}')
            browser = ostree('ls', '-C', f'{branch}/build-ardia', '/build-ardia').split()[-2]
            ostree('show', browser)
            env = dict(os.environ, HOME=scratch, GITHUB_ACTIONS='true')
            subprocess.run([REPO / 'scripts/build/linux/prune-flatpak-cache.sh'], env=env, check=True)
            self.assertEqual(set(ostree('refs').splitlines()), {f'{branch}/init', f'{branch}/build-zypak'})
            for stage in ('init', 'build-zypak'):
                self.assertEqual(ostree('rev-parse', f'{branch}/{stage}'), commits[stage])
            self.assertEqual(ostree('cat', f'{branch}/build-zypak', '/build-zypak'), 'build-zypak')
            for obj in (browser, commits['build-ardia']):
                with self.assertRaises(subprocess.CalledProcessError):
                    ostree('show', obj)
            ostree('fsck')
            for directory in keep:
                self.assertEqual((directory / 'data').read_text(), 'cached')
            for directory in disposable:
                self.assertFalse(directory.exists())

    def test_linux_uses_checked_out_sources_and_only_main_writes_the_shared_cache(self):
        build = WORKFLOW.split('\n  build:\n')[1].split('\n  package:\n')[0]
        self.assertIn('uses: actions/checkout@', build)
        self.assertIn('persist-credentials: false', build)
        self.assertNotIn('index-pack', build)
        save, = (step for step in build.split('\n      - ') if 'actions/rust-cache-save' in step)
        self.assertIn("if: github.ref == 'refs/heads/main' && github.event_name != 'pull_request'", save)

    def test_packaging_requires_every_format_before_signing(self):
        command = step_command('Package deb, rpm, Flatpak, AppImage and archive')
        self.assertLess(WORKFLOW.index(command.splitlines()[0]), WORKFLOW.index('name: Sign RPM repository'))
        for missing in ('deb', 'rpm', 'flatpak', 'AppImage', 'tar.xz', ''):
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                scripts = root / 'scripts/build/linux'
                scripts.mkdir(parents=True)
                (root / 'bins').mkdir()
                (root / 'bins/ardia-update-verify').touch()
                for name in ('apt-install.sh', 'release.sh'):
                    path = scripts / name
                    path.write_text('#!/bin/sh\nexit 0\n')
                    path.chmod(0o755)
                out = root / 'linux'
                out.mkdir()
                for ext in ('deb', 'rpm', 'flatpak', 'AppImage', 'tar.xz'):
                    if ext != missing:
                        (out / f'Ardia-1.0.0-linux-arm64.{ext}').write_bytes(b'x')
                env = dict(os.environ, RUNNER_TEMP=scratch, CPU='arm64', VERSION='1.0.0', UBO='ubo', ENGINE='engine')
                result = subprocess.run(['bash', '-euc', 'node() { :; }\n' + command], cwd=root, env=env,
                                        capture_output=True, text=True, timeout=5)
                self.assertEqual(result.returncode, int(bool(missing)), result.stderr)

    def test_release_installs_the_packaging_tools_before_use(self):
        command = step_command('Package deb, rpm, Flatpak, AppImage and archive')
        install, = (line for line in command.splitlines() if 'apt-install.sh' in line)
        for package in ('rpm', 'createrepo-c', 'gnupg', 'flatpak', 'flatpak-builder', 'ostree', 'squashfs-tools', 'zsync'):
            self.assertIn(package, install.split())
        self.assertLess(command.index(install), command.index('scripts/build/linux/release.sh'))

    def test_release_installs_the_smoke_runtime_packages_before_testing(self):
        test_job = WORKFLOW.split('\n  test:\n', 1)[1]
        step = test_job.split('      - name: Install Linux smoke runtime packages\n', 1)[1].split('\n      - ', 1)[0]
        self.assertIn("if: inputs.mode == 'release'", step)
        self.assertNotIn('matrix.cpu', step)
        command = step_command('Install Linux smoke runtime packages')
        install, = (line.strip() for line in command.splitlines() if line.strip().startswith('scripts/build/linux/apt-install.sh '))
        for package in (
            'xvfb', 'xauth', 'x11-utils', 'libxtst6', 'libgbm1', 'libvulkan1', 'mesa-vulkan-drivers',
            'libegl1', 'libgl1', 'libgl1-mesa-dri', 'libxcb-xinput0', 'libxcb-xkb1', 'libxkbcommon-x11-0',
            'libgtk-3-0t64', 'libsecret-1-0', 'libasound2t64', 'bubblewrap', 'gdb',
        ):
            self.assertIn(package, install.split())
        self.assertLess(
            test_job.index('name: Install Linux smoke runtime packages'),
            test_job.index('name: Verify packages, install and smoke test'),
        )

    @unittest.skipUnless(shutil.which('cargo') or os.environ.get('CI'), 'needs cargo')
    def test_every_in_tree_crate_the_linux_binaries_build_from_triggers_the_linux_workflow(self):
        ci = (REPO / '.github/workflows/ci.yml').read_text()
        self.assertIn('run: node scripts/ci/plan.mjs', ci)
        linux = ci.split('\n  linux:\n')[1].split('\n\n')[0]
        self.assertIn("needs.gate.outputs.linux == 'true'", linux)
        self.assertIn('uses: ./.github/workflows/_os-linux.yml', linux)
        crates = in_tree_crates(BINARIES)
        self.assertIn('crates/app-host', crates)
        probe = """import { plan } from './scripts/ci/plan.mjs';
            console.log(JSON.stringify(process.argv.slice(1).filter(path => !plan([path + '/Cargo.toml']).linux)));"""
        missed = subprocess.check_output(['node', '--input-type=module', '-e', probe, *crates], cwd=REPO, text=True)
        self.assertEqual(json.loads(missed), [])

    def test_only_versioned_builds_use_the_release_profile(self):
        command = step_command('Build the app and static update verifier')
        for mode, version, expected_version in (('ci', '', '0.2.55-nightly.1'), ('release', '1.0.0', '1.0.0')):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                (root / 'version.env').write_text('ARDIA_VERSION=0.2.55-nightly.1\n')
                script = root / 'scripts/ci/desktop.sh'
                script.parent.mkdir(parents=True)
                script.write_text('#!/bin/sh\necho "${ARDIA_RELEASE_VERSION:-} $*" > calls\necho lib\n')
                script.chmod(0o755)
                verify = root / 'scripts/build/linux/update-verify.sh'
                verify.parent.mkdir(parents=True)
                verify.write_text('#!/bin/sh\necho verifier\n')
                verify.chmod(0o755)
                for name in ('lib', 'lib.debug', 'verifier'):
                    (root / name).touch()
                env = dict(os.environ, CPU='x64', MODE=mode, VERSION=version, ARDIA_RELEASE_VERSION='')
                subprocess.run(['bash', '-euc', command], cwd=root, env=env, check=True, timeout=5)
                native = ' --native' if mode == 'ci' else ''
                self.assertEqual((root / 'calls').read_text(), f'{expected_version} linux-build app-lib --cpu x64{native}\n')

    def test_native_lanes_partition_the_default_release_formats_and_provenance(self):
        script = (REPO / 'scripts/build/linux/release.sh').read_text()
        select = script[script.index('builds_lane()'):script.index('pkg_pid=""')]
        provenance = script[script.index('write_provenance()'):script.index('\nif [ "$skip_smoke" = 0 ]')]
        fixture = """
            out=. version=1.0.0 channel=stable cpu=x64 dirty= exact=1 head_key=k engine=/engine app_lib=app
            package_name=tar.xz deb_name=deb rpm_name=rpm appimage_name=AppImage srcpkg_name=arch cli_name=cli
            flatpak_built=1 defer_flatpak_repo=external rpm_dropped= cli_args=(--cli cli) symbols_name=symbols symbols_dropped=
            git() { echo commit; }
            sha256sum() { echo abc; }
            python3() { echo 'plugin cli pinned'; }
            for file in tar.xz deb rpm AppImage arch cli symbols; do echo abc > "$file.sha256"; done
        """
        for lane, flags, rows in (
            ('tar', ['--destination', './tar.xz'], ['package', 'flatpak', 'arch', 'symbols']),
            ('deb', ['--deb', './deb'], ['deb']),
            ('rpm', [], ['rpm']),
            ('appimage', ['--appimage', './AppImage'], ['appimage']),
            ('all', ['--destination', './tar.xz', '--deb', './deb', '--appimage', './AppImage'],
             ['package', 'deb', 'rpm', 'appimage', 'flatpak', 'arch', 'symbols']),
        ):
            with self.subTest(lane=lane), tempfile.TemporaryDirectory() as scratch:
                command = fixture + select + 'echo "${formats[@]:-}"\n' + provenance
                result = subprocess.run(['bash', '-euc', command], cwd=scratch, env=dict(os.environ, lane=lane),
                                        capture_output=True, text=True, check=True, timeout=5)
                self.assertEqual(result.stdout.split(), flags)
                lines = (pathlib.Path(scratch) / 'provenance.txt').read_text().splitlines()
                self.assertEqual([line.split()[0] for line in lines[6:]], rows + ['cli'])

    def test_only_native_ci_packages_skip_the_glibc_baseline(self):
        step, = (step for step in WORKFLOW.split('\n      - ') if '--allow-host-glibc' in step)
        self.assertIn("if: inputs.mode == 'ci' && matrix.cpu == 'x64'", step)
        self.assertIn('--stage-only', step)
        for script in ('release.sh', 'release-assets.sh', 'update-helper-test.sh', 'build.sh'):
            self.assertNotIn('--allow-host-glibc', (REPO / 'scripts/build/linux' / script).read_text(), script)


if __name__ == '__main__':
    unittest.main()
