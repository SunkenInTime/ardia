import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

from sanitized_scenarios import RUN_SECONDS, build, build_and_run


TESTS = pathlib.Path(__file__).resolve().parent
ROOT = TESTS.parent
REPO = TESTS.parents[6]
FIXTURE = REPO / "crates/ardia-engine-ipc/tests/fixtures/wire-v1.tsv"


@unittest.skipUnless(shutil.which("clang++"), "clang++ is required")
class IpcFrameTests(unittest.TestCase):
    def test_the_codec_speaks_the_bytes_the_rust_shell_does(self):
        with tempfile.TemporaryDirectory(prefix="ardia-ipc-frame-") as scratch:
            executable = build(
                self,
                scratch,
                [ROOT / "ac_ipc_frame.cc", TESTS / "ipc_frame/scenarios.cc"],
                [TESTS / "ipc_frame", ROOT.parents[2]],
                "-O0",
            )
            result = subprocess.run([str(executable), str(FIXTURE)], capture_output=True, text=True, timeout=RUN_SECONDS)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("ipc frame scenarios passed", result.stdout)

    def test_the_router_answers_in_order_and_acts_before_it_acknowledges(self):
        build_and_run(
            self,
            [ROOT / "ac_ipc_frame.cc", ROOT / "ac_ipc_router.cc", TESTS / "ipc_router/scenarios.cc"],
            [TESTS / "ipc_frame", ROOT.parents[2]],
            "ipc router scenarios passed",
        )

    def test_no_child_can_reach_the_shell_socket_once_it_is_held(self):
        with tempfile.TemporaryDirectory(prefix="ardia-ipc-channel-") as scratch:
            for name, line in (("base/check.h", "#include <cassert>\n#define PCHECK(condition) assert(condition)\n"),
                               ("base/posix/eintr_wrapper.h", "#define HANDLE_EINTR(call) call\n#define IGNORE_EINTR(call) call\n")):
                stub = pathlib.Path(scratch, name)
                stub.parent.mkdir(parents=True, exist_ok=True)
                stub.write_text("#pragma once\n" + line)
            executable = build(self, scratch, [TESTS / "ipc_channel/scenarios.cc"], [scratch, ROOT.parents[2]], "-O0")
            result = subprocess.run([str(executable)], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=RUN_SECONDS)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("ipc channel scenarios passed", result.stdout)

    def test_the_windows_pipes_open_as_the_shell_serves_them_and_a_busy_one_is_retried_for_a_bounded_time(self):
        build_and_run(self, [TESTS / "ipc_pipe/scenarios.cc"], [TESTS / "ipc_pipe", ROOT.parents[2]], "ipc pipe scenarios passed")

    def test_both_ends_of_the_windows_pipes_agree(self):
        shell = REPO / "crates/ardia-engine-ipc/src/process"
        pipes = (shell / "windows/pipes.rs").read_text()
        engine = (ROOT / "ac_ipc_pipe_win.h").read_text()
        host = (ROOT / "ac_ipc_host.cc").read_text()
        name = re.search(r'const PIPE_ENV: &str = "(\w+)";', (shell / "windows.rs").read_text()).group(1)
        self.assertIn(f'GetVar("{name}")', host)
        self.assertNotIn("GetStdHandle", host)
        for shell_side, engine_side in ((r'format!\("\{\}(-\w+)", self\.0\)', r'L"(-\w+)"'),
                                        (r"BUSY_FOR_AT_MOST: Duration = Duration::from_secs\((\d+)\)", r"kBusyForAtMost = base::Seconds\((\d+)\)"),
                                        (r"BUSY_RETRY: Duration = Duration::from_millis\((\d+)\)", r"kBusyRetry = base::Milliseconds\((\d+)\)"),
                                        (r"security_qos_flags\((\w+)\)", r"SECURITY_SQOS_PRESENT \| (\w+)")):
            expected = sorted(re.findall(shell_side, pipes))
            self.assertTrue(expected, shell_side)
            self.assertEqual(sorted(re.findall(engine_side, engine)), expected)

    def host_scenarios(self, change=None):
        source = (ROOT / "ac_ipc_host.cc").read_text()
        with tempfile.TemporaryDirectory(prefix="ardia-ipc-host-") as scratch:
            stubs = pathlib.Path(scratch, "stubs")
            for name in re.findall(r'#include "([^"]+)"', source + (ROOT / "ac_ipc_host.h").read_text() + (ROOT / "ac_ipc_channel.h").read_text()):
                if name.startswith("chrome/browser/ardia/") or name == "base/containers/span.h":
                    continue
                stub = stubs / name
                stub.parent.mkdir(parents=True, exist_ok=True)
                stub.write_text('#pragma once\n#include "fake_chromium.h"\n')
            if change:
                self.assertEqual(source.count(change[0]), 1, change[0])
                changed = stubs / "chrome/browser/ardia/ac_ipc_host.cc"
                changed.parent.mkdir(parents=True)
                changed.write_text(source.replace(*change))
            executable = build(
                self,
                scratch,
                [ROOT / "ac_ipc_frame.cc", ROOT / "ac_ipc_router.cc", TESTS / "ipc_host/scenarios.cc"],
                [TESTS / "ipc_frame", stubs, TESTS / "ipc_host", ROOT.parents[2]],
                "-O1",
            )
            return subprocess.run([str(executable)], capture_output=True, text=True, timeout=RUN_SECONDS)

    def test_the_host_keeps_its_rules_in_every_order_of_reads_replies_writes_commits_and_quits(self):
        result = self.host_scenarios()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("ipc host scenarios passed", result.stdout)

    def test_the_search_catches_a_host_that_serves_after_it_stopped(self):
        result = self.host_scenarios(("    if (stopped_) {\n      return;\n    }\n", ""))
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertRegex(result.stderr, r"world\.(live|created)|quits")

    def test_the_search_catches_a_host_that_ignores_a_failed_write(self):
        result = self.host_scenarios(("    if (!written) {\n      Quit();\n    }\n", ""))
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("a_write_failed", result.stderr)


