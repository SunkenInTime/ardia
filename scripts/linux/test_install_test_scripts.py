import hashlib
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import unittest

HERE = pathlib.Path(__file__).resolve().parent
HOST_TOOLS = ('awk', 'bash', 'cat', 'chmod', 'dirname', 'find', 'mkdir', 'mktemp', 'openssl', 'realpath', 'rm', 'sleep')
CONTAINER_ENGINE = '''#!{bash}
set -u
case "$1" in
  pull|network|rm|logs|image) exit 0 ;;
  commit) exit "${{COMMIT_RESULT:-0}}" ;;
  run) shift ;;
  *) exit 64 ;;
esac
declare -A mounts=()
work_dir=""
while [ $# -gt 0 ]; do
  case "$1" in
    -e)
      if [ "$2" = KEEP_APT_ARCHIVES=1 ]; then keep_archives=1; fi
      if [[ "$2" == CHECK=* ]]; then
        bash -n -c "${{2#CHECK=}}" || exit 2
        echo CHECK >> "$SCRIPTS_SEEN"
      fi
      shift 2 ;;
    -v)
      spec=$2
      host=${{spec%%:*}}
      rest=${{spec#*:}}
      guest=${{rest%%:*}}
      mounts[$guest]=$host
      if [ "$guest" = /install-test-deps.sh ] || [ "$guest" = /quit-hang-report.sh ]; then bash -n "$host" || exit 2; fi
      [ -z "${{MOUNTS_SEEN:-}}" ] || echo "$guest" >> "$MOUNTS_SEEN"
      if [ "$guest" = /work ]; then work_dir=$host; fi
      shift 2 ;;
    --name|--network|--network-alias) shift 2 ;;
    -d|--rm) shift ;;
    bash)
      if [ "$2" = -c ]; then
        bash -n -c "$3" || exit 2
        if [ -n "${{mounts[/pkg/ardia.deb]:-}}" ]; then
          if [ -n "${{mounts[/var/cache/apt/archives]:-}}" ]; then [ "${{keep_archives:-}}" = 1 ] || exit 64; fi
          echo "${{mounts[/var/cache/apt/archives]:-}}" > "$HOME/$image.cache"
          printf '%s' "$3" > "$HOME/$image.check"
        fi
        echo bash -c >> "$SCRIPTS_SEEN"
        if [ -n "$work_dir" ] && [[ "$3" == *test-repo-build.sh* ]]; then
          mkdir -p "$work_dir/served/good/v1.0.0" "$work_dir/served/older" "$work_dir/served/keys"
          printf '1.0.0\n' > "$work_dir/served/good/latest"
          : > "$work_dir/served/good/v1.0.0/Ardia-1.0.0-linux-x64.rpm"
          : > "$work_dir/served/older/Ardia-0.9.9-linux-x64.rpm"
          : > "$work_dir/served/ardia.asc"
          : > "$work_dir/served/keys/foreign.asc"
          if [ -n "${{mounts[/scripts]:-}}" ]; then
            bash -n "${{mounts[/scripts]}}/rpm/test-repo-build.sh" || exit 2
            echo test-repo-build.sh >> "$SCRIPTS_SEEN"
          fi
        fi
        exit 0
      fi
      if [ "$2" = /install-check.sh ]; then echo "$image" > "$HOME/test-image"; fi
      host_script=${{mounts[$2]:-}}
      [ -n "$host_script" ] || exit 64
      bash -n "$host_script" || exit 2
      echo "bash $2" >> "$SCRIPTS_SEEN"
      exit 0 ;;
    python3)
      echo python3 >> "$SCRIPTS_SEEN"
      exit 0 ;;
    *) image=$1; shift ;;
  esac
done
exit 64
'''
SCRIPTS = {
    'deb-install-test.sh': ('ardia.deb', ['bash -c'] * 2),
    'rpm-install-test.sh': ('ardia.rpm', ['bash -c'] * 2 + ['test-repo-build.sh'] + ['python3', 'bash /install-check.sh'] * 3),
    'flatpak-install-test.sh': ('ardia.flatpak', ['CHECK', 'bash -c'] * 2),
}


def add_timeout_tool(tools):
    found = shutil.which('timeout')
    if found:
        (tools / 'timeout').symlink_to(found)
        return
    (tools / 'timeout').write_text(f'#!{shutil.which("bash")}\nshift 3\nexec "$@"\n')
    (tools / 'timeout').chmod(0o755)


def run_with_stub_engine(script, package, root, repo=False, images=(), **env):
    tools = root / 'bin'
    tools.mkdir()
    for name in HOST_TOOLS:
        (tools / name).symlink_to(shutil.which(name))
    add_timeout_tool(tools)
    engine = tools / 'docker'
    engine.write_text(CONTAINER_ENGINE.format(bash=shutil.which('bash')))
    engine.chmod(0o755)
    if repo:
        (root / package / 'objects').mkdir(parents=True)
        (root / package / 'refs/heads/app/dev.ardia.Ardia/x86_64').mkdir(parents=True)
        (root / package / 'refs/heads/app/dev.ardia.Ardia/x86_64/stable').write_text('0' * 64 + '\n')
        (root / package / 'config').write_text('[core]\nmode=archive-z2\n')
    else:
        (root / package).write_bytes(b'stand-in')
    seen = root / 'seen'
    seen.write_text('')
    mounts = root / 'mounts'
    mounts.write_text('')
    result = subprocess.run(
        ['/usr/bin/env', 'bash', str(script), str(root / package), *images],
        cwd=root,
        env={'PATH': str(tools), 'HOME': str(root), 'SCRIPTS_SEEN': str(seen), 'MOUNTS_SEEN': str(mounts), **env},
        capture_output=True,
        text=True,
        timeout=60,
    )
    return result, seen.read_text().split('\n')[:-1], mounts.read_text().split('\n')[:-1]


def deb_check_function(name):
    with tempfile.TemporaryDirectory() as scratch:
        root = pathlib.Path(scratch)
        result, _, _ = run_with_stub_engine(HERE / 'deb-install-test.sh', 'ardia.deb', root)
        assert result.returncode == 0, result.stdout + result.stderr
        lines = (root / 'ubuntu:24.04.check').read_text().splitlines()
    start = next(i for i, line in enumerate(lines) if line.startswith(f'{name}() {{'))
    if lines[start].endswith('}'):
        return lines[start]
    end = next(i for i in range(start + 1, len(lines)) if lines[i] == '}')
    return '\n'.join(lines[start:end + 1])


