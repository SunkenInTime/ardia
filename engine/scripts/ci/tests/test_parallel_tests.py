import itertools
import pathlib
import re
import subprocess
import sys
import tempfile
import textwrap
import types
import unittest
from unittest import mock

CI = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(CI))

import parallel_tests  # noqa: E402

HEAD = "import os, pathlib, subprocess, sys, tempfile, threading, time, unittest\n"


class RunnerTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="parallel-tests-test-")
        self.addCleanup(scratch.cleanup)
        self.tmp = pathlib.Path(scratch.name)

    def run_tests(self, body, *flags):
        (self.tmp / "test_sample.py").write_text(HEAD + textwrap.dedent(body))
        done = subprocess.run([sys.executable, "-I", CI / "parallel_tests.py", self.tmp, *flags], capture_output=True, text=True, timeout=60)
        return done.returncode, done.stdout + done.stderr

    def statuses(self, out):
        return re.findall(r"^test_sample\.\w+\.(\w+) \.\.\. (\w+)", out, re.M)

    def test_each_way_to_fail_is_named_with_its_output_and_the_rest_still_run(self):
        code, out = self.run_tests("""
            class Sample(unittest.TestCase):
                def test_a_passes(self):
                    print("quiet")
                def test_b_fails(self):
                    os.write(1, b"wrote this first\\n")
                    self.assertEqual(1, 2)
                def test_c_fails_in_a_subtest(self):
                    with self.subTest(case="third"):
                        self.fail("a bad case")
                def test_d_ends_its_process(self):
                    os.write(2, b"last words\\n")
                    os._exit(7)
                def test_e_hangs(self):
                    time.sleep(50)
                @unittest.expectedFailure
                def test_f_passes_by_surprise(self):
                    pass
                @unittest.skip("not here")
                def test_g_is_skipped(self):
                    pass
                def test_h_passes_after_all_that(self):
                    pass
            """, "--workers", "2", "--limit", "2")
        self.assertEqual(code, 1, out)
        self.assertEqual(self.statuses(out), [
            ("test_a_passes", "ok"), ("test_b_fails", "FAIL"), ("test_c_fails_in_a_subtest", "FAIL"), ("test_d_ends_its_process", "FAIL"),
            ("test_e_hangs", "FAIL"), ("test_f_passes_by_surprise", "FAIL"), ("test_g_is_skipped", "skipped"), ("test_h_passes_after_all_that", "ok")])
        for text in ("AssertionError: 1 != 2", "wrote this first", "a bad case", "ended with exit code 7", "last words", "in test_e_hangs",
                     "passed, but is marked as an expected failure", "skipped 'not here'", "Ran 8 tests in", "FAILED (5)"):
            self.assertIn(text, out)
        self.assertNotIn("quiet", out)

    def test_a_thread_left_running_or_an_interrupt_never_holds_up_the_report(self):
        code, out = self.run_tests("""
            class Sample(unittest.TestCase):
                def test_a_leaves_a_thread(self):
                    threading.Thread(target=time.sleep, args=(50,)).start()
                def test_b_leaves_a_thread_and_is_interrupted(self):
                    threading.Thread(target=time.sleep, args=(50,)).start()
                    raise KeyboardInterrupt("stopped here")
                def test_c_starts_a_command_that_reads_its_input(self):
                    self.assertEqual(subprocess.run(["cat"], stdout=subprocess.PIPE).stdout, b"")
            """, "--workers", "1")
        self.assertEqual(code, 1, out)
        self.assertEqual([status for _, status in self.statuses(out)], ["ok", "FAIL", "ok"], out)
        self.assertIn("KeyboardInterrupt: stopped here", out)

    def test_tests_overlap_and_each_worker_has_its_own_temp_folder(self):
        code, out = self.run_tests("""
            class Sample(unittest.TestCase):
                def meet(self, mine, other):
                    here = pathlib.Path(__file__).parent
                    (here / mine).write_text(tempfile.gettempdir())
                    end = time.monotonic() + 20
                    while not (here / other).exists() or not (here / other).read_text():
                        self.assertLess(time.monotonic(), end, "the other test never ran beside this one")
                        time.sleep(0.01)
                    self.assertNotEqual((here / other).read_text(), tempfile.gettempdir())
                    self.assertEqual(os.environ["TMPDIR"], tempfile.gettempdir())
                def test_one(self):
                    self.meet("one", "two")
                def test_two(self):
                    self.meet("two", "one")
            """, "--workers", "2")
        self.assertEqual(code, 0, out)
        self.assertRegex(out, r"Ran 2 tests in [\d.]+s \(2 workers\)\nOK\n")
        self.assertFalse(pathlib.Path((self.tmp / "one").read_text()).exists())

    def test_a_file_that_cannot_load_or_a_folder_without_tests_fails(self):
        code, out = self.run_tests("import missing_module\n")
        self.assertEqual(code, 1, out)
        self.assertIn("missing_module", out)
        code, out = self.run_tests("")
        self.assertEqual(code, 1, out)
        self.assertIn("no tests in", out)


class FakeSelector:
    def __init__(self, picks):
        self.picks, self.keys = iter(picks), []

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False

    def register(self, fileobj, _, data):
        self.keys.append(types.SimpleNamespace(fileobj=fileobj, data=data))

    def unregister(self, fileobj):
        self.keys = [key for key in self.keys if key.fileobj is not fileobj]

    def get_map(self):
        return self.keys

    def select(self):
        return [(self.keys[next(self.picks) % len(self.keys)], 1)]


class ScheduleTest(unittest.TestCase):
    def test_every_finish_order_and_crash_gives_each_test_one_result(self):
        names = ["a", "b", "c", "d"]
        for workers, dies, picks in itertools.product((1, 2, 3, 5), itertools.product((False, True), repeat=4), itertools.product(range(3), repeat=4)):
            started, live, most = [], set(), []
            deadly = {name for name, dead in zip(names, dies) if dead}

            class Worker:
                def __init__(self, *_):
                    self.process = types.SimpleNamespace(stdout=object(), returncode=None)
                    live.add(self)
                    most.append(len(live))

                def start(self, name):
                    assert self.process.returncode is None
                    self.name = name
                    started.append(name)

                def finish(self):
                    self.process.returncode = 1 if self.name in deadly else None
                    return self.name

                def close(self):
                    live.remove(self)

            with mock.patch.object(parallel_tests, "Worker", Worker), \
                    mock.patch.object(parallel_tests.selectors, "DefaultSelector", lambda picks=picks: FakeSelector(picks)):
                results = parallel_tests.run("folder", names, workers, 1, "scratch")
            self.assertEqual((results, started, live), ({name: name for name in names}, names, set()))
            self.assertLessEqual(max(most), workers)