class OutOfProcessSwitchTests(unittest.TestCase):
    def test_the_socket_leaves_stdin_before_chromium_starts_a_child(self):
        mac = (REPO / "engine/ardiacore/src/ardia/core/ac_main_delegate.cc").read_text()
        startup = mac.split("ACMainDelegate::BasicStartupComplete() {", 1)[1].split("\n}\n", 1)[0]
        steps = ['KeepRealProfileClosed(command_line, "at startup");', "if (OutOfProcessEngine()) {\n      ardia::ipc::HoldShellSocket();",
                 "ChromeMainDelegate::BasicStartupComplete()"]
        self.assertEqual(sorted(steps, key=startup.index), steps)
        linux = (REPO / "engine/ardiacore-linux/src/ardia/core/ac_launch_switches_linux.cc").read_text()
        launch = linux.split("void InitializeLinuxLaunchConfig() {", 1)[1].split("\n}\n", 1)[0]
        steps = ["HasSwitch(switches::kProcessType)", "if (OutOfProcessEngine()) {\n    ardia::ipc::HoldShellSocket();", "base::CommandLine::ForCurrentProcess()"]
        self.assertEqual(sorted(steps, key=launch.index), steps)

    def test_the_switch_is_stripped_wherever_a_real_profile_is_guarded(self):
        for path in ("engine/ardiacore/src/ardia/core/ac_main_delegate.cc", "scripts/windows/engine/src/ardia/win/main.cc"):
            source = (REPO / path).read_text()
            listed = source.split("kSwitchesThatOpenTheProfile[] = {", 1)[1].split("};", 1)[0]
            self.assertIn('"ardia-out-of-process-engine"', listed, path)
        switches = (REPO / "engine/ardiacore/src/ardia/core/ac_launch_switches.h").read_text()
        self.assertRegex(switches, r'kOutOfProcessEngineSwitch\[\] =\s*"ardia-out-of-process-engine";')


if __name__ == "__main__":
    unittest.main()