def deb_alive(stat, vanish_on_read=False):
    with tempfile.TemporaryDirectory() as scratch:
        proc = pathlib.Path(scratch) / 'proc'
        if stat is not None:
            (proc / '2517').mkdir(parents=True)
            (proc / '2517/stat').write_text(stat)
        vanish = 'rm -f "$VANISH"; ' if vanish_on_read else ''
        script = '\n'.join([
            'set -euo pipefail',
            deb_check_function('alive').replace('/proc/', f'{proc}/'),
            f'cat() {{ {vanish}command cat "$@"; }}',
            f'cut() {{ {vanish}command cut "$@"; }}',
            'if alive 2517; then echo alive; else echo dead; fi',
        ])
        result = subprocess.run([shutil.which('bash'), '-c', script], env={'PATH': os.environ['PATH'], 'VANISH': str(proc / '2517/stat')},
                                capture_output=True, text=True, timeout=30)
        assert result.returncode == 0, result.stdout + result.stderr
        return result.stdout.strip()


MISSING_TOOLS = [name for name in HOST_TOOLS if shutil.which(name) is None]
TOOLS_REQUIRED = os.environ.get('ARDIA_REQUIRE_HOST_TOOLS') == '1'


@unittest.skipIf(MISSING_TOOLS and not TOOLS_REQUIRED, f'no {", ".join(MISSING_TOOLS)} on this host')
class InstallTestScriptTests(unittest.TestCase):
    def setUp(self):
        self.assertEqual(MISSING_TOOLS, [], 'ARDIA_REQUIRE_HOST_TOOLS=1 but the host lacks these tools')

    def test_dnf_cache_only_install_and_mirror_fallback(self):
        command = '''
source "$1" rpm
dnf() {
  echo "$*" >> calls
  if [ "$1" = --cacheonly ]; then return "$offline"; fi
  return "$online"
}
install findutils
install which
'''
        for hit, offline, online, modes in (
            ('true', 0, 1, ['--cacheonly', '--cacheonly']),
            ('true', 1, 0, ['--cacheonly', '--refresh', 'online']),
            ('true', 1, 42, ['--cacheonly', '--refresh']),
            ('false', 1, 0, ['online', 'online']),
        ):
            with self.subTest(hit=hit, offline=offline, online=online), tempfile.TemporaryDirectory() as scratch:
                env = dict(PATH=scratch, ARDIA_TOOLS_READY='1', ARDIA_DNF_CACHE_HIT=hit, offline=str(offline), online=str(online))
                result = subprocess.run([shutil.which('bash'), '-c', command, 'test', HERE / 'install-test-deps.sh'],
                                        cwd=scratch, env=env, capture_output=True, text=True)
                self.assertEqual(result.returncode, 42 if online == 42 else 0, result.stderr)
                calls = (pathlib.Path(scratch) / 'calls').read_text().splitlines()
                self.assertEqual([next((arg for arg in line.split() if arg in ('--cacheonly', '--refresh')), 'online')
                                  for line in calls], modes)
                for line in calls:
                    self.assertIn('--setopt=tsflags=nodocs', line)
                    self.assertIn('--setopt=keepcache=True', line)
                    self.assertIn('--setopt=install_weak_deps=False', line)
                    self.assertIn('--setopt=max_parallel_downloads=20', line)
                    self.assertIn('--setopt=timeout=10', line)
                    self.assertIn('--setopt=minrate=16384', line)
                    self.assertTrue(line.endswith((' install findutils', ' install which')))

    def run_install(self, scratch, stubs, *packages, **env):
        command = stubs + """
source "$1" rpm
eval "${after:-}"
sleep() { echo "sleep $1" >> calls; SECONDS=$((SECONDS + $1 + ${slow:-0})); }
status=0
install "${@:2}" || status=$?
echo "status=$status failure=$install_failure"
"""
        result = subprocess.run([shutil.which('bash'), '-c', command, 'test', HERE / 'install-test-deps.sh', *packages],
                                cwd=scratch, env=dict(PATH=scratch, ARDIA_TOOLS_READY='1', **env), capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = pathlib.Path(scratch) / 'calls'
        return result.stdout, calls.read_text().splitlines() if calls.exists() else []

    def test_dnf_retries_only_failed_downloads(self):
        dnf = """
dnf() {
  local count=0
  [ ! -f count ] || count=$(<count)
  echo $((count + 1)) > count
  echo "$*" >> calls
  (( count >= failures )) && return 0
  echo "$message" >&2
  return 1
}
"""
        curl_23 = ('Failed to download metadata (metalink: "https://mirrors.fedoraproject.org/metalink?repo=fedora-43&arch=x86_64") for repository "fedora": '
                   'Download failed: Curl error (23): Failed writing received data to disk/application')
        for message, failures, modes, status, failure in (
            (curl_23, 0, ['first'], 0, ''),
            (curl_23, 1, ['first', 'sleep 5', 'retry'], 0, ''),
            (curl_23, 9, ['first', 'sleep 5', 'retry', 'sleep 15', 'retry', 'sleep 30', 'retry'], 1, 'network'),
            ("Error: Failed to download metadata for repo 'baseos': Cannot prepare internal mirrorlist: Curl error (6): Could not resolve hostname", 1,
             ['first', 'sleep 5', 'retry'], 0, ''),
            ('Failed to resolve the transaction:\nNo match for argument: libgone.so.1', 9, ['first'], 1, 'dependencies'),
            (f'{curl_23}\nError: Unable to find a match: libgone.so.1', 9, ['first'], 1, 'dependencies'),
            (f'{curl_23}\nProblem: nothing provides libgone.so.1 needed by ardia', 9, ['first'], 1, 'dependencies'),
            (f'{curl_23}\nNo match for argument: libgone.so.1', 9, ['first'], 1, 'dependencies'),
            ('Failed to download metadata: Zchunk error: Error writing data: No space left on device', 9, ['first'], 1, 'disk'),
            (f'{curl_23}\ninstalling package ardia-1.x86_64 needs 41MB more space on the / filesystem', 9, ['first'], 1, 'disk'),
            ('Transaction failed: Rpm transaction failed.', 9, ['first'], 1, 'dependencies'),
        ):
            with self.subTest(message=message, failures=failures), tempfile.TemporaryDirectory() as scratch:
                output, calls = self.run_install(scratch, dnf, 'libgtk-3.so.0()(64bit)', '(curl or curl-minimal)', message=message, failures=str(failures))
                self.assertEqual([line if line.startswith('sleep') else 'retry' if line.startswith('--refresh ') else 'first' for line in calls], modes)
                self.assertIn(f'status={status} failure={failure}\n', output)
                self.assertEqual(message in output, failures > 0)
                for line in calls:
                    if not line.startswith('sleep'):
                        self.assertTrue(line.endswith(' install libgtk-3.so.0()(64bit) (curl or curl-minimal)'))

    def test_every_dnf_container_downloads_metadata_without_zchunk(self):
        for name in ('install-test-deps.sh', 'rpm-install-test.sh'):
            settings = [line for line in (HERE / name).read_text().splitlines() if 'retries=' in line and '/etc/dnf/dnf.conf' in line]
            self.assertEqual(len(settings), 1, name)
            self.assertIn(' zchunk=False ', settings[0], name)

    def test_the_rpm_check_says_why_dependencies_were_not_installed(self):
        script = (HERE / 'rpm/install-check.sh').read_text()
        block = script[script.index('unresolved() {\n'):script.index('echo "ok   dependencies resolve')]
        for failing, kind, installs, message in (
            ('libneeded', 'network', 1, "FAIL dnf could not download from the distribution's repositories, so the dependencies were not checked"),
            ('libneeded', 'disk', 1, 'FAIL dnf ran out of disk space, so the dependencies were not checked'),
            ('libneeded', 'dependencies', 1, 'FAIL the dependencies do not resolve on dnf'),
            ('libwanted', 'network', 2, "FAIL dnf could not download from the distribution's repositories, so the dependencies were not checked"),
            ('libwanted', 'dependencies', 4, 'FAIL the recommended dependency libwanted does not resolve on dnf'),
        ):
            with self.subTest(failing=failing, kind=kind), tempfile.TemporaryDirectory() as scratch:
                command = """
set -euo pipefail
fail() { echo "FAIL $*"; exit 1; }
install() {
  echo "$*" >> calls
  case " $* " in *" $failing "*) install_failure=$kind; echo 'dnf output'; return 1 ;; esac
}
family=dnf requires=(libneeded) recommends=(libother libwanted) install_failure=""
""" + block.replace('/tmp/deps.log', 'deps.log')
                result = subprocess.run([shutil.which('bash'), '-c', command], cwd=scratch, env=dict(PATH=os.environ['PATH'], failing=failing, kind=kind),
                                        capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertEqual(result.stdout.splitlines(), ['dnf output', message])
                self.assertEqual(len((pathlib.Path(scratch) / 'calls').read_text().splitlines()), installs)

    def test_the_rpm_check_tries_each_recommended_package_when_zypper_cannot_download_them_together(self):
        script = (HERE / 'rpm/install-check.sh').read_text()
        block = script[script.index('unresolved() {\n'):script.index('echo "ok   dependencies resolve')]
        for family, kind, status, installs in (('zypper', 'network', 0, 4), ('zypper', 'disk', 1, 2), ('dnf', 'network', 1, 2)):
            with self.subTest(family=family, kind=kind), tempfile.TemporaryDirectory() as scratch:
                command = """
set -euo pipefail
fail() { echo "FAIL $*"; exit 1; }
install() {
  echo "$*" >> calls
  if [ $# = 2 ]; then install_failure=$kind; return 1; fi
}
requires=(libneeded) recommends=(libother libwanted) install_failure=""
""" + block.replace('/tmp/deps.log', 'deps.log')
                result = subprocess.run([shutil.which('bash'), '-c', command], cwd=scratch, env=dict(PATH=os.environ['PATH'], family=family, kind=kind),
                                        capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                self.assertEqual(len((pathlib.Path(scratch) / 'calls').read_text().splitlines()), installs)

    def test_the_rpm_check_skips_the_optional_vulkan_driver_on_arm_only_when_it_is_missing(self):
        script = (HERE / 'rpm/install-check.sh').read_text()
        block = script[script.index('unresolved() {\n'):script.index('echo "ok   dependencies resolve')]
        for kind, status, last_line in (
            ('dependencies', 0, 'note (libvulkan_lvp or mesa-vulkan-drivers) is unavailable on this aarch64 distro; continuing without optional Vulkan ICD'),
            ('network', 1, "FAIL dnf could not download from the distribution's repositories, so the dependencies were not checked"),
            ('disk', 1, 'FAIL dnf ran out of disk space, so the dependencies were not checked'),
        ):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as scratch:
                command = """
set -euo pipefail
fail() { echo "FAIL $*"; exit 1; }
uname() { echo aarch64; }
install() {
  case "$*" in
    libneeded) return 0 ;;
    *vulkan*libother*) install_failure=dependencies; return 1 ;;
    libother) return 0 ;;
    *) install_failure=$kind; return 1 ;;
  esac
}
family=dnf requires=(libneeded) recommends=("(libvulkan_lvp or mesa-vulkan-drivers)" libother) install_failure=""
""" + block.replace('/tmp/deps.log', 'deps.log')
                result = subprocess.run([shutil.which('bash'), '-c', command], cwd=scratch, env=dict(PATH=os.environ['PATH'], kind=kind),
                                        capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                self.assertEqual(result.stdout.splitlines()[-1], last_line)

    def test_dnf_starts_no_retry_after_two_minutes(self):
        dnf = "dnf() { echo dnf >> calls; echo 'Curl error (28): Timeout was reached'; return 1; }"
        for slow, calls in (('45', ['dnf', 'sleep 5', 'dnf', 'sleep 15', 'dnf', 'sleep 30']), ('130', ['dnf', 'sleep 5'])):
            with self.subTest(slow=slow), tempfile.TemporaryDirectory() as scratch:
                output, seen = self.run_install(scratch, dnf, 'which', slow=slow)
                self.assertIn('status=1 failure=network', output)
                self.assertEqual(seen, calls)

    def test_a_failed_download_on_a_full_disk_is_not_retried(self):
        dnf = """
dnf() { echo dnf >> calls; echo 'Curl error (23): Failed writing received data to disk/application'; return 1; }
df() {
  echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'
  echo '/dev/root 90000000 1 80000000 1% /'
  echo "tmpfs 300000 1 $space_left 1% /var/cache/libdnf5"
}
"""
        for free, attempts, failure in (('204799', 1, 'disk'), ('204800', 4, 'network')):
            with self.subTest(free=free), tempfile.TemporaryDirectory() as scratch:
                output, calls = self.run_install(scratch, dnf, 'which', space_left=free)
                self.assertIn(f'status=1 failure={failure}', output)
                self.assertEqual(calls.count('dnf'), attempts)

    def test_a_running_package_manager_is_visible_in_the_tool_log(self):
        stub = """
{tool}() {{
  echo 'fetching metadata'
  local deadline=$((SECONDS + 5))
  until [[ $(<tools.log) == *'fetching metadata'* ]]; do
    (( SECONDS < deadline )) || return 1
    read -rt 0.02 <> <(:) || true
  done
  echo visible >> calls
}}
"""
        for tool in ('dnf', 'zypper'):
            with self.subTest(tool=tool), tempfile.TemporaryDirectory() as scratch:
                after = 'exec > tools.log; grep() { return 1; }; opensuse_source() { :; }; refresh_opensuse() { return 1; }'
                _, calls = self.run_install(scratch, stub.format(tool=tool), 'which', after=after)
                self.assertEqual(calls, ['visible'])

    def test_zypper_keeps_the_install_failure_when_the_refresh_fails_too(self):
        zypper = """
zypper() { echo "No provider of 'libgone.so.1' found."; return 1; }
grep() { return 1; }
"""
        with tempfile.TemporaryDirectory() as scratch:
            output, _ = self.run_install(scratch, zypper, 'libgone.so.1', after='refresh_opensuse() { return 1; }; opensuse_source() { :; }')
        self.assertIn('status=1 failure=dependencies', output)

    def test_dnf_retries_a_failed_metadata_download_while_installing_the_rpm_file(self):
        script = (HERE / 'rpm/install-check.sh').read_text()
        line = next(line.strip() for line in script.splitlines() if line.strip().startswith('install_file() {') and 'dnf' in line)
        dnf = """
dnf() { echo dnf >> calls; [ -f failed ] && return 0; : > failed; echo 'Curl error (6): Could not resolve hostname'; return 1; }
"""
        with tempfile.TemporaryDirectory() as scratch:
            output, calls = self.run_install(scratch, dnf, '/pkg/older.rpm', after=line + '; install() { install_file "$@"; }')
        self.assertIn('status=0 failure=\n', output)
        self.assertEqual(calls, ['dnf', 'sleep 5', 'dnf'])

    def test_zypper_reports_why_an_install_failed(self):
        zypper = """
zypper() { echo zypper >> calls; echo "$message"; return 1; }
grep() { return 1; }
"""
        for message, failure in (
            ("No provider of 'libgone.so.1' found.", 'dependencies'),
            ("Curl error (22)\nWarning: Skipping repository 'repo-oss' because of the above error.\nNo provider of 'libgone.so.1' found.", 'network'),
            ("Problem: 1: nothing provides 'libgone.so.1' needed by the to be installed ardia", 'dependencies'),
            ("Download (curl) error for 'https://download.opensuse.org/tumbleweed/x.rpm':\nError code: Connection failed", 'network'),
        ):
            with self.subTest(message=message), tempfile.TemporaryDirectory() as scratch:
                output, calls = self.run_install(scratch, zypper, 'libgone.so.1', message=message, after='refresh_opensuse() { :; }; opensuse_source() { :; }')
                self.assertEqual(calls.count('zypper'), 3)
                self.assertIn(f'status=1 failure={failure}', output)

    def test_dnf5_keeps_fedora_download_settings(self):
        with tempfile.TemporaryDirectory() as scratch:
            command = """
source "$1" rpm
dnf5() { :; }
dnf() { echo "$*"; }
install 'libgtk-3.so.0()(64bit)' '(curl or curl-minimal)'
"""
            result = subprocess.run([shutil.which('bash'), '-c', command, 'test', HERE / 'install-test-deps.sh'],
                                    env=dict(PATH=scratch, ARDIA_TOOLS_READY='1'), capture_output=True, text=True, check=True)
            self.assertIn('--setopt=max_parallel_downloads=10', result.stdout)
            self.assertNotIn('--setopt=timeout=', result.stdout)
            self.assertNotIn('--setopt=minrate=', result.stdout)
            self.assertIn('install libgtk-3.so.0()(64bit) (curl or curl-minimal)', result.stdout)

    def test_every_script_the_install_tests_run_in_a_container_parses(self):
        for name, (package, expected) in SCRIPTS.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as scratch:
                result, seen, mounts = run_with_stub_engine(HERE / name, package, pathlib.Path(scratch))
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(sorted(seen), sorted(expected), result.stdout + result.stderr)
                if name == 'deb-install-test.sh':
                    self.assertNotIn('/var/cache/apt/archives', mounts)
                else:
                    self.assertIn('/install-test-deps.sh', mounts)

    def test_rpm_preparation_reuses_tools_or_falls_back_to_the_same_image(self):
        for status in ('0', '1'):
            with self.subTest(status=status), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                result, seen, _ = run_with_stub_engine(
                    HERE / 'rpm-install-test.sh', 'ardia.rpm', root, images=['fedora:43'],
                    ARDIA_RPM_PREPARE_TOOLS='1', ARDIA_RPM_CACHE_MOUNT='cache:/var/cache/libdnf5', COMMIT_RESULT=status)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn('bash /deps.sh', seen)
                self.assertEqual(seen.count('bash /install-check.sh'), 1)
                image = (root / 'test-image').read_text().strip()
                if status == '0':
                    self.assertRegex(image, r'^ardia-rpm-test-[0-9]+-tools$')
                else:
                    self.assertEqual(image, 'fedora:43')

    def test_rpm_prepared_wait_file_joins_and_propagates_failure(self):
        for status in ('0', '1'):
            with self.subTest(status=status), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                wait_file = root / 'distro.status'
                log_file = root / 'distro.log'
                log_file.write_text('prepared container log\n', encoding='utf-8')
                wait_file.write_text(f'{status}\n', encoding='utf-8')
                result, seen, _ = run_with_stub_engine(
                    HERE / 'rpm-install-test.sh', 'ardia.rpm', root, images=['ardia-install-rpm-alma'],
                    ARDIA_PREFETCHED_IMAGES='ardia-install-rpm-alma python:3.13-alpine',
                    ARDIA_RPM_PREPARED_WAIT_FILE=str(wait_file),
                    ARDIA_RPM_PREPARED_LOG=str(log_file))
                self.assertIn('prepared container log', result.stdout)
                if status == '0':
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertEqual(seen.count('bash /install-check.sh'), 1)
                else:
                    self.assertNotEqual(result.returncode, 0)
                    self.assertEqual(seen.count('bash /install-check.sh'), 0)

    def test_repo_build_waits_for_older_status_and_fails_if_older_build_failed(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = pathlib.Path(scratch)
            stub_bin = root / 'bin'
            stub_bin.mkdir()
            calls = root / 'calls.log'
            for name, body in {
                'rpm': '#!/usr/bin/env bash\nif [ "$3" = "%{ARCH}" ]; then echo x86_64; else echo 0.2.53~nightly.2; fi\n',
            }.items():
                p = stub_bin / name
                p.write_text(body, encoding='utf-8')
                p.chmod(0o755)
            rpm_dir = root / 'rpm'
            rpm_dir.mkdir()
            shutil.copy2(HERE / 'rpm/test-repo-build.sh', rpm_dir / 'test-repo-build.sh')
            for name in ('ardia.repo', 'ardia-zypper.repo'):
                (rpm_dir / name).write_text('[ardia]\n', encoding='utf-8')
            for name, body in {
                'new-signing-key.sh': f'#!/usr/bin/env bash\necho "keygen $*" >> "{calls}"\ntouch "$2" "$4"\n',
                'sign-release.sh': f'#!/usr/bin/env bash\necho "sign $*" >> "{calls}"\n',
            }.items():
                p = rpm_dir / name
                p.write_text(body, encoding='utf-8')
                p.chmod(0o755)
            older_status = root / 'older.status'
            older_status.write_text('1\n', encoding='utf-8')
            (root / 'new.rpm').write_text('rpm', encoding='utf-8')
            env = {**os.environ, 'PATH': f'{stub_bin}:{os.environ["PATH"]}', 'ARDIA_RPM_OLDER_STATUS': str(older_status)}
            result = subprocess.run(
                [shutil.which('bash'), str(rpm_dir / 'test-repo-build.sh'), str(root / 'new.rpm'), str(root / 'older.rpm'), str(root / 'out')],
                capture_output=True, text=True, env=env, timeout=30)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn('older build failed before signing', result.stderr)
            recorded = calls.read_text(encoding='utf-8')
            self.assertEqual(recorded.count('keygen '), 2)
            self.assertIn('/out/good/v0.2.53-nightly.2', recorded)
            self.assertIn('/out/foreign/v0.2.53-nightly.2', recorded)
            self.assertNotIn('/out/older', recorded)

    def run_workflow_distro_prep(self, root, docker_cases, limit=None):
        workflow = (HERE.parent.parent / '.github/workflows/linux.yml').read_text(encoding='utf-8')
        match = re.search(
            r'            prepared="ardia-install-\$SUITE"\n'
            r'([\s\S]*?)'
            r'            distro_pid=\$!',
            workflow,
        )
        self.assertIsNotNone(match, 'missing distro_pid block in linux.yml')
        block = '\n'.join(line[10:] if line.startswith('          ') else line for line in match.group(0).splitlines())
        if limit:
            block = block.replace('$((540 - SECONDS))', limit)
        stub_bin = root / 'bin'
        stub_bin.mkdir()
        add_timeout_tool(stub_bin)
        calls = root / 'docker.log'
        docker = stub_bin / 'docker'
        docker.write_text(f'#!/usr/bin/env bash\necho "$*" >> "{calls}"\ncase "$1" in\n{docker_cases}\nesac\n', encoding='utf-8')
        docker.chmod(0o755)
        logs = root / 'logs'
        logs.mkdir()
        script = (
            'set -euo pipefail\n'
            f'logs="{logs}"\nSUITE=rpm-alma\nFAMILY=rpm\nimage=almalinux:9\nmount=/tmp:/tmp\nARDIA_DNF_CACHE_HIT=false\n'
            f'{block}\n'
            'wait "$distro_pid" || true\n'
        )
        env = {**os.environ, 'PATH': f'{stub_bin}:{os.environ["PATH"]}'}
        result = subprocess.run([shutil.which('bash'), '-c', script], cwd=HERE.parent.parent, capture_output=True, text=True, env=env, timeout=60)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        status = (logs / 'distro.status').read_text(encoding='utf-8').strip()
        return status, (logs / 'distro.log').read_text(encoding='utf-8'), calls.read_text(encoding='utf-8').splitlines()

    def test_linux_workflow_distro_prep_aborts_before_commit_on_run_failure(self):
        with tempfile.TemporaryDirectory() as scratch:
            status, log, calls = self.run_workflow_distro_prep(pathlib.Path(scratch), 'run) exit 42 ;;')
        self.assertEqual(status, '42', log)
        self.assertIn('run', [call.split()[0] for call in calls])
        self.assertNotIn('commit', [call.split()[0] for call in calls])

    @unittest.skipIf(shutil.which('timeout') is None and not TOOLS_REQUIRED, 'needs timeout')
    def test_linux_workflow_distro_prep_reports_what_a_stuck_container_was_doing(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = pathlib.Path(scratch)
            (root / 'tools.log').write_text(''.join(f'tool log line {number}\n' for number in range(1, 61)))
            started = time.monotonic()
            status, log, calls = self.run_workflow_distro_prep(root, (
                'run) exec sleep 20 ;;\n'
                'top) echo "7 09:41 dnf -y -q install findutils" ;;\n'
                f'cp) tar -cf - -C "{root}" tools.log ;;'
            ), limit='2')
            elapsed = time.monotonic() - started
        self.assertNotEqual(status, '0', log)
        self.assertIn('Installing the test tools in almalinux:9 at ', log)
        self.assertRegex(log, r'FAIL installing the rpm test tools in almalinux:9 timed out after \d+s')
        self.assertIn('7 09:41 dnf -y -q install findutils', log)
        self.assertIn('tool log line 21\n', log)
        self.assertIn('tool log line 60\n', log)
        self.assertNotIn('tool log line 20\n', log)
        self.assertEqual(calls[-1], 'rm -f ardia-install-rpm-alma')
        self.assertNotIn('commit', [call.split()[0] for call in calls])
        self.assertLess(elapsed, 15)

    def test_host_older_rpm_helper_aborts_under_or_list_when_rpm2cpio_fails(self):
        source = (HERE / 'rpm-install-test.sh').read_text(encoding='utf-8')
        match = re.search(r'    build_older_on_host\(\) \{\n([\s\S]*?)\n    \}', source)
        self.assertIsNotNone(match, 'missing build_older_on_host in rpm-install-test.sh')
        with tempfile.TemporaryDirectory() as scratch:
            root = pathlib.Path(scratch)
            stub_bin = root / 'bin'
            stub_bin.mkdir()
            packaged = root / 'packaged'
            for name, body in {
                'rpm': '#!/usr/bin/env bash\necho 0.2.53~nightly.2\n',
                'rpm2cpio': '#!/usr/bin/env bash\nexit 42\n',
                'cpio': (
                    '#!/usr/bin/env bash\n'
                    'mkdir -p usr/lib/ardia usr/share/ardia/apparmor\n'
                    'printf bin > usr/lib/ardia/ardia\n'
                    'printf "profile ardia /usr/lib/ardia/ardia {}\\n" > usr/share/ardia/apparmor/ardia\n'
                ),
                'python3': f'#!/usr/bin/env bash\ntouch "{packaged}"\n',
            }.items():
                p = stub_bin / name
                p.write_text(body, encoding='utf-8')
                p.chmod(0o755)
            work = root / 'work'
            work.mkdir()
            script = (
                'set -euo pipefail\n'
                f'rpm_file="{root}/new.rpm"\nwork="{work}"\nhere="{root}"\ncpu=x64\n'
                f'{match.group(0)}\n'
                'rc=0\n'
                'build_older_on_host || rc=$?\n'
                'echo "$rc"\n'
            )
            env = {**os.environ, 'PATH': f'{stub_bin}:{os.environ["PATH"]}'}
            result = subprocess.run([shutil.which('bash'), '-c', script], capture_output=True, text=True, env=env, timeout=30)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(result.stdout.strip().splitlines()[-1], '42', result.stdout + result.stderr)
            self.assertFalse(packaged.exists())

    def test_deb_apt_archives_are_kept_separately_for_each_image(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = pathlib.Path(scratch)
            cache = root / 'apt archives'
            result, _, _ = run_with_stub_engine(HERE / 'deb-install-test.sh', 'ardia.deb', root, ARDIA_DEB_APT_CACHE_DIR=str(cache))
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            for image in ('debian:13', 'ubuntu:24.04'):
                archives = cache / image.replace(':', '-')
                self.assertEqual((root / f'{image}.cache').read_text().strip(), str(archives.resolve()))
                self.assertTrue(archives.is_dir())
                check = (root / f'{image}.check').read_text()
                setup, install = check.split('apt-get update -qq')
                self.assertIn('force-unsafe-io > /etc/dpkg/dpkg.cfg.d/99-unsafe-io', setup)
                self.assertIn('rm -f /etc/apt/apt.conf.d/docker-clean', setup)
                self.assertIn('APT::Keep-Downloaded-Packages "true";', setup.splitlines())
                self.assertIn('Binary::apt::APT::Keep-Downloaded-Packages "true";', setup.splitlines())
                self.assertLess(install.index('apt-get satisfy'), install.index('snapshot >/tmp/before'))
                self.assertIn('diff -u /tmp/before /tmp/after', install)

    def test_the_deb_browser_counts_as_alive_only_while_its_stat_reads_a_live_state(self):
        self.assertEqual(deb_alive('2517 (ardia) S 1 2517 2517 0 -1\n'), 'alive')
        self.assertEqual(deb_alive('2517 (ardia) Z 1 2517 2517 0 -1\n'), 'dead')
        self.assertEqual(deb_alive(None), 'dead')
        self.assertEqual(deb_alive('2517 (Web (Content) x) R 1 2517\n'), 'alive')
        self.assertEqual(deb_alive('2517 (Web (Content) x) Z 1 2517\n'), 'dead')

    def test_a_deb_browser_reaped_while_its_stat_is_read_counts_as_stopped(self):
        self.assertEqual(deb_alive('2517 (ardia) S 1 2517 2517 0 -1\n', vanish_on_read=True), 'dead')

    def test_the_deb_suite_trusts_the_first_sigterm_exit_it_sees(self):
        script = '\n'.join([
            'set -euo pipefail',
            'fail() { echo "FAIL $*"; exit 1; }',
            deb_check_function('stop_browser'),
            'checks=0',
            'alive() { checks=$((checks + 1)); [ "$checks" -gt 1 ]; }',
            'kill() { :; }',
            'wait() { :; }',
            'sleep() { :; }',
            'stop_browser 2517 /dev/null',
            'echo "stopped after $checks check"',
        ])
        result = subprocess.run([shutil.which('bash'), '-c', script], capture_output=True, text=True, timeout=30)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'stopped after 1 check'), result.stdout + result.stderr)

    def test_no_shell_script_checks_a_process_proc_file_before_reading_it(self):
        repo = HERE.parent.parent
        listed = subprocess.run(['git', '-C', str(repo), 'ls-files', '-z', 'scripts', '.github', 'apps', 'packages', 'engine/patches'],
                                capture_output=True, check=True).stdout.decode().split('\0')
        racy = re.compile(r'\[\[? +-[a-z] +"?/proc/\$')
        found = []
        for name in filter(None, listed):
            path = repo / name
            if path.suffix not in ('.sh', '.bash', '.yml', '.yaml', '') or not path.is_file():
                continue
            text = path.read_bytes()
            if b'\0' in text[:1024]:
                continue
            for number, line in enumerate(text.decode(errors='replace').splitlines(), 1):
                if racy.search(line):
                    found.append(f'{name}:{number}: {line.strip()}')
        self.assertEqual(found, [], 'read /proc/<pid>/ files once and treat a failed read as a gone process')

    @unittest.skipUnless(pathlib.Path('/proc/self/stat').exists(), 'needs /proc')
    def test_the_deb_suite_stops_a_browser_that_exits_on_sigterm(self):
        script = '\n'.join([
            'set -euo pipefail',
            'fail() { echo "FAIL $*"; exit 1; }',
            deb_check_function('alive'),
            deb_check_function('stop_browser'),
            'log=$(mktemp)',
            'bash -c "trap \'exit 0\' TERM; while :; do sleep 0.05; done" >"$log" 2>&1 &',
            'child=$!',
            'sleep 0.2',
            'stop_browser "$child" "$log"',
            'alive "$child" && fail "still alive"',
            'echo stopped',
        ])
        result = subprocess.run([shutil.which('bash'), '-c', script], capture_output=True, text=True, timeout=30)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, 'stopped'), result.stdout + result.stderr)

    @unittest.skipIf([name for name in ('sha256sum', 'timeout') if shutil.which(name) is None] and not TOOLS_REQUIRED,
                     'needs sha256sum and timeout')
    def test_release_bundles_without_running_containers_and_drops_failed_or_empty_bundles(self):
        for failure in ('none', 'bundle', 'empty'):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                (root / 'repo').mkdir()
                scripts = root / 'scripts/linux'
                scripts.mkdir(parents=True)
                (scripts / 'linux_formats.py').write_text('''
import os, pathlib, sys
assert sys.argv[1:-1] == ['bundle-flatpak', '--cpu', 'x64', '--repo', 'repo', '--destination']
pathlib.Path(sys.argv[-1]).write_bytes(b'' if os.environ['FAIL'] == 'empty' else b'bundle')
sys.exit(int(os.environ['FAIL'] == 'bundle'))
''')
                package = root / 'Ardia-0.3.0-linux-x64.flatpak'
                checksum = root / (package.name + '.sha256')
                checksum.write_text('stale')
                env = dict(os.environ, CPU='x64', VERSION='0.3.0', GITHUB_RUN_ID='42', GITHUB_STEP_SUMMARY=str(root / 'summary'),
                           FAIL=failure)
                result = subprocess.run([HERE / 'bundle-release.sh', 'repo', '.'], cwd=root, env=env,
                                        capture_output=True, text=True, timeout=15)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                provenance = (root / 'flatpak-provenance.txt').read_text()
                if failure == 'none':
                    digest = hashlib.sha256(package.read_bytes()).hexdigest()
                    self.assertEqual(checksum.read_text(), f'{digest}  {package.name}\n')
                    self.assertEqual(provenance, 'flatpak ' + checksum.read_text())
                    self.assertFalse((root / 'summary').exists())
                else:
                    reason = 'flatpak build-bundle failed'
                    self.assertFalse(package.exists())
                    self.assertFalse(checksum.exists())
                    self.assertEqual(provenance, f'flatpak dropped: {reason} in run 42\n')
                    self.assertIn(f'::error::{reason} in run 42', result.stdout)
                    self.assertIn(f'({reason} in run 42)', (root / 'summary').read_text())

    @unittest.skipUnless(shutil.which('flatpak'), 'needs flatpak')
    def test_release_bundles_the_exported_flatpak_and_writes_its_checksum(self):
        for cpu, arch in (('x64', 'x86_64'), ('arm64', 'aarch64')):
            with self.subTest(cpu), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                build = root / 'build'
                (build / 'files').mkdir(parents=True)
                (build / 'export').mkdir()
                (build / 'metadata').write_text(f'[Application]\nname=dev.ardia.Ardia\nruntime=org.freedesktop.Platform/{arch}/25.08\n')
                repo = root / 'repo'
                subprocess.run(['flatpak', 'build-export', f'--arch={arch}', repo, build, 'stable'], check=True, stdout=subprocess.DEVNULL)
                scripts = root / 'scripts/linux'
                scripts.mkdir(parents=True)
                (scripts / 'linux_formats.py').symlink_to(HERE / 'linux_formats.py')
                env = dict(os.environ, CPU=cpu, VERSION='0.3.0', GITHUB_RUN_ID='42', GITHUB_STEP_SUMMARY=str(root / 'summary'))
                parallel = all(shutil.which(tool) for tool in ('cc', 'ostree')) and pathlib.Path('/usr/include/lzma.h').is_file()
                if parallel:
                    env['ARDIA_FLATPAK_PARALLEL_XZ'] = '1'
                result = subprocess.run([HERE / 'bundle-release.sh', repo, root], cwd=root, env=env, check=True, timeout=30,
                                        text=True, capture_output=True)
                if parallel:
                    self.assertIn(f'Verified parallel XZ bundle for app/dev.ardia.Ardia/{arch}/stable', result.stderr)
                package = root / f'Ardia-0.3.0-linux-{cpu}.flatpak'
                self.assertGreater(package.stat().st_size, 0)
                subprocess.run(['sha256sum', '--check', package.name + '.sha256'], cwd=root, check=True)
                self.assertEqual((root / 'flatpak-provenance.txt').read_text(), 'flatpak ' + (root / (package.name + '.sha256')).read_text())

    def test_the_flatpak_test_initializes_the_system_repo_for_fedora(self):
        script = (HERE / 'flatpak-install-test.sh').read_text()
        self.assertIn('flatpak remote-add --system --if-not-exists flathub', script)

    def test_the_flatpak_test_installs_a_bundle_or_an_exported_repo(self):
        for package, repo, guest, absent in (('ardia.flatpak', False, '/pkg/ardia.flatpak', '/pkg/ardia-repo'),
                                             ('flatpak-repo', True, '/pkg/ardia-repo', '/pkg/ardia.flatpak')):
            with self.subTest(package), tempfile.TemporaryDirectory() as scratch:
                result, _, mounts = run_with_stub_engine(HERE / 'flatpak-install-test.sh', package, pathlib.Path(scratch), repo=repo)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(guest, mounts)
                self.assertNotIn(absent, mounts)

    def test_the_flatpak_test_names_what_keeps_ardia_running_after_quit(self):
        script = (HERE / 'flatpak-install-test.sh').read_text()
        with tempfile.TemporaryDirectory() as scratch:
            _, _, mounts = run_with_stub_engine(HERE / 'flatpak-install-test.sh', 'ardia.flatpak', pathlib.Path(scratch))
        self.assertIn('/quit-hang-report.sh', mounts)
        hangs = [line for line in script.splitlines() if 'was still running 30 seconds after' in line]
        self.assertEqual(len(hangs), 2, 'the first run and each Widevine run check their quit')
        for line in hangs:
            self.assertRegex(line, r'quit_hung "\$(box|drm)/[^"]*exited"; fail ')
        for hang, exit_check in (('still running 30 seconds after quit', 'Ardia exited with $exited after quit'),
                                 ('still running 30 seconds after the Widevine', 'Ardia exited with $exited after the Widevine')):
            self.assertLess(script.index(hang), script.index(exit_check),
                            'a run that keeps going after quit writes no exit marker, so the hang report must come before the exit check')
        self.assertIn('flatpak ps --columns=instance,pid,child-pid,application', script)
        self.assertIn('bash /quit-hang-report.sh', script)

    def test_the_quit_hang_report_names_each_stuck_process_and_thread(self):
        with tempfile.TemporaryDirectory() as scratch:
            proc = pathlib.Path(scratch)

            def process(pid, ppid, args, threads):
                folder = proc / str(pid)
                (folder / 'task').mkdir(parents=True)
                (folder / 'cmdline').write_bytes(b'\0'.join(arg.encode() for arg in args) + b'\0')
                (folder / 'stat').write_text(f'{pid} ({args[0].rsplit("/", 1)[-1][:15]}) S {ppid} 1 1 0 -1\n')
                for tid, name, state, wchan in threads:
                    task = folder / 'task' / str(tid)
                    task.mkdir()
                    (task / 'comm').write_text(name + '\n')
                    (task / 'stat').write_text(f'{tid} ({name}) {state} {ppid} 1 1 0 -1\n')
                    (task / 'wchan').write_text(wchan)

            process(40, 1, ['/app/lib/ardia/ardia', '--ozone-platform=x11'], [(40, 'ardia', 'S', 'futex_wait_queue'), (52, 'Chrome_IOThread', 'D', 'do_epoll_wait')])
            process(61, 40, ['/app/bin/zypak-helper', 'child', '/app/lib/ardia/ardia', '--type=zygote'], [(61, 'zypak-helper', 'S', 'do_wait')])
            process(77, 1, ['/usr/bin/Xvfb', ':99'], [(77, 'Xvfb', 'S', 'ep_poll')])
            result = subprocess.run(['bash', str(HERE / 'quit-hang-report.sh')], env={**os.environ, 'PROC_ROOT': str(proc)}, capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn('process 40 parent 1 state S threads 2: /app/lib/ardia/ardia --ozone-platform=x11', result.stdout)
            self.assertIn('  thread 52 Chrome_IOThread state D waits in do_epoll_wait', result.stdout)
            self.assertIn('process 61 parent 40 state S threads 1: /app/bin/zypak-helper child', result.stdout)
            self.assertNotIn('Xvfb', result.stdout)
            for folder in (40, 61):
                shutil.rmtree(proc / str(folder))
            result = subprocess.run(['bash', str(HERE / 'quit-hang-report.sh')], env={**os.environ, 'PROC_ROOT': str(proc)}, capture_output=True, text=True, timeout=30)
            self.assertIn('no process matches', result.stdout)

    def test_the_flatpak_test_refuses_a_folder_without_the_stable_app_ref(self):
        with tempfile.TemporaryDirectory() as scratch:
            empty = pathlib.Path(scratch) / 'empty'
            empty.mkdir()
            no_stable = pathlib.Path(scratch) / 'no-stable'
            (no_stable / 'objects').mkdir(parents=True)
            (no_stable / 'refs/heads/app/dev.ardia.Ardia/x86_64').mkdir(parents=True)
            (no_stable / 'config').write_text('[core]\nmode=archive-z2\n')
            for folder in (empty, no_stable):
                with self.subTest(folder.name):
                    result = subprocess.run(['bash', str(HERE / 'flatpak-install-test.sh'), str(folder)], capture_output=True, text=True, timeout=60)
                    self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                    self.assertIn('is not an OSTree repository with app/dev.ardia.Ardia/x86_64/stable', result.stderr)

    def test_the_stub_engine_rejects_a_stray_brace_in_a_container_script(self):
        for name, (package, _) in SCRIPTS.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as scratch:
                root = pathlib.Path(scratch)
                broken = root / name
                shutil.copy2(HERE / 'widevine-check.html', root / 'widevine-check.html')
                shutil.copy2(HERE / 'install-test-deps.sh', root / 'install-test-deps.sh')
                text = (HERE / name).read_text()
                if "\ncheck='\n" in text:
                    broken.write_text(text.replace("\ncheck='\n", "\ncheck='\n}\n", 1))
                else:
                    shutil.copytree(HERE / 'rpm', root / 'rpm')
                    broken.write_text(text)
                    check_file = root / 'rpm/install-check.sh'
                    check_file.write_text(check_file.read_text().replace('set -euo pipefail\n', 'set -euo pipefail\n}\n', 1))
                result, _, _ = run_with_stub_engine(broken, package, root)
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn("syntax error near unexpected token `}'", result.stdout + result.stderr)

    def run_flatpak_driver(self, name, *args, title, reports):
        script = (HERE / 'flatpak-install-test.sh').read_text()
        match = re.search(rf'cat >"\$\w+/{name}\.py" <<"PY"\n(.*?)\nPY\n', script, re.S)
        self.assertIsNotNone(match)
        control_source = match.group(1).replace('\'"\'"\'', "'")
        with tempfile.TemporaryDirectory() as scratch:
            box = pathlib.Path(scratch)
            control = box / f'{name}.py'
            control.write_text(control_source)
            sock_path = box / 'data/ArdiaControl.sock'
            sock_path.parent.mkdir()
            server = socket.socket(socket.AF_UNIX)
            server.bind(str(sock_path))
            server.listen(1)
            seen = []

            def serve():
                conn, _ = server.accept()
                with conn, conn.makefile('r') as reader:
                    counts = {'hello': 0, 'status': 0, 'debug.windows': 0}
                    for line in reader:
                        req = json.loads(line)
                        method = req['method']
                        seen.append(method)
                        if method in counts:
                            counts[method] += 1
                            if counts[method] == 1:
                                reply = {'id': req['id'], 'error': {'code': 'failed', 'message': "Ardia didn't answer in time; the request may still run."}}
                            elif method == 'hello':
                                reply = {'id': req['id'], 'result': {'app': 'Ardia', 'version': '0.2.51', 'protocol': 4}}
                            elif method == 'debug.windows':
                                reply = {'id': req['id'], 'result': {'windows': [{'category': 'main', 'first_frame_drawn': counts[method] > 2}]}}
                            else:
                                reply = {'id': req['id'], 'result': {'started': True, 'windows': 1}}
                        elif method == 'new_tab':
                            reply = {'id': req['id'], 'result': {'tab': 'tab-1'}}
                        elif method == 'list_tabs':
                            tabs = [
                                {'id': 'tab-1', 'url': 'file://' + str(box / 'page.html'), 'title': title, 'loading': False},
                                {'id': 'tab-2', 'url': 'file://' + str(box / 'second.html'), 'title': 'second', 'loading': False},
                            ]
                            reply = {'id': req['id'], 'result': tabs}
                        elif method == 'quit':
                            reply = {'id': req['id'], 'result': {'quitting': True}}
                        else:
                            reply = {'id': req['id'], 'result': {}}
                        conn.sendall((json.dumps(reply) + '\n').encode())
                        if method == 'quit':
                            break
                server.close()

            worker = threading.Thread(target=serve, daemon=True)
            worker.start()
            (box / 'second').write_text('')
            (box / 'quit').write_text('')
            result = subprocess.run(['python3', str(control), *(arg.format(box=box) for arg in args)], capture_output=True, text=True, timeout=30)
            worker.join(timeout=5)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr + (box / 'failed').read_text() if (box / 'failed').exists() else result.stdout + result.stderr)
            self.assertEqual(seen[:8], ['hello'] * 2 + ['status'] * 2 + ['debug.windows'] * 3 + ['new_tab'])
            self.assertEqual(seen.count('new_tab'), 1)
            for report in reports:
                self.assertTrue((box / report).exists())

    def test_flatpak_drivers_open_a_tab_only_after_a_late_first_frame(self):
        self.run_flatpak_driver('control', '{box}', '{box}/data/ArdiaControl.sock', title='ardia', reports=('loaded', 'quitting'))
        self.run_flatpak_driver('drm', 'play', '{box}', title='drm: pass played', reports=('play.ok',))


if __name__ == '__main__':
    unittest.main()
