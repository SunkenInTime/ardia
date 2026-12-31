import ast
import contextlib
import faulthandler
from fnmatch import fnmatchcase
import importlib.util
import inspect
import io
import itertools
import json
import os
import re
import select
import shlex
import shutil
import subprocess
import sys
from pathlib import Path
import tempfile
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lib"))
import scratch_git  # noqa: E402, F401

spec = importlib.util.spec_from_file_location("gpui_tests", Path(__file__).with_name("test-runner.py"))
gpui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gpui)


def remember_checkout_selectors(discover, checkout):
    found = {}

    def remembered(package, root=checkout, *, platform="macos"):
        if root != checkout:
            return discover(package, root, platform=platform)
        key = package, platform, package in gpui.planner_cfg_helpers().MACOS_FILESYSTEM_CRATES
        if key not in found:
            found[key] = discover(package, root, platform=platform)
        return {target: (set(prefixes), set(tests)) for target, (prefixes, tests) in found[key].items()}

    return remembered


gpui.discover_selectors = remember_checkout_selectors(gpui.discover_selectors, gpui.REPO)


MISSED_INTERRUPT = """
import importlib.util, signal, sys, tempfile, threading, time
from pathlib import Path

spec = importlib.util.spec_from_file_location("gpui_tests", sys.argv[1])
gpui = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gpui)
codes = []
running = []
stripped = []
interrupted = threading.Event()
begun = threading.Event()
MODE = sys.argv[3]
STARTS_WORKERS_FROM_A_WORKER = sys.argv[2] in ("strips", "windows")


def workers_ended():
    return not any(thread.name.startswith(("ThreadPoolExecutor", "test-runner-heartbeat")) for thread in threading.enumerate())


def child(*_, **__):
    begun.set()
    if MODE == "late":
        time.sleep(0.5)
    with gpui.tracked_child([sys.executable, "-c", "import time; time.sleep(15)"], "child") as process:
        try:
            if process.wait():
                raise ValueError("stopped")
        finally:
            codes.append(process.wait())
    return ""


def lanes():
    gpui.run_lanes([[child]])


def two_lanes():
    gpui.run_lanes([[child], [child]])


def windows():
    gpui.run_libtest_job = child
    names = list(gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS)
    try:
        gpui.run_windows_tests([gpui.LibtestJob("a", "b", Path("b"), Path("."), names, weight=1)], 2, lambda: None)
    finally:
        codes.extend([] if begun.is_set() else [True])


def beside():
    gpui.run_lanes([], beside=child)


def libtests():
    def lingering(job):
        try:
            return child()
        finally:
            time.sleep(1)

    job = gpui.LibtestJob("a", "b", Path("b"), Path("."), ("first",), weight=1)
    gpui.run_libtest_jobs([job], workers=1, race_limit=1, run_job=lingering)


def heartbeat():
    def lingering(*_):
        stripped.append(None)
        interrupted.wait(30)
        time.sleep(1)
        return []

    gpui.heartbeat_lines = lingering
    codes.append(True)
    with gpui.heartbeat(interval=0.01):
        while not stripped:
            time.sleep(0.01)


def pack(doctests=lambda *_, **__: (0, 0)):
    gpui.run_doctests = doctests
    gpui.pack_with_doctests(child, [], None, None, [], ["a"], None)


def stage():
    gpui.strip_program = lambda: "strip"
    gpui.stage_linux_file = child
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch).resolve()
        with gpui.linux_staging(root, root, {"a"}) as (_, packed, _):
            packed([root / str(name) for name in range(12)], root / "archive", root)


def strips():
    def strip(*_):
        stripped.append(None)
        time.sleep(0.5)

    gpui.strip_program = lambda: "strip"
    gpui.stage_linux_file = strip
    gpui.pack_linux_tests = child
    gpui.run_doctests = lambda *_, **__: (0, 0)
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch).resolve()
        files = [root / str(name) for name in range(240)]
        try:
            with gpui.linux_staging(root, root, {"a"}) as (_, packed, cancel):
                gpui.pack_with_doctests(packed, files, root / "archive", root, [], ["a"], None, cancel=cancel)
        finally:
            codes.append(len(stripped) < len(files))


def failed_build():
    def strip(*_):
        stripped.append(None)
        time.sleep(0.2)

    gpui.strip_program = lambda: "strip"
    gpui.stage_linux_file = strip
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch).resolve()
        try:
            with gpui.linux_staging(root, root, {"a"}) as (linked, _, _):
                for name in range(240):
                    linked(("a", "b"), (root / str(name), root), ("lib",))
                raise ValueError("the build failed")
        finally:
            codes.append(len(stripped) < 240)


def captured():
    try:
        gpui.capture([sys.executable, "-c", "import time; time.sleep(15)"])
    finally:
        codes.extend(process.returncode for process in running)


def cargo():
    try:
        gpui.stream_cargo([sys.executable, "-c", "import time; time.sleep(15)"], print, None)
    finally:
        codes.extend(process.returncode for process in running)


def failed_doctests(*_, **__):
    while not gpui.ACTIVE_PROCESSES:
        time.sleep(0.01)
    raise ValueError("a doctest failed")


def listing():
    gpui.list_libtests = child
    gpui.list_binaries_parallel([(Path("a"), Path(".")), (Path("b"), Path("."))])


def macos(wait):
    def run(packages, output, streaming, **_):
        future = streaming.native.submit(child)
        if wait == "listed":
            streaming.listed["entry"] = future
        else:
            streaming.attached = future
        streaming.inventory([], [], True, None)

    gpui.run_macos_tests = run
    gpui.run_macos([], None)


def windows_in_place():
    gpui.windows_selectors = lambda *_: {}
    gpui.build_windows_tests = lambda *_, streaming, **__: gpui.wait_for_result(streaming.on_the_desktop(child))
    gpui.run_windows_in_place([], None)


def interrupt():
    while not (gpui.ACTIVE_PROCESSES or stripped):
        time.sleep(0.01)
    running.extend(gpui.ACTIVE_PROCESSES)
    time.sleep(0.5)
    signal.raise_signal(signal.SIGINT)
    interrupted.set()


def interrupt_a_starting_worker(start=threading.Thread.start):
    def interrupted_start(thread):
        start(thread)
        if threading.current_thread() is threading.main_thread() and thread.name.startswith(("ThreadPoolExecutor", "test-runner")):
            threading.Thread.start = start
            while not (STARTS_WORKERS_FROM_A_WORKER or (begun.is_set() if MODE == "late" else gpui.ACTIVE_PROCESSES or stripped)):
                time.sleep(0.01)
            interrupted.set()
            signal.raise_signal(signal.SIGINT)

    threading.Thread.start = interrupted_start


def interrupt_a_starting_child(popen=gpui.subprocess.Popen):
    def interrupted_popen(*args, **options):
        gpui.subprocess.Popen = popen
        running.append(popen(*args, **options))
        signal.raise_signal(signal.SIGINT)
        return running[0]

    gpui.subprocess.Popen = interrupted_popen


signal.signal(signal.SIGINT, signal.default_int_handler)
if MODE == "child":
    interrupt_a_starting_child()
elif MODE != "running":
    interrupt_a_starting_worker()
elif not sys.argv[2].startswith("failed"):
    threading.Thread(target=interrupt, name="interrupt", daemon=True).start()
try:
    {
        "lanes": lanes, "two lanes": two_lanes, "windows": windows, "beside": beside, "libtests": libtests, "heartbeat": heartbeat, "pack": pack, "stage": stage, "listing": listing, "strips": strips,
        "failed doctests": lambda: pack(failed_doctests), "failed build": failed_build,
        "cargo": cargo, "captured": captured, "captured beside": lambda: gpui.run_lanes([], beside=captured),
        "macos listed": lambda: macos("listed"), "macos attached": lambda: macos("attached"),
        "windows in place": windows_in_place,
    }[sys.argv[2]]()
    print("not interrupted")
except BaseException as error:
    ended = "" if workers_ended() else ", a worker still running"
    print(type(error).__name__, "children stopped" if codes and all(codes) and not ended else f"children exited {codes}{ended}")
"""


ET_EMPTY = SimpleNamespace(iter=lambda tag: [])
MODULE = re.compile(r"mod(?<!\wmod)\s+(\w+)\s*([;{])")
INCLUDED_SOURCE = re.compile(r"include!(?<!\winclude!)\s*\(\s*\"([^\"]+\.rs)\"\s*\)")


def crate_roots(crate, files):
    manifest = (crate / "Cargo.toml").read_text()
    named = {crate / path for path in re.findall(r'^path\s*=\s*"([^"]+\.rs)"', manifest, re.MULTILINE)}
    defaults = {crate / "build.rs", crate / "src" / "lib.rs", crate / "src" / "main.rs"}
    for folder in ("tests", "benches", "examples", "src/bin"):
        defaults.update((crate / folder).glob("*.rs"))
        defaults.update((crate / folder).glob("*/main.rs"))
    return sorted(path for path in named | defaults if path in files)


def rust_files_built_off_macos(planner, root):
    files = {
        root / path for path in subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=root, capture_output=True, check=True,
        ).stdout.decode().split("\0")
        if path.endswith(".rs") and (root / path).is_file()
    }
    workspace = re.search(r"^members\s*=\s*\[(.*?)\]", (root / "Cargo.toml").read_text(), re.MULTILINE | re.DOTALL)
    members = re.findall(r'"([^"]+)"', workspace.group(1)) if workspace else []
    crates = sorted(root / member for member in members if (root / member / "Cargo.toml").is_file())
    names = {
        crate: re.search(r'^name\s*=\s*"([^"]+)"', (crate / "Cargo.toml").read_text(), re.MULTILINE)
        for crate in crates
    }
    packages = {
        crate.relative_to(root).as_posix(): {"name": found.group(1), "dependencies": []}
        for crate, found in names.items() if found
    }
    full = planner.plan(packages, [], full=True)
    built_off_macos = set(full["linux_crates_csv"].split(",")) | set(full["windows_test_crates_csv"].split(","))
    reached = {}

    def walk(path, allowed: frozenset[str], folder):
        if not allowed or path not in files:
            return
        text = path.read_text(errors="replace")
        effective = allowed & planner.file_inner_allowed_os(text)
        previous = reached.get(path, frozenset())
        if effective <= previous:
            return
        reached[path] = previous | effective
        modules = [(found, planner.attributes_before(text, found.start())) for found in MODULE.finditer(text)]
        inline = [
            (found.end() - 1, planner.brace_end(text, found.end() - 1), (found.group(1), attributes), planner.attr_allowed_os(attributes))
            for found, attributes in modules if found.group(2) == "{"
        ]
        for found, attributes in modules:
            if found.group(2) != ";":
                continue
            name = found.group(1)
            enclosing = sorted((module for module in inline if module[0] < found.start() < module[1]), key=lambda module: module[0])
            scope = Path(planner.inline_module_scope(path, folder, [module[2] for module in enclosing]))
            child_allowed = effective
            for module in enclosing:
                child_allowed &= module[3]
            base = scope if enclosing else path.parent
            for rel, platforms in planner.module_paths(attributes):
                path_allowed = child_allowed & platforms
                if rel:
                    child = Path(os.path.normpath(base / rel))
                    walk(child, path_allowed, child.parent)
                else:
                    walk(scope / f"{name}.rs", path_allowed, scope / name)
                    walk(scope / name / "mod.rs", path_allowed, scope / name)
        for found in INCLUDED_SOURCE.finditer(text):
            attributes = planner.attributes_before(text, found.start())
            included = Path(os.path.normpath(path.parent / found.group(1)))
            walk(included, effective & planner.attr_allowed_os(attributes), included.parent)

    for crate in crates:
        found = names.get(crate)
        if not found or found.group(1) not in built_off_macos:
            continue
        harnesses = set(gpui.MACOS_HARNESSES.get(found.group(1), ())) | {
            harness for package, harness in gpui.MACOS_ATTACHED_HARNESSES if package == found.group(1)
        }
        for start in crate_roots(crate, files):
            target = start.parent if start.name == "main.rs" else start
            macos = target.parent == crate / "tests" and target.stem in harnesses
            walk(start, frozenset({"macos"}) if macos else planner.ALL_OS, start.parent)
    owned = {crate for crate in crates if names.get(crate) and names[crate].group(1) in built_off_macos}
    problems = []
    for path in sorted(files):
        relative = path.relative_to(root).as_posix()
        if not planner.mac_only(relative) or not any(path.is_relative_to(crate) for crate in owned):
            continue
        if path not in reached:
            problems.append(f"{relative} is reached from no crate root this check reads")
        elif reached[path] != {"macos"}:
            problems.append(f"{relative} builds on Linux or Windows")
    return problems


class CoverageTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.reports = Path(temporary.name)

    def write(self, name, expected, passed, ignored=(), doctests=0, shard=None, listed=None):
        path = self.reports / f"{name}.json"
        report = {
            "expected": sorted(expected),
            "passed": sorted(passed),
            "ignored": sorted(ignored),
            "doctests": doctests,
            "ignored_doctests": 0,
        }
        if shard is not None:
            report["shard"] = list(shard)
            report["listed"] = sorted(expected if listed is None else listed)
        path.write_text(json.dumps(report))
        return path

    def test_focused_macos_reuses_combined_flags_and_excludes_incidental_suites(self):
        packages = ["ui", "shell", "hotpatch", "theme", "browsing"]
        harness = ("gpui_platform", "attached_macos")
        macos = self.reports / "macos.json"
        builds, lists, runs = [], [], []
        portable = "ui/ui/report::identity::tests::identity_is_stable_and_case_insensitive"
        native = "tests::native_menus::the_overflow_menu_matches_the_old_one"
        selected = {f"ui/ui/{native}", "hotpatch/ardia-hotpatch/hotpatch"}
        active = set()

        def build(flags, expected, *, target_flags=("--lib", "--bins", "--tests"), active_artifacts, **options):
            self.assertNotIn("--tests", target_flags)
            builds.append(["--locked", *flags, *target_flags])
            exe = self.reports / target_flags[-1]
            active.add(exe)
            active_artifacts.add(exe)
            standard = [
                ("ui", "ui", ("lib",), self.reports / "ui", self.reports),
                ("hotpatch", "ardia-hotpatch", ("bin",), self.reports / "hotpatch", self.reports),
                ("ui", "unselected", ("test",), self.reports / "collision", self.reports),
            ]
            return {pair: (exe, self.reports) for pair in expected}, standard

        def listing(exe, manifest, *, ignored=False):
            lists.append((exe.name, ignored))
            self.assertEqual(manifest, self.reports)
            if exe.name == "ui":
                return ["ignored"] if ignored else [native, portable.split("/")[-1], "ignored"]
            self.assertEqual(exe.name, "hotpatch")
            return [] if ignored else ["hotpatch"]

        def run(jobs, *, workers, race_limit, reserved_lanes, cancelled, note, gpu):
            self.assertFalse(cancelled.is_set())
            self.assertFalse(reserved_lanes)
            self.assertEqual(race_limit, 1)
            runs.extend(job.identity(name) for job in jobs for name in job.names)
            return set(runs)

        workspace = gpui.workspace_packages()
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "workspace_packages", return_value=workspace))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
            stack.enter_context(patch.object(gpui, "list_libtests", side_effect=listing))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", side_effect=run))
            stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
            harness_run = stack.enter_context(patch.object(gpui, "run_harness_binary"))
            prune = stack.enter_context(patch.object(gpui, "prune_stale_artifacts"))
            compiler = stack.enter_context(patch.object(gpui, "prune_compiler_outputs"))
            gpui.run_macos(packages, macos, run_attached=True, prune_stale=True)
            incomplete = self.write("linux", [], [], shard=(1, 1))
            with self.assertRaisesRegex(ValueError, portable):
                gpui.verify(macos, [incomplete])
            linux = self.write("linux", [portable], [portable], shard=(1, 1))
            gpui.verify(macos, [linux])
            with self.assertRaisesRegex(ValueError, "uncovered test"):
                gpui.verify(macos)
        self.assertEqual(builds, [[
            "--locked", *gpui.package_flags(["ui", "hotpatch"], [harness]),
            "--lib", "--bin", "ardia-hotpatch", "--test", "attached_macos", "--test", "integration",
        ]])
        self.assertCountEqual(lists, [(exe, ignored) for exe in ("ui", "hotpatch") for ignored in (False, True)])
        self.assertCountEqual(runs, selected)
        prune.assert_called_once_with(
            active,
            focused_packages={"shell", "hotpatch", "theme", "browsing"},
            test_cache=True,
        )
        compiler.assert_called_once_with(gpui.target_root() / "debug", test_artifacts=active, macos=True)
        self.assertEqual(len(active), 1)
        harness_run.assert_called_once()
        selected.add("gpui_platform/attached_macos/@harness")
        self.assertEqual(json.loads(macos.read_text()), gpui.report(
            selected | {portable}, {"ui/ui/ignored"}, selected,
        ))

    def test_macos_prune_packages_prunes_focused_crates_while_preserving_skipped_harnesses(self):
        pkgs = ["app", "ui", "gpui_platform", "theme"]
        self.assertEqual(
            gpui.macos_prune_packages(pkgs, []),
            {"app", "theme"},
        )
        self.assertEqual(
            gpui.macos_prune_packages(pkgs, [("ui", "shots")]),
            {"app", "theme"},
        )
        self.assertEqual(
            gpui.macos_prune_packages(pkgs, [("ui", "scale"), ("ui", "shots")]),
            {"app", "ui", "theme"},
        )
        self.assertEqual(
            gpui.macos_prune_packages(pkgs, [("gpui_platform", "attached_macos")]),
            {"app", "gpui_platform", "theme"},
        )
        self.assertEqual(
            gpui.macos_prune_packages(pkgs, [], all_tests=True),
            set(pkgs),
        )

    def test_focused_stream_preserves_portable_inventory_and_ignores_incidental_targets(self):
        entries = [("ui", name, (kind,), self.reports / name, self.reports)
                   for name, kind in (("ui", "lib"), ("collision", "test"), ("shots", "test"))]
        ran = []
        def build(*args, on_executable, **kwargs):
            for pkg, target, kinds, exe, folder in entries:
                on_executable((pkg, target), (exe, folder), kinds)
            return {}, entries

        def run(job, *, cancelled):
            ran.extend(job.names)
            return {job.identity(name) for name in job.names}

        selectors = {"ui": {"ui": (["native::"], []), "shots": ([""], [])}}
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "workspace_packages", return_value={}))
            stack.enter_context(patch.object(gpui, "focused_selectors", return_value=selectors))
            stack.enter_context(patch.object(gpui, "focused_test_batches", return_value=[(["ui"], ["--lib"], [])]))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
            lists = stack.enter_context(patch.object(gpui, "list_libtests", side_effect=[["ignored"], ["native::one", "portable", "ignored"]]))
            stack.enter_context(patch.object(gpui, "run_libtest_job", side_effect=run))
            mac = self.reports / "focused.json"
            gpui.run_macos(["ui"], mac)
            self.assertEqual(ran, ["native::one"])
            self.assertEqual([call.args[0].name for call in lists.call_args_list], ["ui", "ui"])
            native, portable, ignored = [f"ui/ui/{name}" for name in ("native::one", "portable", "ignored")]
            self.assertEqual(json.loads(mac.read_text()), gpui.report([native, portable], [ignored], [native]))
            gpui.verify(mac, [self.write("linux", [portable], [portable], shard=(1, 1))])

    def test_focused_macos_runs_each_window_harness_once_outside_libtest(self):
        macos = self.reports / "macos.json"
        pairs = [("gpui_macos", "question_keeps_keyboard"), ("gpui_macos", "window_zoom")]
        built = {pair: (self.reports / pair[1], self.reports) for pair in pairs}
        standard = [(*pair, ("test",), *built[pair]) for pair in pairs]
        with patch.object(gpui, "build_all_tests", return_value=(built, standard)) as build, \
                patch.object(gpui, "list_libtests") as listing, \
                patch.object(gpui, "run_harness_binary", return_value="") as run, contextlib.redirect_stdout(io.StringIO()):
            gpui.run_macos(["gpui_macos"], macos)
        build.assert_called_once()
        self.assertEqual(build.call_args.args[1], pairs)
        self.assertEqual(build.call_args.kwargs["target_flags"], ["--lib", "--test", "question_keeps_keyboard", "--test", "window_zoom"])
        listing.assert_not_called()
        self.assertEqual(sorted(call.args[0].name for call in run.call_args_list), ["question_keeps_keyboard", "window_zoom"])
        self.assertEqual(json.loads(macos.read_text())["passed"], [f"gpui_macos/{name}/@harness" for _, name in pairs])

    def test_macos_serial_groups_and_process_global_tests_run_alone(self):
        serial = ["bundle_script::one", "tests::bundle_script::two", "tests::secret_service_read"]
        isolated = ["dev_hot_tokens::reload", "platform::dev_hot_tokens::watch", "profile_move_decline::dialog", "pip_auto_reopen::one", "pip_document_window::two"]
        isolated += ["race_lab::one", "race_lab::two"]
        ordinary = [f"ordinary_{i}" for i in range(48)]
        names = serial + isolated + ordinary
        standard = [("app", "integration", ("test",), Path("app"), self.reports)]
        with patch.object(gpui, "list_libtests", side_effect=lambda *a, ignored=False: [] if ignored else names):
            jobs, expected, ignored = gpui.macos_libtest_jobs(standard, ["app"])
        self.assertCountEqual([job.names for job in jobs if job.race], [[name] for name in serial])
        self.assertCountEqual([name for job in jobs for name in job.names], names)
        for name in isolated:
            self.assertIn([name], [job.names for job in jobs if not job.race])
        self.assertEqual([len(job.names) for job in jobs if len(job.names) > 1], [8] * 6)
        with patch.object(gpui, "list_libtests", side_effect=[[], ordinary]):
            library = [("app", "app", ("lib",), Path("app"), self.reports)]
            batches, _, _ = gpui.macos_libtest_jobs(library, ["app"])
        self.assertEqual([len(job.names) for job in batches], [24, 24])
        with patch.object(gpui, "list_libtests", side_effect=[[], ordinary]):
            linux, _, _ = gpui.linux_libtest_jobs(standard, ["app"])
        self.assertEqual([len(job.names) for job in linux], [4] * 12)
        self.assertEqual(expected, {f"app/integration/{name}" for name in names})
        self.assertFalse(ignored)

    def test_macos_engine_probes_start_alone_with_the_two_pip_builds_first(self):
        pip = ["macos::pip_auto_reopen::case", "macos::pip_document_window::case"]
        other = [f"macos::other::case_{i}" for i in range(7)]
        probes = other + pip
        portable = [f"portable_{i:02}" for i in range(24)]
        standard = [("engine", "integration", ("test",), Path("engine"), self.reports)]
        selectors = {"engine": {"integration": (["macos::"], [])}}
        for focused in (False, True):
            with patch.object(gpui, "list_libtests", side_effect=[[], probes + portable]):
                jobs, expected, _ = gpui.macos_libtest_jobs(standard, ["engine"], focused=focused, selectors=selectors)
            self.assertEqual(expected, {f"engine/integration/{name}" for name in probes + portable})
            self.assertCountEqual([job.names for job in jobs], [[n] for n in probes] + ([] if focused else [portable]))
            self.assertFalse(any(job.race for job in jobs))
            queue = gpui.LibtestQueue(1)
            queue.add([gpui.LibtestJob("ui", "ui", Path("ui"), self.reports, portable)])
            queue.add(jobs)
            self.assertCountEqual([queue.take().names for _ in pip], [[n] for n in pip])
            self.assertCountEqual([queue.take().names for _ in other], [[n] for n in other])

    def test_macos_starts_heavy_integration_chunks_first_without_changing_inventory(self):
        bundle = "platform::bundle_script::"
        packaging = bundle + "packaging_without_chromium_makes_a_signed_app"
        concurrent = bundle + "two_builds_into_one_folder_both_finish_with_a_signed_app"
        files = [f"platform::control_files::case_{i}" for i in range(8)]
        toast = "platform::toast_icons::the_copied_check_reveal_blends"
        ordinary = [toast] + [f"menu_marks::case_{i}" for i in range(18)]
        serial = [bundle + "help", packaging, concurrent]
        isolated = "dev_hot_tokens::reload"
        names = sorted(files + ordinary + serial + [isolated, "portable"])
        ui = [f"ui_{i}" for i in range(48)]
        app = ["platform::adversarial_tests::macos::adversarial_sqlite_and_plist_importers",
               "platform::update_prewarm::tests::an_incomplete_teardown_keeps_parked_installs"]
        standard = [
            ("app", "app", ("lib",), Path("lib"), self.reports),
            ("app", "integration", ("test",), Path("app"), self.reports),
            ("ui", "ui", ("lib",), Path("ui"), self.reports),
        ]
        selectors = {
            "app": {"integration": (["control_", "platform::", "menu_", "dev_"], []), "app": ([""], [])},
            "ui": None,
        }
        listings = {
            (Path("lib"), True): [], (Path("lib"), False): app,
            (Path("app"), True): ["ignored"], (Path("app"), False): names + ["ignored"],
            (Path("ui"), True): [], (Path("ui"), False): ui,
        }
        for focused in (False, True):
            with patch.object(gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False, **_kw: listings[exe, ignored]):
                jobs, expected, ignored = gpui.macos_libtest_jobs(standard, list(selectors), focused=focused, selectors=selectors)
            inventory = {f"app/integration/{n}" for n in names} | {f"ui/ui/{n}" for n in ui}
            inventory.update(f"app/app/{n}" for n in app)
            self.assertEqual(expected, inventory)
            self.assertEqual(ignored, {"app/integration/ignored"})
            selected = inventory - ({"app/integration/portable"} if focused else set())
            self.assertCountEqual([job.identity(n) for job in jobs for n in job.names], selected)
            self.assertCountEqual([job.names for job in jobs if job.race], [[n] for n in serial])
            self.assertIn([isolated], [job.names for job in jobs])
            order = []
            first_wave = threading.Barrier(3, timeout=5)

            def run(job):
                order.append(job)
                if len(order) <= 3:
                    first_wave.wait()
                return {job.identity(n) for n in job.names}

            with contextlib.redirect_stdout(io.StringIO()):
                passed = gpui.run_libtest_jobs(jobs[::-1], workers=3, race_limit=1, run_job=run)
            self.assertEqual(passed, selected)
            self.assertEqual([job.names for job in order if job.race], [[packaging], [concurrent], [bundle + "help"]])
            first = {name for job in order[:3] for name in job.names}
            self.assertTrue({packaging, toast, *app} <= first)
            self.assertTrue(first.intersection(files))
            self.assertTrue(all(len(job.names) <= 8 for job in jobs if job.target == "integration"))
            ui_weight = max(job.weight for job in jobs if job.package == "ui")
            self.assertTrue(all(job.weight > ui_weight for job in jobs if set(job.names).intersection(files)))

    def test_macos_folder_watch_waits_start_before_ordinary_app_chunks(self):
        waits = [f"platform::folder_watch::tests::{name}" for name in (
            "nested_missing_target_ignores_sibling_subdirs_and_delivers_after_step_down",
            "writes_beside_a_missing_folder_are_ignored_until_it_appears",
            "writing_into_a_watched_folder_reports_that_folder",
        )]
        names = [f"ordinary_{index}" for index in range(93)] + waits
        standard = [("app", "app", ("lib",), Path("app"), self.reports)]
        with patch.object(gpui, "list_libtests", side_effect=[[], names]):
            jobs, _, _ = gpui.macos_libtest_jobs(standard, ["app"])
        queue = gpui.LibtestQueue(1)
        queue.add(jobs)
        self.assertEqual([queue.take().names[-1] for _ in waits], waits)
        self.assertEqual([job.names for job in jobs], gpui.libtest_chunks(names, 24))

    def test_profiled_app_outliers_each_precede_full_chunks_only_on_macos(self):
        outliers = gpui.MACOS_APP_SINGLETON_WEIGHTS
        self.assertEqual(len(outliers), 13)
        self.assertEqual(sorted(outliers, key=outliers.get, reverse=True)[:3], [
            "platform::adversarial_tests::macos::adversarial_sqlite_and_plist_importers_cover_all_five_browsers_without_leaks",
            "platform::power_up::platform::glow_timing::the_intro_shows_every_frame_at_120_hz_and_pauses_through_a_stall",
            "platform::update_prewarm::tests::an_incomplete_teardown_keeps_parked_installs_until_their_own_deadline",
        ])
        ordinary = [f"ordinary_{index}" for index in range(48)]
        names = ordinary + list(outliers)
        standard = [("app", "app", ("lib",), Path("app"), self.reports)]
        with patch.object(gpui, "list_libtests", side_effect=[[], names, [], names]):
            jobs, expected, _ = gpui.macos_libtest_jobs(standard, ["app"])
            linux, portable, _ = gpui.linux_libtest_jobs(standard, ["app"])
        self.assertEqual(expected, portable)
        self.assertEqual(len(expected), len(names))
        self.assertTrue(all(len(job.names) > 1 for job in linux))
        order = []
        with contextlib.redirect_stdout(io.StringIO()):
            gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, run_job=lambda job: order.append(job.names) or set())
        self.assertEqual(order[:len(outliers)], [[n] for n in sorted(outliers, key=outliers.get, reverse=True)])
        self.assertCountEqual([n for chunk in order[len(outliers):] for n in chunk], ordinary)

    def test_macos_isolates_and_prioritizes_slow_gpui_apple_and_kept_panels_tests(self):
        hidden = "metal_renderer::tests::a_hidden_window_keeps_exactly_its_current_chrome"
        kept = "macos::kept_panels::a_save_panel_still_answers_when_its_window_closes"
        pip_reopen = "macos::pip_auto_reopen::a_closed_auto_pip_stays_closed"
        pip_doc = "macos::pip_document_window::a_document_pip_window_never_activates"
        other_probe = "macos::code_range::armed_panels_never_symbolicate_the_main_thread_stack"
        apple_names = [f"fast_{i}" for i in range(44)] + [hidden]
        engine_names = [other_probe, pip_doc, pip_reopen, kept]
        standard = [
            ("gpui_apple", "gpui_apple", ("lib",), Path("gpui_apple"), self.reports),
            ("engine", "integration", ("test",), Path("integration"), self.reports),
        ]
        listings = {"integration": engine_names, "gpui_apple": apple_names}
        with patch.object(
            gpui,
            "list_libtests",
            side_effect=lambda exe, _dir, *, ignored=False, **_kw: [] if ignored else listings[exe.name],
        ):
            jobs, expected, _ = gpui.macos_libtest_jobs(standard, ["engine", "gpui_apple"])
        self.assertEqual(len(expected), len(apple_names) + len(engine_names))
        by_names = {tuple(job.names): job for job in jobs}
        self.assertIn((hidden,), by_names)
        self.assertEqual(by_names[(kept,)].weight, 1400)
        self.assertEqual(by_names[(hidden,)].weight, 1000)
        self.assertEqual(by_names[(pip_reopen,)].weight, 600)
        self.assertEqual(by_names[(pip_doc,)].weight, 500)
        self.assertEqual(by_names[(other_probe,)].weight, 55)
        self.assertFalse(gpui.can_overlap_attached(by_names[(hidden,)], ("lib",)))
        queue = gpui.LibtestQueue(1)
        queue.add(jobs)
        first_four = [tuple(queue.take().names) for _ in range(4)]
        self.assertEqual(first_four, [(kept,), (hidden,), (pip_reopen,), (pip_doc,)])

    def test_macos_release_deferred_batches_libtests_by_global_weight(self):
        hidden = "metal_renderer::tests::a_hidden_window_keeps_exactly_its_current_chrome"
        kept = "macos::kept_panels::a_save_panel_still_answers_when_its_window_closes"
        pip_reopen = "macos::pip_auto_reopen::a_closed_auto_pip_stays_closed"
        listings = {
            "app_integration": ["platform::coordinator::fast_one", "platform::coordinator::fast_two"],
            "engine_integration": [pip_reopen, kept],
            "gpui_apple": ["fast_apple", hidden],
        }
        started = []
        gate = threading.Event()
        both_started = threading.Event()
        lock = threading.Lock()

        def fake_run(job, **_kw):
            with lock:
                started.append(tuple(job.names))
                if len(started) == 2:
                    both_started.set()
            gate.wait(5)
            return {job.identity(name) for name in job.names}

        with gpui.ThreadPoolExecutor(max_workers=2) as pool, \
                gpui.ThreadPoolExecutor(max_workers=2) as workers, \
                gpui.ThreadPoolExecutor(max_workers=1) as listing, \
                gpui.ThreadPoolExecutor(max_workers=1) as native, \
                patch.object(
                    gpui,
                    "list_libtests",
                    side_effect=lambda exe, _dir, *, ignored=False, **_kw: [] if ignored else listings[exe.name],
                ), \
                patch.object(gpui, "run_libtest_job", side_effect=fake_run), \
                contextlib.redirect_stdout(io.StringIO()):
            streaming = gpui.MacosTests(
                pool, pool,
                listing,
                workers,
                native,
                ["app", "engine", "gpui_apple"],
                [("gpui_platform", "attached_macos")],
            )
            streaming.start(("app", "integration"), (Path("app_integration"), self.reports), ("test",))
            streaming.start(("engine", "integration"), (Path("engine_integration"), self.reports), ("test",))
            streaming.start(("gpui_apple", "gpui_apple"), (Path("gpui_apple"), self.reports), ("lib",))
            with patch.object(streaming.queue, "add", wraps=streaming.queue.add) as add_spy:
                streaming.release_deferred()
                self.assertEqual(add_spy.call_count, 1)
            self.assertTrue(both_started.wait(5))
            self.assertEqual(set(started[:2]), {(hidden,), (kept,)})
            gate.set()
            for future in streaming.early:
                future.result()

    def test_macos_empty_focus_never_falls_back_to_workspace_tests(self):
        with patch.object(gpui, "build_all_tests", return_value=({}, [])) as build, \
                patch.object(gpui, "list_libtests") as listing, \
                patch.object(gpui, "run_libtest_jobs") as run, contextlib.redirect_stdout(io.StringIO()):
            macos = self.reports / "macos.json"
            gpui.run_macos(["theme", "browsing"], macos, unify_packages=["gpui_apple"])
            gpui.verify(macos)
        build.assert_not_called()
        listing.assert_not_called()
        run.assert_not_called()

    def test_macos_all_tests_keeps_one_unfiltered_build_list_and_run(self):
        packages = ["theme", "browsing"]
        flags = gpui.package_flags([*packages, "test-features"])
        name = "theme/theme/portable"
        exe = self.reports / "theme"
        standard = [("theme", "theme", ("lib",), exe, self.reports)]
        with patch.object(gpui, "build_all_tests", return_value=({}, standard)) as build, \
                patch.object(gpui, "list_libtests", side_effect=[[], ["portable"]]) as listing, \
                patch.object(gpui, "run_libtest_jobs", return_value={name}) as run, \
                patch.object(gpui, "discover_selectors") as discover, contextlib.redirect_stdout(io.StringIO()):
            macos = self.reports / "macos.json"
            gpui.run_macos(packages, macos, all_tests=True, unify_packages=["gpui_apple"])
            gpui.verify(macos)
        discover.assert_not_called()
        build.assert_called_once_with(flags, [], require_translate_shim=False, active_artifacts=None,
                                      on_executable=unittest.mock.ANY, cancelled=unittest.mock.ANY)
        self.assertEqual(listing.call_count, 2)
        run.assert_called_once()
        self.assertEqual([job.exe for job in run.call_args.args[0]], [exe])
        self.assertEqual(json.loads(macos.read_text()), gpui.report([name], [], [name]))

    def test_macos_focused_only_filters_inventory_for_standalone_verify(self):
        self.assertIn("platform", gpui.MACOS_ONLY_TEST_CRATES)
        app_direct = gpui.discover_selectors("app", platform="macos")["app"][1]
        self.assertIn(("popup_host::conformance", "native_host_matches_the_current_desktop"), app_direct)
        self.assertIn(("host_window::conformance", "native_bridge_conforms_for_absent_windows_and_current_capabilities"), app_direct)
        packages = ["platform", "sync"]
        platform_exe = self.reports / "platform"
        sync_exe = self.reports / "sync"
        standard = [
            ("platform", "platform", ("lib",), platform_exe, self.reports),
            ("sync", "sync", ("lib",), sync_exe, self.reports),
        ]
        listings = {
            (platform_exe, True): ["conformance::ignored"],
            (platform_exe, False): ["conformance::native", "conformance::ignored"],
            (sync_exe, True): ["platform::ignored", "portable::ignored"],
            (sync_exe, False): ["platform::native", "portable::unit", "platform::ignored", "portable::ignored"],
        }
        expected_run = [
            "platform/platform/conformance::native",
            "sync/sync/platform::native",
        ]
        expected_ignored = [
            "platform/platform/conformance::ignored",
            "sync/sync/platform::ignored",
        ]
        for streamed in (False, True):
            with self.subTest(streamed=streamed):
                def build_side_effect(*args, **kwargs):
                    if streamed and kwargs.get("on_executable"):
                        for pkg, target, kinds, exe, folder in standard:
                            kwargs["on_executable"]((pkg, target), (exe, folder), kinds)
                    return {}, standard

                ran = []

                def run_one(job, **kwargs):
                    identities = {job.identity(name) for name in job.names}
                    ran.extend(sorted(identities))
                    return identities

                with patch.object(gpui, "build_all_tests", side_effect=build_side_effect), \
                        patch.object(gpui, "list_libtests", side_effect=lambda exe, _dir, ignored=False, **kw: listings[(exe, ignored)]), \
                        patch.object(gpui, "run_libtest_job", side_effect=run_one), \
                        contextlib.redirect_stdout(io.StringIO()):
                    macos = self.reports / f"macos-focused-{streamed}.json"
                    gpui.run_macos(packages, macos, focused_only=True)
                    gpui.verify(macos)
                self.assertCountEqual(ran, expected_run)
                self.assertEqual(json.loads(macos.read_text()), gpui.report(expected_run, expected_ignored, expected_run))
        with self.assertRaisesRegex(ValueError, "--all-tests and --focused-only"):
            gpui.run_macos(packages, self.reports / "conflict.json", all_tests=True, focused_only=True)

    def test_macos_rejects_missing_and_unexpected_passes_before_writing_report(self):
        standard = [("theme", "theme", ("lib",), Path("theme"), self.reports)]
        output = self.reports / "missing.json"
        with patch.object(gpui, "build_all_tests", return_value=({}, standard)), \
                patch.object(gpui, "list_libtests", side_effect=[[], ["required"]]), \
                patch.object(gpui, "run_libtest_jobs", return_value={"extra"}), \
                self.assertRaisesRegex(ValueError, "macos: missing .*required.*unexpected .*extra"):
            gpui.run_macos(["theme"], output, all_tests=True)
        self.assertFalse(output.exists())

    def test_linux_plus_macos_covers_full_macos_inventory(self):
        portable = "state/state/store::save"
        mac_only = "engine/auto_pip_hold/native_hold"
        harness = "ui/shots/@harness"
        macos = self.write("macos", [portable, mac_only, harness], [mac_only, harness])
        linux = self.write("linux", [portable], [portable], doctests=2, shard=(1, 1))
        with contextlib.redirect_stdout(io.StringIO()) as output:
            gpui.verify(macos, [linux])
        self.assertIn("Coverage: 3/3 passed", output.getvalue())
        self.assertIn("offloaded to Linux: 1/3", output.getvalue())

    def test_linux_shards_together_cover_the_macos_inventory(self):
        first = "state/state/store::save"
        second = "ui/ui/sidebar::fold"
        mac_only = "engine/auto_pip_hold/native_hold"
        macos = self.write("macos", [first, second, mac_only], [mac_only])
        listed = [first, second]
        shards = [
            self.write("linux-1", [first], [first], doctests=2, shard=(1, 2), listed=listed),
            self.write("linux-2", [second], [second], shard=(2, 2), listed=listed),
        ]
        with contextlib.redirect_stdout(io.StringIO()) as output:
            gpui.verify(macos, shards)
        self.assertIn("all 2 listed tests passed exactly once across 2 shards", output.getvalue())
        self.assertIn("Linux passed: 2 libtests, 2 doctests", output.getvalue())
        self.assertIn("Coverage: 3/3 passed", output.getvalue())

    def test_a_missing_linux_shard_fails_verification(self):
        first = "state/state/store::save"
        second = "ui/ui/sidebar::fold"
        macos = self.write("macos", [first, second], [])
        only = self.write("linux-1", [first], [first], shard=(1, 2), listed=[first, second])
        with contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(ValueError, "linux: reports from shards \\[\\(1, 2\\)\\]"):
                gpui.verify(macos, [only])

    def test_uncovered_macos_test_fails_verification(self):
        portable = "state/state/store::save"
        missed = "app/app/webkit::hidden_case"
        macos = self.write("macos", [portable, missed], [])
        linux = self.write("linux", [portable], [portable], shard=(1, 1))
        with contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(ValueError, "uncovered test.*webkit::hidden_case"):
                gpui.verify(macos, [linux])

    def test_macos_only_run_verifies_without_linux(self):
        test_a = "app/app/webkit::case"
        macos = self.write("macos", [test_a], [test_a])
        with contextlib.redirect_stdout(io.StringIO()) as output:
            gpui.verify(macos)
        self.assertIn("Coverage: 1/1 passed", output.getvalue())

    def test_missing_explicit_linux_report_fails(self):
        test_a = "app/app/webkit::case"
        macos = self.write("macos", [test_a], [test_a])
        with self.assertRaises(FileNotFoundError):
            gpui.verify(macos, [self.reports / "missing.json"])


class DiscoveryTest(unittest.TestCase):
    def test_conditional_alias_keeps_the_unconditional_test_prefix(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "lib.rs").write_text(
                '#[cfg_attr(feature = "fast", path = "shared.rs")]\nmod desktop;\nmod shared;\n'
            )
            (root / "desktop.rs").touch()
            (root / "shared.rs").write_text(
                '#[cfg(windows)] #[test] fn works() {}\n#[cfg(windows)] mod native {}\n'
            )
            prefixes, direct = gpui.scan_source_tree(root, "windows")
            self.assertEqual(direct, {("shared", "works"), ("desktop", "works")})
            self.assertEqual(prefixes, {"shared::native::", "desktop::native::"})

    def test_cfg_attr_paths_share_the_declared_test_prefix(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "lib.rs").write_text(
                '#[cfg_attr(unix, path = "posix.rs")]\n'
                '#[cfg_attr(not(unix), allow(dead_code), path = "other.rs")]\n'
                'pub(crate) mod desktop;\n'
            )
            for backend in ("posix.rs", "other.rs"):
                (root / backend).write_text("#[test]\nfn works() {}\n")
            prefixes = gpui.resolve_mod_prefixes(root, list(root.glob("*.rs")))
            for backend in ("posix.rs", "other.rs"):
                self.assertEqual(prefixes[(root / backend).resolve()], {"desktop"})
            self.assertNotIn("desktop::", gpui.scan_source_tree(root, "macos")[0])
            self.assertIn("desktop::", gpui.scan_source_tree(root, "windows")[0])
            (root / "lib.rs").write_text('#[cfg_attr(target_os = "linux", path = "posix.rs")] mod desktop;')
            self.assertIn("desktop::", gpui.scan_source_tree(root, "macos")[0])

    def test_focused_macos_selects_only_gates_and_branches_that_differ_from_linux(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "lib.rs"
            for condition, mac, win in (
                ("unix", False, False),
                ("not(windows)", False, False),
                ('any(target_os = "macos", target_os = "linux")', False, False),
                ('target_os = "macos"', True, False),
                ('not(any(target_os = "linux", windows))', True, False),
                ("windows", False, True),
                ("not(unix)", False, True),
            ):
                with self.subTest(condition=condition):
                    source.write_text(
                        f'#[cfg({condition})] mod gated {{ #[test] fn nested() {{}} }}\n'
                        f'#[cfg({condition})] #[test] fn direct() {{}}\n'
                        f'#[cfg_attr({condition}, allow(dead_code))] #[test] fn attr() {{}}\n'
                        f'#[test] fn body() {{ #[cfg({condition})] work(); }}\n'
                    )
                    for platform, selected in (("macos", mac), ("windows", win)):
                        prefixes, direct = gpui.scan_source_tree(source, platform)
                        self.assertEqual(prefixes, {"gated::"} if selected else set())
                        self.assertEqual(direct, {("", fn) for fn in ("direct", "attr", "body")} if selected else set())
                    source.write_text(f'#![cfg({condition})]\n#[test] fn inner() {{}}')
                    self.assertEqual(gpui.scan_source_tree(source, "macos")[0], {""} if mac else set())
            source.write_text(
                '#[cfg_attr(unix, allow(dead_code))] mod shared {}\n'
                '#[cfg_attr(target_os = "macos", allow(dead_code))] mod native {}\n'
                '#[cfg(unix)] mod posix {\n'
                '    #[test] fn shared() { if cfg!(unix) {} }\n'
                '    #[test] fn darwin() { if cfg!(target_os = "macos") {} }\n'
                '    #[test] fn fallback() { if cfg!(target_os = "linux") {} }\n'
                '}\n'
            )
            self.assertEqual(gpui.scan_source_tree(source, "macos"), (
                {"native::"}, {("posix", "darwin"), ("posix", "fallback")},
            ))

    def test_darwin_filesystem_and_vault_calls_keep_native_coverage(self):
        fs = gpui.discover_selectors("fs")
        for module in ("posix", "beneath", "opened_file", "atomic", "file_coordination"):
            self.assertTrue(gpui.is_selected(fs, "fs", f"{module}::tests::example"))
        sync = gpui.discover_selectors("sync")
        self.assertTrue(gpui.is_selected(sync, "sync", "tests::vault_creation_write_and_read_safety_guards"))
        self.assertFalse(gpui.is_selected(sync, "sync", "tests::an_ordinary_portable_test"))

    def test_filesystem_sensitive_tests_run_on_macos_without_another_test_binary(self):
        for package, target, names in (
            ("app", "app", (
                "cli::tests::a_case_alias_or_link_of_the_installed_folder_is_the_installed_folder",
                "cli::tests::a_missing_folder_behind_a_linked_parent_matches_the_launchers_readlink_m",
                "download_mover::tests::swaps_missing_files_hard_links_strays_and_renamed_staging",
                "private_folder::tests::a_folder_reached_through_a_link_others_can_swap_is_left_alone",
                "extensions::staging::unix::tests::a_staging_folder_that_is_a_link_or_open_to_others_is_refused",
            )),
            ("app", "integration", ("coordinator::unix_control_socket_file_safety_and_drop",)),
            ("fs", "fs", ("opened_file::tests::the_opened_path_names_the_file_behind_the_descriptor",)),
            ("import-readers", "import_readers", (
                "sqlite::tests::a_database_or_its_sidecar_linked_out_of_the_profile_is_not_read",
            )),
            ("profile", "profile", ("stuck_note::tests::a_link_is_never_followed_to_read_or_to_write",)),
            ("sync", "sync", ("store::migrate::tests::discarding_never_follows_a_linked_legacy_copy",)),
            ("ui", "ui", (
                "primitives::file_drag::tests::a_folder_symlink_repointed_after_the_download_landed_is_refused",
            )),
        ):
            selectors = gpui.discover_selectors(package)
            for name in names:
                self.assertTrue(gpui.is_selected(selectors, target, name), name)
        planner = gpui.planner_cfg_helpers()
        crates = planner.MACOS_FILESYSTEM_CRATES
        selected = {package: gpui.discover_selectors(package) for package in crates}
        with patch.object(planner, "MACOS_FILESYSTEM_CRATES", frozenset()):
            for package in crates:
                before = gpui.discover_selectors(package)
                self.assertEqual(
                    {target for target in before if gpui.focused_target(before, target)},
                    {target for target in selected[package] if gpui.focused_target(selected[package], target)},
                    f"{package}: a filesystem test would make macOS build another test binary",
                )
                self.assertEqual({t: prefixes for t, (prefixes, _) in before.items()}, {t: prefixes for t, (prefixes, _) in selected[package].items()})

    def test_a_filesystem_call_in_a_test_body_selects_only_that_test(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "lib.rs"
            source.write_text(
                "mod tests {\n"
                "    #[test] fn linked() { std::os::unix::fs::symlink(a, b).unwrap(); }\n"
                "    #[test] fn resolved() { a.canonicalize().unwrap(); }\n"
                "    #[test] fn looked_at() { std::fs::symlink_metadata(a).unwrap(); }\n"
                "    #[test] fn portable() {}\n"
                "}\n"
            )
            self.assertEqual(gpui.scan_source_tree(source, "macos"), (set(), set()))
            self.assertEqual(
                gpui.scan_source_tree(source, "macos", filesystem=True), (set(), {("tests", "linked"), ("tests", "resolved")}),
            )

    def test_tests_that_read_all_sources_run_on_every_system(self):
        for platform in ("macos", "windows", "linux"):
            selectors = gpui.discover_selectors("app", platform=platform)
            for test in (
                "control_scope::tests::process_wide_state_is_per_scope_or_belongs_to_the_coordinator",
                "counted::guard::every_continuation_in_ardia_app_counts_under_the_consent_it_began_under",
                "counted::guard::every_queue_in_ardia_app_carries_the_consent_each_entry_was_queued_with",
                "program_control::recovery::cli_control_is_written_only_through_a_setter_that_says_whose_choice_it_is",
            ):
                with self.subTest(platform=platform, test=test):
                    self.assertTrue(gpui.is_selected(selectors, "app", test))
            selectors = gpui.discover_selectors("ui", platform=platform)
            for test in (
                "tests::us_english_copy::shipped_json_copy_uses_us_english",
                "tests::design_system_leftovers::warning_text_and_glyphs_draw_in_the_readable_warning_ink",
            ):
                with self.subTest(platform=platform, test=test):
                    self.assertTrue(gpui.is_selected(selectors, "ui", test))

    def test_a_helper_that_reads_all_sources_selects_its_tests(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "guard.rs"
            source.write_text(
                'fn sources() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("src") }\n'
                'const QUOTED: &str = "fn quoted() {";\n'
                '#[test] fn uses_it() { scan(sources()); }\n'
                '#[test] fn names_a_quoted_one() { quoted(); }\n'
                '#[test] fn portable() { resources(); }\n'
            )
            self.assertEqual(gpui.scan_source_tree(source, "macos"), (set(), {("", "uses_it")}))

    def test_a_module_in_a_string_or_comment_is_no_module(self):
        text = (
            'mod real { const A: &str = "mod quoted {"; }\n'
            '// mod noted {\n/* mod blocked { */\n'
            'const B: &str = r#"mod raw { "x" "#;\nmod last { fn f() {} }\n'
        )
        self.assertEqual([name for _, _, name in gpui.inline_mod_spans(text)], ["real", "last"])

    def test_case_alias_symlink_identity_test_is_selected_for_macos(self):
        selectors = gpui.discover_selectors("app")
        self.assertTrue(
            gpui.is_selected(
                selectors,
                "app",
                "idle_profiles::tests::case_alias_symlink_and_history_sharing_respect_canonical_folder_identity",
            )
        )

    def test_windows_ignores_production_fallbacks_but_keeps_test_only_backends(self):
        with tempfile.TemporaryDirectory() as directory:
            src = Path(directory) / "src"
            src.mkdir()
            (src / "lib.rs").write_text(
                '#[cfg_attr(not(any(target_os = "macos", test)), path = "stub.rs")]\nmod watch;\n'
                '#[cfg(not(any(target_os = "macos", test)))] mod worker {}\n'
                '#[cfg(any(target_os = "macos", test))] mod worker { #[test] fn shared() {} }\n'
                '#[cfg_attr(all(windows, test), path = "native.rs")]\nmod backend;\n'
                '#[cfg(all(windows, test))] mod extra { #[test] fn added() {} }\n'
            )
            (src / "watch.rs").write_text("#[test] fn portable() {}")
            (src / "stub.rs").touch()
            (src / "native.rs").write_text("#[test] fn native() {}")
            self.assertEqual(gpui.scan_source_tree(src, "windows")[0], {"backend::", "extra::"})

    def test_windows_skips_only_resolved_test_free_modules(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            src = root / "crates/demo/src"
            src.mkdir(parents=True)
            (src / "lib.rs").write_text(
                '#[cfg_attr(windows, path = "backend.rs")]\nmod platform;\n'
                '#[cfg(not(unix))] mod fallback { fn stub() {} }\n'
                '#[test] fn portable() {}\n'
            )
            (src / "backend.rs").write_text('#[path = "win.rs"]\nmod nested;\n')

            def selected():
                return gpui.focused_target(gpui.discover_selectors("demo", root, platform="windows"), "demo")

            self.assertTrue(selected())
            for body in ("#[test] fn new_test() {}", "#[gpui::test] fn native() {}", "make_cases!();",
                         'include!("other.rs");', "#[cfg_attr(windows, test)] fn conditional() {}"):
                with self.subTest(body=body):
                    (src / "win.rs").write_text(body)
                    self.assertTrue(selected())
            (src / "win.rs").write_text("fn stub() {}")
            self.assertFalse(selected())
            with (src / "lib.rs").open("a") as lib:
                lib.write("#[cfg(windows)] mod extra { #[test] fn added() {} }\n")
            self.assertTrue(selected())

    def check_desktop_adapters(self, selectors):
        for target, test in (
            ("integration", "platform::coordinator::platform::the_desktop_quit_command_waits_for_confirmation_and_can_be_retried"),
            ("integration", "platform::coordinator::platform::an_app_icon_picked_just_before_quitting_holds_the_drain_until_it_is_on_disk"),
            ("app", "platform::browser_settings::settings_is_offered_the_default_browser_and_login_item_on_linux_and_windows"),
            ("app", "platform::build_tests::a_build_without_a_bundle_reports_the_ardia_version_and_its_channel"),
            ("app", "platform::backend::notification_tests::a_hosted_background_launch_uses_silent_notifiers"),
            ("app", "platform::synthetic_input::tests::mixed_scrolls_stay_on_the_platform_input_path"),
            ("app", "platform::backend::updater::platform::desktop::tests::windows_style_lifecycle_covers_held_for_quit_installing_guard_and_failure_recovery"),
        ):
            self.assertTrue(gpui.is_selected(selectors, target, test), test)

    def test_linux_adapters_keep_their_focused_tests(self):
        selectors = gpui.discover_selectors("app", platform="linux")
        self.check_desktop_adapters(selectors)
        for test in (
            "platform::backend::doorbell_tests::a_linux_relaunch_can_open_links_without_program_access",
            "platform::backend::host_window_tests::linux_geometry_follows_gpui_bounds_and_visibility",
            "platform::backend::legacy_install_tests::the_old_install_is_taken_over_and_left_to_ardias_own_launcher_in_a_system_folder",
            "platform::backend::program_launcher_tests::both_path_orders_reach_ardias_own_launcher",
            "platform::backend::plugin_process_tests::a_login_shell_still_open_for_writing_starts_once_the_writer_lets_go",
            "platform::backend::plugin_socket::tests::unix_connect_times_out_and_cancels_when_listen_backlog_is_full",
            "platform::backend::spawn_tests::retries_a_real_executable_that_is_open_for_writing",
            "platform::backend::os_secrets::secret_service::tests::a_secret_round_trips_through_the_running_secret_service",
            "platform::backend::relaunch::tests::linux_uses_the_running_package_and_rejects_unsafe_images",
            "platform::backend::sync_keys::the_linux_key_store_keeps_the_web_ui_item_in_the_secret_service",
            "platform::backend::plugin_fs::a_linux_lease_holds_for_any_live_process_whatever_the_clock_did",
            "platform::backend::proc_stats_tests::the_current_process_reports_memory_and_growing_cpu_time",
            "platform::backend::sync_reauth::tests::polkit_result_signature_and_authorization_rules_match_spec",
            "platform::backend::sync_reauth::tests::the_engine_answers_for_the_owner_and_polkit_runs_only_when_it_cannot",
            "platform::recovery_kit::tests::the_portable_pdf_is_a_well_formed_letter_page",
            "platform::path_picker_tests::a_picker_asks_the_shell_and_hands_back_what_was_chosen",
            "platform::folder_watch::test_backend::a_change_handler_can_rewatch_and_flush_without_waiting_on_itself",
            "platform::coordinator_platform::tests::booting_applies_the_app_icon_only_when_a_saved_pick_changes_it",
        ):
            self.assertTrue(gpui.is_selected(selectors, "app", test), test)

        sync = gpui.discover_selectors("sync", platform="linux")
        self.assertTrue(gpui.is_selected(sync, "sync", "platform::host::device_name_uses_the_linux_hostname"))

    def test_focused_windows_includes_tests_that_read_windows_release_inputs(self):
        selectors = gpui.discover_selectors("app", platform="windows")
        self.check_desktop_adapters(selectors)
        self.assertTrue(gpui.is_selected(
            selectors, "app", "windows_updates::tests::the_feed_names_are_the_ones_the_release_publishes",
        ))
        self.assertTrue(gpui.is_selected(
            selectors, "app", "plugins::v3::host::process::os::tests::pathext_decides_which_extensions_windows_can_launch",
        ))
        for test in (
            "platform::backend::lease_tests::a_lease_written_before_this_process_started_belongs_to_a_reused_pid",
            "platform::backend::proc_stats_tests::the_current_process_reports_memory_and_growing_cpu_time",
            "platform::recovery_kit::tests::the_portable_pdf_is_a_well_formed_letter_page",
            "platform::path_picker_tests::a_picker_asks_the_shell_and_hands_back_what_was_chosen",
            "platform::folder_watch::test_backend::a_change_handler_can_rewatch_and_flush_without_waiting_on_itself",
            "platform::coordinator_platform::tests::booting_applies_the_app_icon_only_when_a_saved_pick_changes_it",
            "platform::backend::system_state::this_windows_pc_reports_its_memory",
            "platform::backend::system_probe::settings_reads_the_installed_browser_and_its_unnamed_open_command",
            "platform::doorbell_prompt::tests::the_desktop_prompt_offers_the_mac_choices_with_the_last_one_as_cancel",
            "platform::native_shell::tests::windows::a_failed_com_start_never_leaves_an_apartment_it_never_entered",
            "platform::native_shell::helpers::tests::a_helper_no_thread_could_watch_is_reaped_where_it_was_started",
            "plugins::v3::command_line_stays_on_tests::a_persons_stop_survives_restarts_a_crash_and_a_rebuilt_plugin",
            "plugins::v3::command_line_stays_on_tests::orders::after_every_order_of_steps_the_next_launch_follows_the_persons_last_choice",
            "plugins::v3::command_line_stays_on_tests::restores::a_tampered_plugin_never_restores_control",
        ):
            self.assertTrue(gpui.is_selected(selectors, "app", test), test)
        self.assertFalse(gpui.is_selected(selectors, "app", "race_lab::wakes::wakes_once"))

    def test_discovers_macos_modules_and_direct_tests(self):
        ui_selectors = gpui.discover_selectors("ui")
        self.assertTrue(gpui.is_selected(
            ui_selectors, "ui", "tests::native_menus::the_overflow_menu_matches_the_old_one",
        ))
        self.assertTrue(gpui.is_selected(
            ui_selectors, "ui", "primitives::web_image::platform::tests::a_null_from_image_io_is_never_released",
        ))
        self.assertTrue(gpui.is_selected(
            ui_selectors, "ui", "tests::a11y_coverage::old_labels_in_peek",
        ))
        self.assertFalse(gpui.is_selected(
            ui_selectors, "ui", "tests::shortcut_rebinds::cmd_d_duplicates_once_bookmark_lets_it_go",
        ))
        self.assertFalse(gpui.is_selected(
            ui_selectors, "ui", "tests::strip_reveal::opening_a_wide_group_reveals_the_selected_member_not_the_group_start",
        ))

    def test_primary_shortcuts_keep_their_focused_macos_coverage(self):
        mac = gpui.discover_selectors("ui")
        windows = gpui.discover_selectors("ui", platform="windows")
        for name in (
            "chrome_extensibility::a_plugin_chord_reaches_its_plugin_while_a_native_page_holds_keyboard_focus",
            "plugin_toolbar::plugin_result_replacement_keeps_the_native_popup_and_input",
            "plugin_toolbar::a_custom_field_without_a_native_slot_still_accepts_typing_and_escape",
            "plugin_toolbar::a_closing_panel_draws_plugin_results_without_accepting_clicks",
        ):
            self.assertTrue(gpui.is_selected(mac, "integration", name), name)
            self.assertFalse(gpui.is_selected(windows, "integration", name), name)

    def test_discovers_native_platform_and_windows_engine_tests(self):
        for platform, name in (("macos", "mac"), ("windows", "windows")):
            self.assertTrue(gpui.is_selected(
                gpui.discover_selectors("platform", platform=platform), "platform",
                f"native::tests::{platform}_backend_reports_{name}_capabilities",
            ))
        self.assertTrue(gpui.is_selected(
            gpui.discover_selectors("engine", platform="windows"), "engine",
            "platform::host::windows::tests::a_hidden_page_window_side_is_clamped_to_what_windows_takes",
        ))

    def test_discovers_engine_and_app_macos_targets(self):
        engine_selectors = gpui.discover_selectors("engine")
        self.assertTrue(gpui.is_selected(
            engine_selectors, "engine", "platform::macos::hosted::tests::hooks_install_only_on_the_main_thread",
        ))
        self.assertFalse(gpui.is_selected(
            engine_selectors, "engine", "loader::tests::desktop_candidates_sit_next_to_the_executable",
        ))
        self.assertTrue(gpui.is_selected(
            engine_selectors, "integration", "macos::pip_zoom::pip_magnification_keeps_one_session_and_respects_the_video_bounds",
        ))
        app_selectors = gpui.discover_selectors("app")
        self.assertTrue(gpui.is_selected(
            app_selectors, "integration", "platform::dev_hot_tokens::a_saved_tokens_file_applies_and_wakes_a_reload_within_the_ceiling",
        ))
        self.assertTrue(gpui.is_selected(
            app_selectors, "app",
            "platform::control_peer::a_failed_lookup_with_a_null_pointer_is_an_unknown_peer_and_releases_nothing",
        ))
        self.assertTrue(gpui.is_selected(
            app_selectors, "integration", "platform::private_pasteboard::concealed_type",
        ))
        self.assertTrue(gpui.is_selected(
            app_selectors, "integration", "platform::control_files::a_webkit_upload_arm_answers_only_its_own_tabs_file_chooser",
        ))
        for target, test in (
            ("integration", "platform::coordinator::platform::the_control_socket_speaks_json_lines"),
            ("app", "platform::acl_tests::an_access_list_that_lets_someone_else_in_is_refused_like_the_old_app"),
            ("app", "platform::backdrop_tests::composing_from_the_kept_blur_draws_the_recorded_tiles"),
            ("app", "platform::forward_tests::only_the_root_system_aliases_are_resolved_and_nothing_after_them"),
            ("app", "platform::import_tests::discovery_lists_every_browser_the_old_importer_did"),
            ("app", "platform::menu_tracking_tests::notification_center_begin_and_end_drive_tracking_synchronously"),
            ("app", "platform::page_save_tests::webkit_save_page_background_write_failure_notifies_coordinator"),
            ("app", "platform::plugin_process_tests::pipes_start_a_process_group_without_fork"),
            ("app", "platform::pty::enter_if_requested"),
            ("app", "platform::quarantine_tests::moving_a_download_preserves_its_quarantine_attribute"),
            ("app", "platform::webkit_host::site_tests::webkit_external_app_answer_after_native_commit_before_queued_cleanup_neither_grants_nor_launches"),
            ("app", "platform::browser_import::tests::safari_direct_reads_the_library_folder"),
            ("app", "platform::context_menu_share_tests::each_kind_of_page_share_becomes_one_item"),
            ("app", "platform::handoff_pressed::pressing_done_on_the_card_answers_through_the_app"),
            ("app", "platform::sidebar_edge::tests::a_watch_registered_before_order_front_follows_the_window_until_release"),
            ("app", "platform::synthetic_input::tests::cursor_updates_go_through_appkit"),
            ("app", "platform::updater::platform::tests::clicking_update_while_downloading_arms_auto_install_on_ready"),
            ("app", "platform::updater::platform::desktop::tests::linux_style_lifecycle_covers_found_ready_relaunch_and_newer_than_latest"),
            ("integration", "platform::menu_find::the_built_find_menu_keeps_settings_search_available_over_internal_pages"),
            ("integration", "platform::menu_marks::the_built_bar_carries_checks_disabled_items_and_titles"),
            ("app", "platform::config_settings_tests::config_settings_apply_at_start_win_when_the_file_changes_and_report_problems"),
            ("app", "platform::folder_watch::test_backend::a_watch_queued_before_the_last_handle_drops_on_its_queue_starts_no_stream"),
            ("app", "platform::forward_tests::mac_launch_preserves_link_order_and_window_type_across_the_socket_limit"),
            ("app", "platform::link_activation::order::tests::only_a_missing_key_window_needs_candidate_queries"),
            ("app", "platform::telemetry_snapshot_tests::changed_settings_are_reported_against_their_defaults"),
            ("app", "platform::boot::hosted_input::tests::window_cycle_uses_the_physical_key_across_keyboard_layouts"),
            ("app", "platform::bundle_icon::tests::a_bare_flag_repair_clears_only_the_flag_and_never_while_an_icon_file_exists"),
            ("app", "platform::update_prewarm::tests::spawning_after_stop_starts_nothing"),
            ("app", "platform::avif_tests::an_avif_icon_decodes_like_the_engine_accepts_it"),
            ("app", "platform::avif_tests::avif_artwork_like_youtubes_thumbnails_decodes"),
            ("app", "platform::dia_tabs_mac::tests::a_script_answer_bigger_than_the_pipe_is_read_while_it_runs"),
            ("app", "platform::installed_app_launch_tests::a_failed_app_launch_runs_the_fallback_instead_of_losing_the_link"),
            ("app", "platform::meadow_mac::tests::the_intro_covers_the_browser_windows_screen_first"),
            ("app", "platform::sync_keys::the_keychain_store_round_trips_under_a_test_service"),
            ("app", "platform::system_metrics::hardware_props_include_graphics_and_display_scale"),
            ("app", "platform::cli::prewarm_env_is_read_once_from_the_launch_environment"),
            ("app", "platform::gpu_access::helper_exit_wakes_the_gpu_check"),
            ("app", "platform::global_hotkey::tests::wanted_keys_stay_until_settings_profiles_or_activation_change"),
            ("app", "platform::lease_tests::a_lease_written_before_this_process_started_belongs_to_a_reused_pid"),
            ("app", "platform::proc_stats_tests::the_current_process_reports_memory_and_growing_cpu_time"),
            ("app", "platform::menu_catalog::tests::the_bar_lists_commands_actions_and_one_row_for_each_built_menu"),
            ("app", "platform::native_ui::file_icon_tests::a_file_icon_is_drawn_as_png_bytes"),
            ("app", "platform::native_shell::links::tests::hands_web_and_mail_links_to_the_desktop"),
            ("app", "platform::scroll_bars::tests::choosing_thin_makes_nsscroller_prefer_overlay_and_system_gives_it_back"),
            ("app", "platform::symbols::tests::renders_system_symbols_as_png"),
            ("app", "platform::system_state::this_mac_reports_its_memory"),
            ("app", "platform::text_services::mac::word_tests::double_click_takes_appkit_s_word"),
            ("app", "platform::native_menu::tests::a_focused_page_never_takes_the_old_apps_reserved_shortcuts"),
            ("app", "platform::native_menu::the_menu_does_not_queue_work_for_an_unloaded_extension_list"),
            ("app", "platform::messaging::tests::macos::mac_sync_repairs_an_owned_group_writable_hosts_directory"),
            ("app", "platform::sync_folder_watch::macos::failed_switch_to_a_new_folder_drops_the_old_stream_and_retries"),
            ("app", "platform::system_metrics::freeze_and_suggest_mappings_match_the_old_tables"),
        ):
            self.assertTrue(gpui.is_selected(app_selectors, target, test), test)
        self.assertFalse(gpui.is_selected(
            app_selectors, "integration", "control_areas::bookmarks_answer_like_the_old_socket",
        ))
        self.assertTrue(gpui.is_selected(
            app_selectors, "app",
            "platform::import_cases::arc_on_duckduckgo_makes_it_the_search_engine_unless_one_was_chosen",
        ))
        self.assertFalse(gpui.is_selected(
            app_selectors, "app", "race_lab::wakes::wakes_once",
        ))

    def test_discovers_import_readers_macos_adapter_tests(self):
        selectors = gpui.discover_selectors("import-readers")
        for test in (
            "platform::tests::icon_files_are_named_by_the_md5_of_the_item_id_and_must_sit_inside_arc",
            "platform::tests::encrypted_sessions_decrypt_with_the_safe_storage_key",
        ):
            self.assertTrue(gpui.is_selected(selectors, "import_readers", test), test)

    def test_discovers_webkit_macos_adapter_tests(self):
        selectors = gpui.discover_selectors("webkit")
        for test in (
            "platform::file_panel::mac::raw_accept_strings_are_bounded_before_copying",
            "platform::content_rules::tests::native_classes_match_their_protocols",
            "platform::downloads::tests::download_errors_use_only_known_domains_and_codes",
            "platform::dropdown::macos::native_classes_match_their_protocols",
            "platform::notification_hub::macos::activation_only_happens_for_clicks_on_the_main_thread",
            "platform::page_file::writer::tests::write_file_in_background_writes_off_caller_thread_and_reports_errors",
            "platform::services::native_classes_match_their_protocols",
        ):
            self.assertTrue(gpui.is_selected(selectors, "webkit", test), test)

    def test_expected_macos_harnesses_cover_every_workspace_custom_harness(self):
        crates = sorted(gpui.workspace_packages())
        harnesses = gpui.expected_macos_harnesses(crates, run_visual=True, run_attached=True)
        self.assertIn(("engine", "appkit_main_thread"), harnesses)
        self.assertIn(("engine", "framework_load"), harnesses)
        self.assertIn(("app", "macos_harnesses"), harnesses)
        self.assertIn(("ui", "shots"), harnesses)
        self.assertIn(("gpui_macos", "window_zoom"), harnesses)
        self.assertIn(("gpui_platform", "attached_macos"), harnesses)
        self.assertNotIn(("app", "refusal_dialog_attached"), harnesses)
        self.assertNotIn(("app-host", "fake_engine"), harnesses)
        self.assertNotIn(("test-features", "focused_attached_windows"), harnesses)

    def test_unclassified_custom_harness_with_toml_comments_and_single_quotes_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            crate = root / "crates" / "ardia-demo"
            crate.mkdir(parents=True)
            (crate / "Cargo.toml").write_text(
                "[package]\nname = 'ardia-demo'\n"
                "description = \"\"\"\n[[test]]\nname = \"ghost\"\nharness = false\n\"\"\"\"\n"
                "note = \"[[test]]\u2028name = 'ghost2'\u2028harness = false\"\n\n"
                "[package.metadata]\n"
                "\"quote\\U00000022mark\" = \"literal\\\\U00000022\"\n\n"
                "[[test]] # native harness\n"
                "name = \"\"\"\n"
                "syn\\\n"
                "    thetic\"\"\"\n"
                "harness = false # custom main\n\n"
                "[[ test ]]\n"
                "name = \"spaced\"\n"
                "harness = false\n\n"
                "[[\"test\"]]\n"
                "name = 'quoted'\n"
                "harness = false\n\n"
                "[['test']]\n"
                "\"name\" = \"quoted_key\"\n"
                "\"harness\" = false\n\n"
                "[[\"t\\u0065st\"]]\n"
                "\"na\\u006de\" = \"esc\\u0061ped\"\n"
                "\"harne\\u0073s\" = false\n",
                encoding="utf-8",
            )
            for use_fallback in (False, True):
                ctx = patch.object(gpui, "tomllib", None) if use_fallback else contextlib.nullcontext()
                with ctx, patch.object(gpui, "TOML_CMD", None):
                    self.assertEqual(
                        gpui.manifest_custom_harnesses("ardia-demo", root=root),
                        {"synthetic", "spaced", "quoted", "quoted_key", "escaped"},
                    )
                    with self.assertRaisesRegex(
                        ValueError, "unclassified harness=false.*escaped.*quoted.*quoted_key.*spaced.*synthetic",
                    ):
                        gpui.expected_macos_harnesses(["ardia-demo"], root=root)

    def test_tomllib_fallback_finds_python3_on_minimal_path(self):
        real_cmd = gpui.resolve_tomllib_cmd()
        with tempfile.TemporaryDirectory() as directory:
            shim = Path(directory) / "python3"
            if len(real_cmd) >= 4 and real_cmd[1] == "-I":
                shim.symlink_to(real_cmd[0])
            else:
                shim.write_text(
                    "#!/bin/sh\nexec "
                    + " ".join(json.dumps(part) for part in real_cmd[:-3])
                    + ' "$@"\n',
                    encoding="utf-8",
                )
                shim.chmod(0o755)
            with patch.object(gpui, "tomllib", None), \
                 patch.object(gpui, "TOML_CMD", None), \
                 patch.object(gpui.sys, "executable", ""), \
                 patch.dict(gpui.os.environ, {"PATH": directory}, clear=False):
                entries = gpui.parse_toml_test_entries('[[test]]\nname = "only_python3"\nharness = false\n')
                self.assertEqual(gpui.TOML_CMD[0], str(shim))
            self.assertEqual(entries, [{"name": "only_python3", "harness": False}])

    def test_tomllib_fallback_skips_stale_shebang_candidate(self):
        real_cmd = gpui.resolve_tomllib_cmd()
        with tempfile.TemporaryDirectory() as directory:
            broken = Path(directory) / "python3"
            broken.write_text("#!/nonexistent/python-removed\n", encoding="utf-8")
            broken.chmod(0o755)
            working = Path(directory) / "python3.12"
            if len(real_cmd) >= 4 and real_cmd[1] == "-I":
                working.symlink_to(real_cmd[0])
            else:
                working.write_text(
                    "#!/bin/sh\nexec "
                    + " ".join(json.dumps(part) for part in real_cmd[:-3])
                    + ' "$@"\n',
                    encoding="utf-8",
                )
                working.chmod(0o755)
            with patch.object(gpui, "tomllib", None), \
                 patch.object(gpui, "TOML_CMD", None), \
                 patch.object(gpui.sys, "executable", ""), \
                 patch.dict(gpui.os.environ, {"PATH": directory}, clear=False):
                entries = gpui.parse_toml_test_entries('[[test]]\nname = "after_stale"\nharness = false\n')
                self.assertEqual(gpui.TOML_CMD[0], str(working))
            self.assertEqual(entries, [{"name": "after_stale", "harness": False}])

    def test_nextest_config_serializes_bundle_script_on_macos(self):
        plain = gpui.nextest_config(Path("/tmp/junit.xml"))
        self.assertNotIn("serial-bundle-script", plain)
        self.assertIn('filter = "test(secret_service)"', plain)
        mac = gpui.nextest_config(Path("/tmp/junit.xml"), serial_bundle_script=True)
        self.assertIn("max-threads = 1", mac)
        self.assertIn('filter = "test(bundle_script::)"', mac)
        self.assertIn('test-group = "serial-bundle-script"', mac)

    def test_nextest_config_runs_secret_service_tests_one_at_a_time_everywhere(self):
        for serial_bundle_script in (False, True):
            text = gpui.nextest_config(Path("/tmp/junit.xml"), serial_bundle_script=serial_bundle_script)
            self.assertIn("[test-groups.serial-secret-service]\nmax-threads = 1\n", text)
            self.assertIn(
                '[[profile.ci.overrides]]\nfilter = "test(secret_service)"\ntest-group = "serial-secret-service"\n',
                text,
            )
            self.assertLess(text.rindex("[test-groups."), text.index("[[profile.ci.overrides]]"))
            self.assertEqual(text.count("[[profile.ci.overrides]]"), 2 if serial_bundle_script else 1)

    def test_unified_package_flags_include_harness_packages_and_features(self):
        linux_flags = gpui.package_flags(["app", "import-readers", "fs", "platform", "sync", "webkit", "state"], gpui.LINUX_HARNESSES)
        self.assertIn("gpui_platform", linux_flags)
        self.assertIn("app-host", linux_flags)
        self.assertIn("import-readers/test-hooks", linux_flags)
        self.assertIn("fs/test-hooks", linux_flags)
        self.assertIn("platform/test-hooks", linux_flags)
        self.assertIn("sync/test-hooks", linux_flags)
        self.assertIn("webkit/test-hooks", linux_flags)
        self.assertIn("state/test-hooks", linux_flags)
        self.assertIn("app/attached-harness", linux_flags)
        self.assertIn("gpui_platform/x11", linux_flags)
        win_flags = gpui.package_flags(["app"], gpui.WINDOWS_HARNESSES)
        self.assertIn("gpui_platform", win_flags)
        self.assertIn("app/attached-harness", win_flags)
        self.assertNotIn("gpui_platform/x11", win_flags)
        self.assertNotIn("import-readers/test-hooks", win_flags)
        self.assertNotIn("fs/test-hooks", win_flags)
        self.assertNotIn("platform/test-hooks", win_flags)
        self.assertNotIn("sync/test-hooks", win_flags)
        self.assertNotIn("webkit/test-hooks", win_flags)
        self.assertNotIn("state/test-hooks", win_flags)

    def test_list_nextest_keeps_the_whole_inventory_but_expects_only_its_partition(self):
        fake = {
            "rust-suites": {
                "app": {
                    "package-name": "app",
                    "binary-name": "app",
                    "testcases": {
                        "a": {"ignored": False, "filter-match": {"status": "matches"}},
                        "b": {"ignored": False, "filter-match": {"status": "mismatch", "reason": "partition"}},
                        "c": {"ignored": True, "filter-match": {"status": "mismatch", "reason": "ignored"}},
                    },
                },
            },
        }
        with patch.object(gpui, "capture", return_value=json.dumps(fake)) as capture:
            _, expected, ignored, identities, _ = gpui.list_nextest(
                ["--locked"], allowed_packages={"app"}, partition="count:1/2",
            )
        self.assertEqual(capture.call_args.args[0][-2:], ["--partition", "count:1/2"])
        self.assertEqual(expected, {"app/app/a"})
        self.assertEqual(ignored, {"app/app/c"})
        self.assertEqual(set(identities.values()) - ignored, {"app/app/a", "app/app/b"})

    def test_list_nextest_filters_extra_packages_and_custom_harnesses(self):
        fake = {
            "rust-suites": {
                "app": {
                    "package-name": "app",
                    "binary-name": "app",
                    "testcases": {"a": {"ignored": False}},
                },
                "gpui_platform": {
                    "package-name": "gpui_platform",
                    "binary-name": "gpui_platform",
                    "testcases": {"b": {"ignored": False}},
                },
                "app::refusal_dialog_attached": {
                    "package-name": "app",
                    "binary-name": "refusal_dialog_attached",
                    "testcases": {"c": {"ignored": False}},
                },
            },
        }
        with patch.object(gpui, "capture", return_value=json.dumps(fake)):
            _, expected, ignored, _, allowed = gpui.list_nextest(
                ["--locked"],
                allowed_packages={"app"},
                custom_harnesses=[("app", "refusal_dialog_attached")],
            )
        self.assertEqual(expected, {"app/app/a"})
        self.assertEqual(ignored, set())
        self.assertEqual(allowed, ["app"])
        flt = gpui.standard_nextest_filter(["app", "engine"])
        self.assertIn("package(=app)", flt)
        self.assertIn("package(=engine)", flt)
        self.assertIn(") - (", flt)
        self.assertIn("binary_id(=engine::framework_load)", flt)
        self.assertIn("binary_id(=app::refusal_dialog_attached)", flt)

    def test_cargo_profile_flags_apply_package_overrides_only_at_test_opt_zero(self):
        with patch.dict(gpui.os.environ, {"CARGO_PROFILE_TEST_OPT_LEVEL": "0", "GPUI_TEST_EXTRA_CONFIG": ""}, clear=False):
            flags = gpui.cargo_profile_flags()
            focused = gpui.cargo_profile_flags(focused_macos=True)
        defaults = [
            "--config", "profile.test.package.gpui.opt-level=1",
            "--config", "profile.test.package.state.opt-level=2",
            "--config", "profile.test.package.sync.opt-level=2",
            "--config", "profile.test.package.sync-merge.opt-level=2",
        ]
        focused_defaults = [
            "--config", "profile.test.package.gpui.opt-level=1",
            "--config", "profile.test.package.state.opt-level=0",
            "--config", "profile.test.package.storage.opt-level=0",
            "--config", "profile.test.package.sync.opt-level=0",
            "--config", "profile.test.package.sync-merge.opt-level=0",
        ]
        self.assertEqual(flags, defaults)
        self.assertEqual(focused, focused_defaults)
        extra = "profile.test.package.ui.opt-level=1"
        with patch.dict(gpui.os.environ, {"CARGO_PROFILE_TEST_OPT_LEVEL": "0", "GPUI_TEST_EXTRA_CONFIG": extra}):
            self.assertEqual(gpui.cargo_profile_flags(), [*defaults, "--config", extra])
            self.assertEqual(gpui.cargo_profile_flags(focused_macos=True), [*focused_defaults, "--config", extra])
        with patch.dict(gpui.os.environ, {"CARGO_PROFILE_TEST_OPT_LEVEL": "1"}, clear=False):
            self.assertEqual(gpui.cargo_profile_flags(), [])
            self.assertEqual(gpui.cargo_profile_flags(focused_macos=True), [])

    def test_focused_macos_build_drops_stateright_opt_level_and_all_tests_keeps_it(self):
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "macos.json"
            seen = []

            def record_build(*args, **kwargs):
                seen.append(kwargs.get("focused_macos", False))
                return {}, []

            with patch.object(gpui, "build_all_tests", side_effect=record_build), \
                    patch.object(gpui, "list_libtests", return_value=[]), \
                    contextlib.redirect_stdout(io.StringIO()):
                gpui.run_macos(["ui"], out, all_tests=False)
                gpui.run_macos(["ui"], out, all_tests=True)
            self.assertEqual(seen, [True, False])

    def test_focused_windows_build_drops_unfocused_opt_level_and_mixed_keeps_it(self):
        workspace = {
            "app": {
                "manifest_path": str(gpui.REPO / "crates/app/Cargo.toml"),
                "targets": [
                    {"name": "app", "kind": ["lib"], "src_path": str(gpui.REPO / "crates/app/src/lib.rs")},
                ],
            },
            "state": {
                "manifest_path": str(gpui.REPO / "crates/state/Cargo.toml"),
                "targets": [
                    {"name": "state", "kind": ["lib"], "src_path": str(gpui.REPO / "crates/state/src/lib.rs")},
                ],
            },
        }
        seen = []

        def record_build(*args, **kwargs):
            seen.append(kwargs.get("focused", False))
            return {}, []

        with patch.object(gpui, "workspace_packages", return_value=workspace), \
                patch.object(gpui, "build_all_tests", side_effect=record_build), \
                patch.object(gpui, "discover_selectors", return_value={"app": ({"platform::"}, set())}):
            gpui.build_focused_windows_tests(["app"], [])
            gpui.build_focused_windows_tests(["app", "state"], [], portable_packages=("state",))
        self.assertEqual(seen, [True, False])
        with patch.dict(gpui.os.environ, {"CARGO_PROFILE_TEST_OPT_LEVEL": "0", "GPUI_TEST_EXTRA_CONFIG": ""}, clear=False):
            self.assertEqual(gpui.cargo_profile_flags(focused=True), gpui.cargo_profile_flags(focused_macos=True))
            self.assertIn("profile.test.package.state.opt-level=0", gpui.cargo_test_command(["-p", "app"], focused=True))

    def test_linux_weights_keep_measured_slow_outliers_separated(self):
        self.assertEqual(gpui.libtest_test_weight(gpui.CONTROL_WRITE_ORDERINGS, "app"), 190)
        self.assertEqual(gpui.libtest_test_weight("race_lab::control_writes::class6_the_toggle_with_the_first_answer_landing_early", "app"), 20)
        self.assertEqual(gpui.libtest_test_weight("race_lab::cold_init::class3_sync_cold_init", "app"), 20)
        self.assertGreaterEqual(
            gpui.libtest_test_weight("tests::ntp_placement::command_t_in_minimalism_after_an_engine_backed_new_tab_opens_the_command_bar", "ui"),
            60,
        )
        self.assertGreaterEqual(
            gpui.libtest_test_weight("tests::config_matrix::the_fast_matrix_matches_its_baseline_for_reveal_in_the_sidebar", "ui"),
            240,
        )
        self.assertGreaterEqual(
            gpui.libtest_test_weight("tests::top_apps_scale::top_apps_keep_their_columns_at_every_fractional_scale", "ui"),
            160,
        )
        self.assertGreaterEqual(
            gpui.libtest_test_weight("tests::peek_split_find::peek_commands_close_promote_zoom_mute_and_find_act_on_the_peek", "ui"),
            250,
        )
        self.assertGreater(
            gpui.libtest_test_weight("tests::top_apps_boundary::a_row_held_at_the_edge_of_six_top_apps_settles_from_below", "ui"),
            gpui.libtest_test_weight("tests::top_apps_boundary::a_row_held_at_the_edge_of_six_top_apps_settles_from_above", "ui"),
        )

    def test_brace_scan_skips_rust_literals_and_comments_without_swallowing_lifetimes(self):
        for fragment in (
            'r##""# }"##', 'br#" " } "#', r'b"\"}"', "'}'", r"'\''", r"['\'', '}']", r"'\\'", "'static", "// }\n", "/* /* } */ } */",
        ):
            with self.subTest(fragment=fragment):
                body = "{ inner { " + fragment + " } }"
                self.assertEqual(gpui.brace_body("fn f() " + body + " fn next() {}", 7), body)
        self.assertEqual(gpui.planner_cfg_helpers().brace_end("{ incomplete", 0), len("{ incomplete"))

    def test_brace_end_keeps_inline_mod_open_past_escaped_apostrophe_and_brace_chars(self):
        source = (
            '#[cfg(target_os = "macos")]\n'
            'mod m {\n'
            "    const PAIR: [char; 2] = ['\\'', '}'];\n"
            '    mod inner_macos;\n'
            '}\n'
        )
        open_pos = source.index("{")
        end_pos = gpui.planner_cfg_helpers().brace_end(source, open_pos)
        self.assertGreater(end_pos, source.index("mod inner_macos;"))
        self.assertEqual(source[open_pos:end_pos], source[open_pos:].rstrip("\n"))

    def test_discovers_nested_inline_mod_and_braces_in_strings(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            src = root / "crates" / "ardia-demo" / "src"
            src.mkdir(parents=True)
            (src / "foo.rs").write_text(
                '#[cfg(target_os = "macos")]\n'
                'mod top {\n'
                '    #[test]\n'
                '    fn control() {}\n'
                '}\n\n'
                'mod tests {\n'
                '    #[cfg(target_os = "macos")]\n'
                '    mod native {\n'
                '        #[test]\n'
                '        fn smoke() {}\n'
                '    }\n\n'
                '    #[test]\n'
                '    fn after_brace_literal() {\n'
                '        let fixture = "}";\n'
                '        let _ = fixture;\n'
                '        assert!(cfg!(target_os = "macos"));\n'
                '    }\n'
                '}\n',
                encoding="utf-8",
            )
            selectors = gpui.discover_selectors("ardia-demo", root=root)
            self.assertTrue(gpui.is_selected(selectors, "ardia_demo", "foo::top::control"))
            self.assertTrue(gpui.is_selected(selectors, "ardia_demo", "foo::tests::native::smoke"))
            self.assertTrue(gpui.is_selected(selectors, "ardia_demo", "foo::tests::after_brace_literal"))
            self.assertFalse(gpui.is_selected(selectors, "ardia_demo", "foo::tests::portable_case"))


class Resumable(ast.NodeTransformer):
    def visit_Call(self, node):
        self.generic_visit(node)
        call = ast.Call(ast.Name("resume", ast.Load()), [node.func, *node.args], node.keywords)
        return ast.YieldFrom(call)

    def leave(self, node):
        return node

    visit_ListComp = visit_SetComp = visit_DictComp = visit_GeneratorExp = visit_Lambda = leave


def resume(call, *args, **options):
    result = call(*args, **options)
    return (yield from result) if inspect.isgenerator(result) else result


def resumable_windows_scheduler():
    methods = {
        "LibtestQueue": {"work"}, "StreamedTests": {"run"},
        "WindowsTests": {"run_harness", "run_checks", "start", "work", "finish"},
    }
    tree = ast.parse(Path(gpui.__file__).read_text())
    tree.body = [node for node in tree.body if getattr(node, "name", None) in {*methods, "run_windows_in_place"}]
    for node in tree.body:
        parts = [node] if isinstance(node, ast.FunctionDef) else [
            part for part in node.body if isinstance(part, ast.FunctionDef) and part.name in methods[node.name]
        ]
        for part in parts:
            part.body = [Resumable().visit(line) for line in part.body]
    return compile(ast.fix_missing_locations(tree), gpui.__file__, "exec")


class ScheduledTask:
    def __init__(self, work, label=""):
        self.work = work
        self.label = label
        self.state = "queued"
        self.waits_for = self.busy = self.value = self.error = None

    def done(self):
        return self.state == "done"

    def step(self):
        self.state, self.waits_for, self.busy = "running", None, None
        try:
            pause = next(self.work)
        except StopIteration as end:
            self.state, self.value = "done", end.value
        except BaseException as error:
            self.state, self.error = "done", error
        else:
            if isinstance(pause, ScheduledTask):
                self.waits_for = pause
            else:
                self.busy = pause

    def position(self):
        lines, frame = [], self.work
        while inspect.isgenerator(frame):
            lines.append(frame.gi_frame.f_lasti if frame.gi_frame else -1)
            frame = frame.gi_yieldfrom
        return self.label, tuple(lines), self.busy or ""


class ScheduledPool:
    def __init__(self, schedule, size):
        self.schedule = schedule
        self.size = size
        self.jobs = []

    def __enter__(self):
        return self

    def __exit__(self, kind, error, trace):
        if kind is not None:
            self.cancel()

    def submit(self, run, task, *args):
        subject = args[0][1] if args and isinstance(args[0], tuple) else ""
        job = ScheduledTask(resume(run, task, *args), f"{task.__qualname__} {subject}")
        self.jobs.append(job)
        return job

    def cancel(self):
        for job in self.jobs:
            if job.state == "queued":
                job.state, job.error = "done", gpui.CancelledError()

    def stop(self):
        self.cancel()
        return () if self.schedule.abandoned else self.wait_for_jobs()

    def wait_for_jobs(self):
        for job in self.jobs:
            if not job.done():
                yield job

    def ready(self):
        running = [job for job in self.jobs if job.state == "running"]
        ready = [job for job in running if job.waits_for is None or job.waits_for.done()]
        if len(running) < self.size:
            ready += [job for job in self.jobs if job.state == "queued"][:1]
        return ready

    def key(self, awaited):
        jobs = {state: [(job.position(), job is awaited) for job in self.jobs if job.state == state] for state in ("running", "queued")}
        return tuple(sorted(jobs["running"])), tuple(jobs["queued"])


class WindowsSchedule:
    SWEEPS = tuple(gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS)
    DESKTOP = frozenset({"attached_windows", "checks"})
    WINDOW_TEST = "opens_a_window"

    def __init__(self, names, sweeps, forget_early):
        tests = {("app", "app"): self.SWEEPS[:sweeps], ("gpui_windows", "gpui_windows"): (self.WINDOW_TEST,)}
        self.binaries = {
            (*pair, ("lib",), Path(pair[1]), Path(".")): [
                gpui.LibtestJob(*pair, Path(pair[1]), Path("."), [name]) for name in listed
            ] for pair, listed in tests.items()
        }
        self.work = self.DESKTOP.union(*tests.values())
        self.pools, self.started, self.finished = [], set(), set()
        self.failed = self.streaming = None
        self.building, self.reported, self.abandoned = True, False, False
        self.forget_early = forget_early
        names.update({
            "WorkerPool": self.pool, "wait_for_result": self.wait, "build_windows_tests": self.build,
            "finish_portable": self.report, "windows_libtest_jobs": self.listing,
            "harness_job": lambda _executables, pair, **_: lambda: self.busy(pair[1], ""),
            "run_gpui_windows_checks": lambda *_, **__: self.busy("checks", []),
            "run_libtest_job": lambda job, **_: self.busy(job.names[0], {job.identity(job.names[0])}),
        })
        self.main = ScheduledTask(names["run_windows_in_place"](["app", "gpui_windows"], None, gpui_windows_checks=True))
        self.main.step()

    def jobs(self):
        return [job for pool in self.pools for job in pool.jobs]

    def pool(self, *, max_workers):
        self.pools.append(ScheduledPool(self, max_workers))
        return self.pools[-1]

    def wait(self, job):
        if not job.done():
            yield job
        if job.error is not None:
            raise job.error
        return job.value

    def busy(self, name, value):
        if self.streaming.cancelled.is_set() or name in self.started:
            raise AssertionError(f"{name} started twice or after a failure")
        self.started.add(name)
        yield name
        if self.failed == name:
            raise ValueError(f"{name} broke")
        if self.streaming.cancelled.is_set():
            raise ValueError(f"{name} was stopped")
        self.finished.add(name)
        return value

    def listing(self, entries, *_, **__):
        yield from self.busy(entries[0][1], None)
        jobs = self.binaries[entries[0]]
        return jobs, {job.identity(job.names[0]) for job in jobs}, set()

    def build(self, *_, streaming, **__):
        self.streaming = streaming
        if self.forget_early:
            streaming.early = type("Forgetful", (list,), {"append": lambda *_: None})()
        attached = (Path("attached"), Path("."))
        streaming.linked(gpui.WINDOWS_ATTACHED, attached)
        for entry in self.binaries:
            streaming.linked(entry[:2], entry[3:], entry[2])
            yield from self.busy(f"cargo {entry[1]}", None)
        self.building = False
        yield from streaming.finish({gpui.WINDOWS_ATTACHED: attached}, list(self.binaries))
        return 0, 0

    def report(self, _platform, _output, _harnesses, expected, _ignored, passed, *_, **__):
        self.reported = expected == passed

    def choices(self, failures):
        ready = [job for pool in self.pools for job in pool.ready()]
        if self.failed is not None:
            ready = ready[:1]
        if not self.main.done() and (self.main.waits_for is None or self.main.waits_for.done()):
            ready.insert(0, self.main)
        jobs = [self.main, *self.jobs()]
        fails = (False, True) if failures and self.failed is None else (False,)
        return [(jobs.index(job), fail) for job in ready for fail in (fails if job.busy else (False,))]

    def step(self, choice):
        index, fails = choice
        job = [self.main, *self.jobs()][index]
        if fails:
            self.failed = job.busy
        job.step()

    def key(self):
        queue = self.streaming.queue
        return (
            self.main.state, self.main.position(), tuple(pool.key(self.main.waits_for) for pool in self.pools), self.failed,
            self.streaming.cancelled.is_set(), tuple(job.names[0] for job in queue.pending), frozenset(queue.passed),
            frozenset(self.started), self.reported,
        )

    def running(self):
        return {job.busy for job in [self.main, *self.jobs()] if job.busy}

    def abandon(self):
        self.abandoned = True
        for job in [*self.jobs(), self.main]:
            with contextlib.suppress(Exception):
                job.work.close()


class WindowsScheduleTest(unittest.TestCase):
    def explore(self, *, sweeps=3, failures=False, forget_early=False):
        names = {
            **vars(gpui), "resume": resume, "print": lambda *a, **k: None, "os": SimpleNamespace(cpu_count=lambda: 3),
            "stop_active_processes": lambda: None, "windows_harnesses": lambda *_: [gpui.WINDOWS_ATTACHED],
            "windows_selectors": lambda *_: {"app": None, "gpui_windows": None},
        }
        exec(resumable_windows_scheduler(), names)
        seen, paths, ends = set(), [()], set()
        most = {"early": 0, "beside": 0}
        while paths:
            path = paths.pop()
            schedule = WindowsSchedule(names, sweeps, forget_early)
            try:
                for choice in path:
                    schedule.step(choice)
                while (key := schedule.key()) not in seen:
                    seen.add(key)
                    self.check(schedule, most)
                    choices = schedule.choices(failures)
                    if not choices:
                        self.check_end(schedule)
                        ends.add(schedule.failed)
                        break
                    paths.extend((*path, choice) for choice in choices[1:])
                    path = (*path, choices[0])
                    schedule.step(choices[0])
            finally:
                schedule.abandon()
        return len(seen), most, ends

    def check(self, schedule, most):
        running = schedule.running()
        desktop, sweeps = running & schedule.DESKTOP, running & set(schedule.SWEEPS)
        self.assertLessEqual(len(desktop), 1)
        self.assertFalse(desktop and schedule.WINDOW_TEST in running, "a test that opens a window ran beside a harness")
        if schedule.building:
            self.assertLessEqual(len(sweeps), gpui.WINDOWS_EARLY_WORKERS)
            self.assertNotIn(schedule.WINDOW_TEST, running)
            most["early"] = max(most["early"], len(sweeps))
        most["beside"] = max(most["beside"], len(sweeps) if desktop else 0)
        for job in schedule.jobs():
            if isinstance(job.error, AssertionError):
                raise job.error
        if schedule.main.error is not None and schedule.failed is None:
            raise schedule.main.error
        if schedule.reported:
            self.assertIsNone(schedule.failed)
            self.assertFalse(running)
            self.assertLessEqual(schedule.work, schedule.finished)

    def check_end(self, schedule):
        self.assertTrue(all(job.done() for job in [schedule.main, *schedule.jobs()]), "the run is stuck")
        self.assertEqual(schedule.reported, schedule.failed is None)
        if schedule.failed is not None:
            self.assertEqual(str(schedule.main.error), f"{schedule.failed} broke")
            self.assertTrue(schedule.streaming.cancelled.is_set())

    def test_every_order_of_the_windows_stream_runs_each_test_once_and_never_shares_the_desktop(self):
        _, most, ends = self.explore()
        self.assertEqual((most, ends), ({"early": 2, "beside": 3}, {None}))

    def test_a_failure_at_any_point_of_the_windows_stream_stops_it_and_never_reports_success(self):
        _, _, ends = self.explore(sweeps=2, failures=True)
        self.assertEqual(ends, {
            None, *WindowsSchedule.DESKTOP, *WindowsSchedule.SWEEPS[:2], WindowsSchedule.WINDOW_TEST,
            "app", "gpui_windows", "cargo app", "cargo gpui_windows",
        })

    def test_the_windows_state_space_finds_a_sweep_nobody_waits_for(self):
        with self.assertRaisesRegex(ValueError, "windows: missing"):
            self.explore(forget_early=True)


class RunnerTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.scratch = Path(temporary.name)
        self.lock = threading.Lock()
        self.events = []
        self.active = 0
        self.most_active = 0

    def note(self, event):
        with self.lock:
            self.events.append(event)

    def harness(self, delay_event=None):
        def fake(exe, manifest_dir, **options):
            with self.lock:
                self.active += 1
                self.most_active = max(self.most_active, self.active)
                self.events.append(("start", exe.name, options.get("xvfb_display")))
            if delay_event is not None:
                delay_event.wait(5)
            with self.lock:
                self.active -= 1
                self.events.append(("end", exe.name))
            return ""
        return fake

    def executables(self, pairs):
        return {pair: (Path(pair[1]), self.scratch) for pair in pairs}

    def test_libtest_chunks_spread_neighbouring_cases_and_keep_every_name_once(self):
        self.assertEqual(gpui.LIBTEST_CHUNK_TESTS, 4)
        names = [f"tests::sweep::case_{i:03}" for i in range(100)]
        chunks = gpui.libtest_chunks(names, gpui.LIBTEST_CHUNK_TESTS)
        self.assertEqual(len(chunks), 25)
        self.assertEqual(sorted(n for chunk in chunks for n in chunk), sorted(names))
        self.assertTrue(all(names[i] not in chunk or names[i + 1] not in chunk
                            for chunk in chunks for i in range(len(names) - 1)))
        tight = gpui.libtest_chunks(names, 100, max_chars=300)
        self.assertTrue(all(sum(len(n) + 3 for n in chunk) <= 300 for chunk in tight))
        self.assertEqual(sorted(n for chunk in tight for n in chunk), sorted(names))
        self.assertEqual(gpui.libtest_chunks([], gpui.LIBTEST_CHUNK_TESTS), [])

    def test_windows_jobs_split_race_lab_skip_harnesses_and_count_ignored(self):
        app, ui = Path("app.exe"), Path("ui.exe")
        harness = Path("refusal_dialog_attached.exe")
        other = Path("gpui_platform.exe")
        standard = [
            ("app", "app", ("lib",), app, self.scratch),
            ("app", "refusal_dialog_attached", ("test",), harness, self.scratch),
            ("ui", "ui", ("lib",), ui, self.scratch),
            ("gpui_platform", "gpui_platform", ("lib",), other, self.scratch),
        ]
        listings = {
            (app, False): ["race_lab::a", "race_lab::b", "store::c", "store::ignored"],
            (app, True): ["store::ignored"],
            (ui, False): ["tests::race_lab::not_the_lab"],
            (ui, True): [],
        }

        def listing(exe, manifest_dir, *, ignored=False):
            self.assertNotIn(exe, (harness, other))
            return listings[exe, ignored]

        with patch.object(gpui, "list_libtests", side_effect=listing):
            jobs, expected, ignored = gpui.windows_libtest_jobs(standard, ["app", "ui"])
        self.assertEqual(expected, {
            "app/app/race_lab::a", "app/app/race_lab::b",
            "app/app/store::c", "ui/ui/tests::race_lab::not_the_lab",
        })
        self.assertEqual(ignored, {"app/app/store::ignored"})
        races = sorted(n for job in jobs if job.race for n in job.names)
        self.assertEqual(races, ["race_lab::a", "race_lab::b"])
        self.assertTrue(all(job.exe == app for job in jobs if job.race))
        with patch.object(gpui, "list_libtests", side_effect=listing):
            reordered, _, _ = gpui.windows_libtest_jobs(standard[::-1], ["app", "ui"])
        self.assertEqual(
            [(job.exe, job.names, job.race) for job in reordered],
            [(job.exe, job.names, job.race) for job in jobs],
        )

    def test_libtest_jobs_hold_race_lab_to_two_and_keep_every_worker_busy(self):
        jobs = [gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, [f"race_lab::{i}"], race=True)
                for i in range(6)]
        jobs += [gpui.LibtestJob("ui", "ui", Path("u.exe"), self.scratch, [f"t{i}"]) for i in range(8)]
        racing = [0]
        most = [0]
        order = []
        gate = threading.Lock()
        two_racing = threading.Event()

        def run(job):
            with gate:
                order.append(job.race)
                racing[0] += job.race
                most[0] = max(most[0], racing[0])
                if racing[0] == 2:
                    two_racing.set()
            if job.race:
                two_racing.wait(5)
            with gate:
                racing[0] -= job.race
            return {job.identity(name) for name in job.names}

        with contextlib.redirect_stdout(io.StringIO()):
            passed = gpui.run_libtest_jobs(jobs, workers=4, race_limit=2, run_job=run)
        self.assertEqual(most[0], 2)
        self.assertEqual(len(passed), 14)
        order.clear()
        two_racing.set()
        with contextlib.redirect_stdout(io.StringIO()):
            gpui.run_libtest_jobs(list(reversed(jobs)), workers=1, race_limit=2, run_job=run)
        self.assertEqual(order, [True] * 6 + [False] * 8)

    def test_libtest_jobs_schedule_heaviest_batches_first(self):
        jobs = [
            gpui.LibtestJob("p", "t", Path("x.exe"), self.scratch, ["n1"]),
            gpui.LibtestJob("p", "t", Path("x.exe"), self.scratch, ["n2", "n3", "n4", "n5"]),
            gpui.LibtestJob("p", "t", Path("x.exe"), self.scratch, ["n6", "n7"]),
            gpui.LibtestJob("p", "t", Path("x.exe"), self.scratch, ["r1"], race=True),
            gpui.LibtestJob("p", "t", Path("x.exe"), self.scratch, ["r2", "r3", "r4"], race=True),
        ]
        seen = []

        def run(job):
            seen.append((job.race, len(job.names)))
            return {job.identity(name) for name in job.names}

        with contextlib.redirect_stdout(io.StringIO()):
            passed = gpui.run_libtest_jobs(jobs, workers=1, race_limit=2, run_job=run)
        self.assertEqual(len(passed), 11)
        self.assertEqual(seen, [(True, 3), (True, 1), (False, 4), (False, 2), (False, 1)])

    def test_slow_prefixes_become_singleton_chunks_and_schedule_before_fast_batches(self):
        self.assertEqual(gpui.LIBTEST_RACE_CHUNK_TESTS, 1)
        app, integ = Path("app.exe"), Path("integration.exe")
        standard = [
            ("app", "app", ("lib",), app, self.scratch),
            ("app", "integration", ("test",), integ, self.scratch),
        ]
        listings = {
            (app, False): [
                "race_lab::a", "race_lab::b", "race_lab::c", "race_lab::d", "race_lab::e",
                "adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced",
                "adopt::tests::other",
                "os_secrets::secret_service::one", "os_secrets::secret_service::two",
                "store::a", "store::b", "store::c", "store::d",
            ],
            (app, True): [],
            (integ, False): [
                "shutdown_exit::one", "shutdown_exit::two", "shutdown_exit::three", "shutdown_exit::four",
                "drain::a", "drain::b", "drain::c", "drain::d",
            ],
            (integ, True): [],
        }
        with patch.object(gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False: listings[exe, ignored]):
            win_jobs, win_expected, _ = gpui.windows_libtest_jobs(standard, ["app"])
        with patch.object(gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False: listings[exe, ignored]):
            linux_jobs, linux_expected, _ = gpui.linux_libtest_jobs(standard, ["app"])
        self.assertEqual(win_expected, linux_expected)
        self.assertEqual(gpui.libtest_test_weight("adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced"), 20)
        for label, jobs in (("windows", win_jobs), ("linux", linux_jobs)):
            by_name = {name: job for job in jobs for name in job.names}
            for prefix in ("race_lab::", "adopt::tests::", "shutdown_exit::"):
                matched = [name for name in by_name if name.startswith(prefix)]
                self.assertTrue(matched, label)
                for name in matched:
                    self.assertEqual(by_name[name].names, [name], f"{label}: {name}")
            self.assertEqual(by_name["adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced"].weight, 20)
            self.assertFalse(by_name["adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced"].race)
            if label == "windows":
                self.assertTrue(all(by_name[f"race_lab::{k}"].race for k in "abcde"))
                self.assertFalse(any(by_name[f"shutdown_exit::{k}"].race for k in ("one", "two", "three", "four")))
            else:
                self.assertTrue(all(by_name[f"os_secrets::secret_service::{k}"].race for k in ("one", "two")))
                self.assertEqual(by_name["os_secrets::secret_service::one"].names, ["os_secrets::secret_service::one"])
                self.assertEqual(by_name["os_secrets::secret_service::two"].names, ["os_secrets::secret_service::two"])
                self.assertFalse(any(by_name[f"race_lab::{k}"].race for k in "abcde"))
        order = []
        with contextlib.redirect_stdout(io.StringIO()):
            gpui.run_libtest_jobs(
                [
                    gpui.LibtestJob("app", "app", app, self.scratch, ["store::a", "store::b", "store::c", "store::d"]),
                    gpui.LibtestJob("ui", "ui", Path("u.exe"), self.scratch, ["ui::1", "ui::2", "ui::3", "ui::4"]),
                    gpui.LibtestJob("app", "integration", integ, self.scratch, ["shutdown_exit::one"]),
                    gpui.LibtestJob("app", "app", app, self.scratch, ["adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced"]),
                    gpui.LibtestJob("app", "app", app, self.scratch, ["race_lab::a"]),
                ],
                workers=1,
                race_limit=2,
                run_job=lambda job: (order.append(job.names[0]), {job.identity(n) for n in job.names})[1],
            )
        self.assertEqual(
            order,
            [
                "shutdown_exit::one",
                "adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced",
                "race_lab::a",
                "ui::1",
                "store::a",
            ],
        )

    def test_linux_splits_model_searches_across_shards_and_batches_mirrored_examples(self):
        adapters = [f"stateright_adapters::model::{name}_peers" for name in ("bookmark", "pinned", "settings_and_tabs")]
        state = ["model_check::bookmarks::bookmarks", "model_check::panes::mirrors", "model_check::panes::panes"]
        examples = [
            f"stateright_adapters::model::tied_{name}_in_mirrored_windows"
            for name in ("members", "nested_group", "rows", "tiles")
        ]
        standard = [
            ("state", "model_check", ("test",), Path("state"), self.scratch),
            ("sync", "stateright_adapters", ("test",), Path("adapters"), self.scratch),
        ]
        listings = {(Path("state"), False): state, (Path("adapters"), False): adapters + examples}
        with patch.object(gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False, **_kw: [] if ignored else listings[exe, False]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["state", "sync"])
        shards = [gpui.shard_libtest_jobs(jobs, index, 6) for index in range(1, 7)]
        self.assertCountEqual([job.names for shard in shards for job in shard[:1]], [[name] for name in adapters + state])
        self.assertEqual([job.names for shard in shards for job in shard[1:]], [examples])
        self.assertCountEqual((job.identity(n) for shard in shards for job in shard for n in job.names), expected)

    def test_linux_starts_expensive_ui_sweeps_on_separate_shards_before_ordinary_batches(self):
        heavy = {
            "tests::titlebar_double_click_targets::double_clicking_any_top_bar_control_high_or_centred_never_zooms": 160,
            "tests::config_matrix::the_fast_matrix_matches_its_baseline_for_outer_folds_with_the_active_tab_inside_in_the_sidebar": 210,
            "tests::top_apps_boundary::a_row_swept_across_six_top_apps_and_collapsed_pinned_folders_never_flips_back": 370,
            "tests::top_apps_boundary::a_row_swept_across_nine_top_apps_and_collapsed_pinned_folders_never_flips_back": 370,
            "tests::nested_fold::nested_folds_of_400_tabs_with_the_active_tab_outside_stay_inside_the_frame_budget": 30,
        }
        ordinary = [
            "onboarding::overlay_motion::tests::leaving_fades_out_and_grows_the_card_over_400ms",
            "sidebar::strip_layout::tests::dragging_past_a_neighbours_centre_moves_the_slot",
            "tests::nested_fold::nested_folds_of_20_tabs_with_the_active_tab_outside_stay_inside_the_frame_budget",
            "tests::titlebar_double_click_targets::double_clicking_the_top_of_the_page_never_zooms",
        ]
        standard = [("ui", "ui", ("lib",), Path("ui"), self.scratch)]
        with patch.object(gpui, "list_libtests", side_effect=[[], [*ordinary, *heavy]]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["ui"])
        shards = [gpui.shard_libtest_jobs(jobs, index, 5) for index in range(1, 6)]
        self.assertEqual(
            {tuple(job.names): job.weight for shard in shards for job in shard[:1]},
            {(name,): weight for name, weight in heavy.items()},
        )
        self.assertEqual([job.names for shard in shards for job in shard[1:]], [ordinary])
        self.assertCountEqual((job.identity(n) for shard in shards for job in shard for n in job.names), expected)

    def test_linux_balances_full_sweeps_and_starts_state_outliers_before_batches(self):
        sweeps = [
            f"tests::top_apps_boundary::a_row_swept_across_{layout}_top_apps_and_collapsed_pinned_folders_never_flips_back"
            for layout in ("three", "six", "nine", "balanced")
        ]
        titlebar = "tests::titlebar_double_click_targets::double_clicking_any_top_bar_control_high_or_centred_never_zooms"
        folds = [
            f"tests::config_matrix::the_fast_matrix_matches_its_baseline_for_{part}_in_the_sidebar"
            for part in ("outer_folds_with_the_active_tab_inside", "outer_folds_with_the_active_tab_outside", "inner_folds")
        ]
        keys = "tests::config_matrix::the_fast_matrix_matches_its_baseline_for_keys_in_the_sidebar"
        displays = "tests::top_apps_scale::top_apps_keep_their_columns_on_1x_and_3x_displays"
        placement = "groups_placement_io_scale::scale_benchmarks_groups_placement_cycle_pin_unload_and_bookmarks"
        ui = [
            *sweeps, titlebar, *folds, displays,
            "tests::top_apps_boundary::a_row_held_at_the_edge_of_six_top_apps_settles_from_above",
            "tests::top_apps_boundary::a_row_held_at_the_edge_of_six_top_apps_settles_from_below",
            "tests::top_apps_scale::top_apps_keep_their_columns_at_every_fractional_scale",
            keys,
            "tests::config_matrix::the_fast_matrix_matches_its_baseline_for_folds_in_the_top_strip",
            *(f"tests::nested_fold::nested_folds_of_400_tabs_with_the_active_tab_{active}_stay_inside_the_frame_budget"
              for active in ("inner", "outer", "outside")),
        ]
        state = [
            "store::a_stale_base_is_refused_so_a_dispatch_in_between_is_never_lost",
            placement,
            "reduce_scale::a_page_update_and_a_tab_switch_cost_at_scale",
            "action_sequences::any_sequence_of_actions_keeps_the_state_consistent",
        ]
        app = [
            "race_lab::cold_init::class3_sync_cold_init",
            "race_lab::control_writes::class6_a_reply_only_writes_while_its_request_is_still_the_latest",
            "adopt::tests::backup_manifest_scan_and_partial_limits_are_enforced",
            "gpui_chaos_isolation::seeded_shared_top_apps_and_link_isolation",
            "os_secrets::secret_service::test",
        ]
        standard = [
            ("app", "app", ("lib",), Path("app"), self.scratch),
            ("state", "integration", ("test",), Path("state"), self.scratch),
            ("ui", "ui", ("lib",), Path("ui"), self.scratch),
        ]
        ordinary = [f"store::fast_{n}" for n in range(5760)]
        listings = {Path("app"): app, Path("state"): state + ordinary, Path("ui"): ui}
        with patch.object(gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False, **_kw: [] if ignored else listings[exe]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, [row[0] for row in standard])
        shards = [gpui.shard_libtest_jobs(jobs, i, 5) for i in range(1, 6)]
        self.assertCountEqual((j.identity(n) for shard in shards for j in shard for n in j.names), expected)
        weights = [sum(j.weight for j in shard) for shard in shards]
        self.assertLessEqual(max(weights) - min(weights), 4)
        leaders = {*sweeps, keys}
        for count in (8, 12):
            partitions = [gpui.shard_libtest_jobs(jobs, i, count) for i in range(1, count + 1)]
            self.assertCountEqual((j.identity(n) for shard in partitions for j in shard for n in j.names), expected)
            loads = [sum(j.weight for j in shard) for shard in partitions]
            self.assertLessEqual(max(loads), min(loads) * 1.03)
            if count == 12:
                slow = leaders | {displays, gpui.CONTROL_WRITE_ORDERINGS}
                self.assertEqual(sum(any(j.names[0] in slow for j in shard) for shard in partitions), len(slow))
        self.assertEqual([gpui.libtest_test_weight(name) for name in folds], [210] * 3)
        self.assertEqual(gpui.libtest_test_weight(keys), 380)
        self.assertEqual(gpui.libtest_test_weight("store::harness::scenarios::the_store_keeps_every_invariant_at_every_crash_point_and_failed_write"), 40)
        outliers = set(ui + state)
        for shard in shards:
            started = []
            with contextlib.redirect_stdout(io.StringIO()):
                gpui.run_libtest_jobs(
                    shard[::-1], workers=1, race_limit=1, race_first=False,
                    run_job=lambda job: started.append(job) or set(job.names),
                )
            self.assertIn(started[0].names[0], leaders)
            self.assertEqual([j.weight for j in started], sorted((j.weight for j in shard), reverse=True))
            for job in started:
                if outliers.intersection(job.names):
                    self.assertEqual(len(job.names), 1)
                    self.assertGreater(job.weight, gpui.LIBTEST_SECRET_SERVICE_WEIGHT)

    def test_linux_isolates_and_spreads_heavy_a11y_focus_keyboard_and_soak_tests(self):
        heavy = {
            "tests::a11y_coverage::old_labels_in_onboarding_checkboxes": 20,
            "tests::viewless_page_focus_walk::a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_in_the_first_third_of_paths": 160,
            "tests::viewless_page_focus_walk::a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_in_the_second_third_of_paths": 160,
            "tests::viewless_page_focus_walk::a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_in_the_last_third_of_paths": 160,
            "tests::keyboard_owner::no_three_moves_of_the_keyboard_leave_ardia_waiting_for_a_key_the_page_hears": 330,
            "tests::command_bar_soak::new_tab_opens_the_bar_after_every_three_things_that_can_happen": 340,
            "tests::a11y_coverage::old_labels_in_onboarding_choices": 20,
            "tests::a11y_coverage::old_labels_in_live_folders": 20,
            "tests::command_bar_soak::new_tab_still_opens_the_bar_after_hours_of_use": 130,
        }
        ordinary = [f"popovers::downloads::tests::fast_{i}" for i in range(64)]
        standard = [("ui", "ui", ("lib",), Path("ui"), self.scratch)]
        with patch.object(gpui, "list_libtests", side_effect=[[], [*ordinary, *heavy]]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["ui"])
        by_names = {tuple(job.names): job for job in jobs}
        for name, weight in heavy.items():
            self.assertIn((name,), by_names)
            self.assertEqual(by_names[(name,)].weight, weight)
        shards = [gpui.shard_libtest_jobs(jobs, index, len(heavy)) for index in range(1, len(heavy) + 1)]
        placed = {
            name: index
            for index, shard in enumerate(shards)
            for job in shard
            for name in job.names
            if name in heavy
        }
        self.assertEqual(len(set(placed.values())), len(heavy))
        self.assertCountEqual((j.identity(n) for shard in shards for j in shard for n in j.names), expected)

    def test_linux_starts_each_part_of_the_translation_waits_first_on_a_shard_of_its_own(self):
        source = (gpui.REPO / "crates/app/tests/integration/translate_waits.rs").read_text()
        names = [f"translate::waits::{name}" for name in re.findall(r"#\[test\]\s+fn (\w+)", source)]
        parts = [name for name in names if gpui.is_singleton_libtest(name)]
        self.assertEqual(
            {name.rpartition("_part_")[2]: gpui.libtest_test_weight(name) for name in parts},
            {"one": 400, "two": 540, "three": 480, "four": 380},
        )
        self.assertEqual(
            [name for name in names if name not in parts],
            ["translate::waits::the_four_parts_take_every_second_step_exactly_once"],
        )
        ordinary = [f"sidebar::fast_{i}" for i in range(800)]
        standard = [("app", "integration", ("test",), Path("integration"), self.scratch)]
        with patch.object(gpui, "list_libtests", side_effect=[[], [*ordinary, *names]]), \
                patch.object(gpui, "manifest_custom_harnesses", return_value=[]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["app"])
        shards = [gpui.shard_libtest_jobs(jobs, index, 4) for index in range(1, 5)]
        self.assertCountEqual([shard[0].names for shard in shards], [[name] for name in parts])
        self.assertCountEqual([job.identity(n) for shard in shards for job in shard for n in job.names], expected)

    def test_linux_splits_slow_ui_and_app_batches_and_frontloads_timeouts(self):
        ui = [
            "onboarding::setup_code::tests::lines_describe_what_a_code_brings",
            "sidebar::strip_counts::tests::scrolls_stalls_and_picks_after_a_scroll_are_counted_per_strip",
            "tests::ntp_placement::command_t_in_minimalism_after_an_engine_backed_new_tab_opens_the_command_bar",
            "tests::toast_frames::copying_again_keeps_the_shown_toast_in_place_instead_of_dropping_it_in_again",
            "popovers::toast::tests::a_pointer_that_jumps_to_the_next_toast_restarts_the_one_it_left",
            "site::tests::prompt_input_waits_for_the_prompt_to_settle",
            "tests::peek_split_find::peek_commands_close_promote_zoom_mute_and_find_act_on_the_peek",
            "tests::window_forget::a_closed_browser_window_leaves_no_per_window_state_behind",
        ]
        app = [
            "extension_package::tests::missing_manifest_and_bad_locales_answer_the_old_errors",
            "platform::backend::notifications::freedesktop::tests::an_unanswered_fresh_portal_post_is_withdrawn_using_its_reserved_id",
            "shutdown_exit::a_write_that_finishes_but_fails_still_lets_the_quit_end_with_exit_0",
        ]
        standard = [
            ("app", "app", ("lib",), Path("app"), self.scratch),
            ("ui", "ui", ("lib",), Path("ui"), self.scratch),
        ]
        listings = {Path("app"): app, Path("ui"): ui}
        with patch.object(gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False, **_kw: [] if ignored else listings[exe]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["app", "ui"])
        shards = [gpui.shard_libtest_jobs(jobs, i, 12) for i in range(1, 13)]
        self.assertCountEqual((j.identity(n) for shard in shards for j in shard for n in j.names), expected)
        self.assertEqual(sum(bool(shard) for shard in shards), len(expected))
        weights = {job.names[0]: job.weight for job in jobs}
        for timeout in app[1:]:
            self.assertGreater(weights[timeout], weights[app[0]])

    def test_shard_libtest_jobs_spreads_heavy_singletons_and_race_jobs_evenly(self):
        app, integ, ui = Path("a.exe"), Path("i.exe"), Path("u.exe")
        jobs = [
            gpui.LibtestJob("app", "app", app, self.scratch, [f"race_lab::r{i:02}"], race=True)
            for i in range(17)
        ] + [
            gpui.LibtestJob("app", "integration", integ, self.scratch, [f"shutdown_exit::s{i}"])
            for i in range(7)
        ] + [
            gpui.LibtestJob("ui", "ui", ui, self.scratch, [f"ui::{i}_{j}" for j in range(4)])
            for i in range(16)
        ] + [
            gpui.LibtestJob("app", "app", app, self.scratch, [f"fast::{i}_{j}" for j in range(4)])
            for i in range(24)
        ]
        shards = [gpui.shard_libtest_jobs(jobs, index, 8) for index in range(1, 9)]
        dealt = [job for shard in shards for job in shard]
        self.assertEqual(
            sorted((job.package, job.target, tuple(job.names)) for job in dealt),
            sorted((job.package, job.target, tuple(job.names)) for job in jobs),
        )
        race_counts = [sum(1 for job in shard if job.race) for shard in shards]
        self.assertEqual(sorted(race_counts), [2, 2, 2, 2, 2, 2, 2, 3])
        shutdown_counts = [
            sum(1 for job in shard if job.names[0].startswith("shutdown_exit::"))
            for shard in shards
        ]
        self.assertEqual(sorted(shutdown_counts), [0, 1, 1, 1, 1, 1, 1, 1])
        weights = [sum(job.weight for job in shard) for shard in shards]
        self.assertLessEqual(max(weights) - min(weights), 12)
        self.assertEqual(gpui.shard_libtest_jobs(jobs, 1, 1), jobs)
        initial = [160, 80, 30, 30, 0]
        control_job = gpui.LibtestJob(
            "app",
            "app",
            app,
            self.scratch,
            ["race_lab::control_writes::class6_a_reply_only_writes_while_its_request_is_still_the_latest"],
            race=True,
        )
        import_job = gpui.LibtestJob(
            "app",
            "app",
            app,
            self.scratch,
            ["import_run::tests::patience::a_part_that_never_answers_fails_alone_whichever_it_is"],
        )
        self.assertEqual(control_job.weight, 190)
        self.assertEqual(import_job.weight, 150)
        weighted = [
            gpui.shard_libtest_jobs([control_job, import_job, *jobs], index, 5, initial_loads=initial)
            for index in range(1, 6)
        ]
        self.assertIn(control_job, weighted[4])
        self.assertNotIn(import_job, weighted[4])
        self.assertEqual(sum(len(shard) for shard in weighted), len(jobs) + 2)

    def test_linux_shard_initial_loads_keep_heavy_singletons_off_the_harness_shard(self):
        self.assertEqual(set(gpui.LINUX_HARNESS_SECONDS), set(gpui.LINUX_HARNESSES))
        per_second = gpui.LINUX_WEIGHT_PER_HARNESS_SECOND
        self.assertEqual(gpui.linux_shard_initial_loads(gpui.LINUX_HARNESSES, 1), [0])
        self.assertEqual(gpui.linux_shard_initial_loads([], 8), [0] * 8)
        self.assertEqual(
            gpui.linux_shard_initial_loads(gpui.LINUX_HARNESSES, 8),
            [0, 0, 0, 0, 0, 0, 0, gpui.LINUX_HARNESS_SECONDS["gpui_platform", "attached_linux"] * per_second],
        )
        non_visual = [pair for pair in gpui.LINUX_HARNESSES if pair != gpui.GOLDEN_IMAGES]
        self.assertEqual(
            gpui.linux_shard_initial_loads(non_visual, 4),
            [0, 0, 0, gpui.LINUX_HARNESS_SECONDS["gpui_platform", "attached_linux"] * per_second],
        )
        self.assertEqual(
            gpui.linux_shard_initial_loads([gpui.GOLDEN_IMAGES], 4),
            [0, 0, 0, gpui.LINUX_HARNESS_SECONDS[gpui.GOLDEN_IMAGES] * per_second],
        )
        standard = [("sync", "stateright_adapters", ("test",), Path("stateright"), self.scratch)]
        pinned = "stateright_adapters::model::pinned_peers"
        names = [pinned, *(f"ordinary{i}" for i in range(64000))]
        with patch.object(gpui, "list_libtests", side_effect=[[], names]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["sync"])
        initial = gpui.linux_shard_initial_loads(gpui.LINUX_HARNESSES, 8)
        shards = [gpui.shard_libtest_jobs(jobs, i, 8, initial_loads=initial) for i in range(1, 9)]
        pinned_shard = next(i for i, shard in enumerate(shards) if any(job.names == [pinned] for job in shard))
        self.assertNotEqual(pinned_shard, 7)
        last_weight = sum(job.weight for job in shards[7])
        other_min = min(sum(job.weight for job in shard) for shard in shards[:7])
        self.assertGreater(last_weight, 0)
        self.assertLess(last_weight, other_min - 1800)
        self.assertCountEqual([job.identity(n) for shard in shards for job in shard for n in job.names], expected)
        tiny_standard = [("app", "app", ("lib",), Path("app"), self.scratch)]
        with patch.object(gpui, "list_libtests", side_effect=[[], ["a", "b"]]):
            tiny_jobs, tiny_expected, _ = gpui.linux_libtest_jobs(tiny_standard, ["app"])
        tiny_shards = [
            gpui.shard_libtest_jobs(tiny_jobs, i, 2, initial_loads=gpui.linux_shard_initial_loads([gpui.GOLDEN_IMAGES], 2))
            for i in (1, 2)
        ]
        self.assertEqual(tiny_shards[1], [])
        self.assertCountEqual([job.identity(n) for shard in tiny_shards for job in shard for n in job.names], tiny_expected)

    def test_the_linux_harness_shard_ends_with_the_others_on_a_full_run(self):
        harness_seconds = {"attached_linux": 43.5, "refusal_dialog_attached": 2.1, "fake_engine": 4.5, "shots": 23.6}
        workers = 4
        workflow = (gpui.REPO / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        job = re.search(r"^  rust-tests:\n(.*?)^  \S", workflow, re.MULTILINE | re.DOTALL).group(1)
        self.assertIn(f"runs-on: blacksmith-{workers}vcpu-ubuntu-2404\n", job)
        shard_count = len(re.search(r"^ +shard: \[([\d, ]+)\]$", job, re.MULTILINE).group(1).split(","))
        scenarios = (
            ("full", gpui.LINUX_HARNESSES, ((12, 420, 20.5), (29, 170, 8.7), (22, 50, 2.6), (190, 20, 0.25)), 4390, 0.38),
            ("images only", (gpui.GOLDEN_IMAGES,), ((12, 410, 20.0), (25, 175, 8.9), (14, 50, 2.4), (187, 20, 0.25)), 3100, 0.46),
        )
        for name, harnesses, isolated, chunks, chunk_seconds in scenarios:
            seconds = {}
            jobs = []

            def add(label, count, weight, duration, tests):
                for i in range(count):
                    job = gpui.LibtestJob("app", label, Path(label), self.scratch, [f"t{i}_{n}" for n in range(tests)], weight=weight)
                    seconds[job] = duration
                    jobs.append(job)

            for tier, (count, weight, duration) in enumerate(isolated):
                add(f"isolated{tier}", count, weight, duration, 1)
            add("ordinary", chunks, 6, chunk_seconds, 4)
            shards = [gpui.shard_linux_libtest_jobs(jobs, i, shard_count, harnesses) for i in range(1, shard_count + 1)]
            self.assertCountEqual([job for shard in shards for job in shard], jobs)
            ends = [sum(seconds[job] for job in shard) / workers for shard in shards]
            ends[-1] += max(harness_seconds[target] for _, target in harnesses)
            with self.subTest(name=name, ends=[round(end, 1) for end in ends]):
                self.assertGreater(len(shards[-1]), 0)
                self.assertLess(abs(ends[-1] - max(ends[:-1])), 10)

    def test_linux_starts_slow_sync_batches_before_ordinary_ones_and_spreads_them(self):
        pinned = "stateright_adapters::model::pinned_peers"
        listings = {
            Path("sync"): [pinned, *(f"adapters::case_{i:02}" for i in range(48))],
            Path("app"): [f"fast_{i:03}" for i in range(480)],
        }
        standard = [(name, name, ("lib",), Path(name), self.scratch) for name in ("app", "sync")]

        def listed(exe, _manifest, *, ignored=False, **_options):
            return [] if ignored else listings[exe]

        with patch.object(gpui, "list_libtests", side_effect=listed):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["app", "sync"])
            mac_jobs, mac_expected, _ = gpui.macos_libtest_jobs(standard, ["app", "sync"])
        batches = [job for job in jobs if job.package == "sync" and job.names != [pinned]]
        self.assertEqual({job.weight for job in batches}, {16 * gpui.LIBTEST_CHUNK_TESTS})
        self.assertEqual([job.weight for job in jobs if job.names == [pinned]], [630])
        self.assertEqual({job.weight for job in jobs if job.package == "app"}, {gpui.LIBTEST_CHUNK_TESTS})
        self.assertTrue(all(job.weight == len(job.names) for job in mac_jobs if pinned not in job.names))
        self.assertEqual(mac_expected, expected)
        shards = [gpui.shard_linux_libtest_jobs(jobs, i, 4, []) for i in range(1, 5)]
        self.assertCountEqual([job.identity(n) for shard in shards for job in shard for n in job.names], expected)
        for shard in shards:
            packages = [job.package for job in shard]
            self.assertEqual(packages, sorted(packages, reverse=True))
        loads = [sum(job.weight for job in shard) for shard in shards if all(job.names != [pinned] for job in shard)]
        self.assertLessEqual(max(loads) - min(loads), gpui.LIBTEST_CHUNK_TESTS)

    def test_a_harness_logs_how_long_it_ran(self):
        exe = self.scratch / "attached_linux-0123456789abcdef"
        clock = iter((100.0, 131.5))
        with patch.object(gpui, "run_logged", return_value=(0, "attached_linux: all checks passed\n")), \
                patch.object(gpui.time, "monotonic", side_effect=lambda: next(clock)), \
                contextlib.redirect_stdout(io.StringIO()) as out:
            gpui.run_harness_binary(exe, self.scratch, xvfb_display=99, capture_output=True)
        self.assertEqual(out.getvalue(), f"==> harness {exe.name} ended after 31.5s\n")

    def test_a_harness_part_is_named_in_its_time_and_its_failure(self):
        for name, parts in gpui.MACOS_HARNESS_PARTS.values():
            with patch.object(gpui, "run_logged", return_value=(1, "FAIL a check\n")), \
                    contextlib.redirect_stdout(io.StringIO()) as out, \
                    self.assertRaisesRegex(ValueError, f"^harness probe {parts[0]} failed "):
                gpui.run_harness_binary(Path("probe"), self.scratch, capture_output=True, env_extra={name: parts[0]})
            self.assertRegex(out.getvalue(), f"^==> harness probe {parts[0]} ended after ")

    def test_linux_timer_waits_leave_every_cpu_worker_to_other_tests(self):
        waits = [
            "shutdown_exit::a_healthy_quit_logs_no_step_as_unfinished",
            "pin_handoff::open_in_split_view_splits_the_clicked_pin_when_another_window_holds_its_page",
            "pin_handoff::a_pin_isnt_split_after_all_when_another_tab_is_picked_first",
        ]
        names = [*waits, "race_lab::cold_init::class3_sync_cold_init", "content_blocker::tests::a_start_that_fails_or_hangs_lets_the_page_go_in_time", *(f"ordinary{i}" for i in range(60))]
        standard = [("app", "app", ("lib",), Path("app"), self.scratch)]
        with patch.object(gpui, "list_libtests", side_effect=[[], names]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["app"])
        self.assertCountEqual([job.names for job in jobs if job.waits], [[name] for name in waits])
        shards = [gpui.shard_linux_libtest_jobs(jobs, i, 3, []) for i in (1, 2, 3)]
        self.assertCountEqual([job.identity(n) for shard in shards for job in shard for n in job.names], expected)
        self.assertEqual([sum(job.waits for job in shard) for shard in shards], [1, 1, 1])
        released = threading.Event()
        remaining = [len(jobs) - len(waits)]
        guard = threading.Lock()

        def run(job):
            if job.waits:
                self.assertTrue(released.wait(5))
            else:
                with guard:
                    remaining[0] -= 1
                    if not remaining[0]:
                        released.set()
            return {job.identity(n) for n in job.names}

        with contextlib.redirect_stdout(io.StringIO()):
            passed = gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, race_first=False, run_job=run, waiting_lanes=2)
            self.assertEqual(passed, expected)
            plain = gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, run_job=lambda job: {job.identity(n) for n in job.names})
        self.assertEqual(plain, expected)

    def test_every_linux_waiting_prefix_is_weighted_and_names_a_real_test(self):
        sources = [path.read_text() for path in (gpui.REPO / "crates/app").rglob("*.rs")]
        for prefix in gpui.LIBTEST_WAITING_TESTS:
            with self.subTest(prefix=prefix):
                self.assertTrue(gpui.is_singleton_libtest(prefix + "probe"))
                self.assertGreaterEqual(gpui.libtest_test_weight(prefix + "probe", "app"), 170)
                name = prefix.rsplit("::", 1)[1]
                self.assertTrue(any(f"fn {name}" in source for source in sources))

    def test_every_quit_that_waits_out_its_deadline_runs_in_a_waiting_lane(self):
        source = (gpui.REPO / "crates/app/tests/integration/shutdown_exit.rs").read_text()
        bodies = dict(re.findall(r"^fn (\w+)\([^{]*\{\n(.*?)^\}", source, re.MULTILINE | re.DOTALL))
        tests = re.findall(r"^#\[test\]\n(?:#\[[^\n]*\n)*fn (\w+)\(", source, re.MULTILINE)
        self.assertLessEqual({"run_logging_child", *tests}, set(bodies))
        runs_a_child = {"run_logging_child"}
        while callers := {
            name for name, body in bodies.items()
            if name not in runs_a_child and runs_a_child & set(re.findall(r"\b(\w+)\(", body))
        }:
            runs_a_child |= callers
        names = [f"shutdown_exit::{name}" for name in tests if name in runs_a_child]
        for name in (
            "usage_counts_stuck_on_their_way_to_the_disk_neither_hold_up_nor_fail_a_quit",
            "stalled_sync_ends_the_quit_on_time_and_the_session_is_saved_anyway",
        ):
            self.assertIn(f"shutdown_exit::{name}", names)
        for name in names:
            with self.subTest(name=name):
                job = gpui.LibtestJob("app", "integration", Path("integration"), self.scratch, [name])
                self.assertTrue(job.waits)
                self.assertGreaterEqual(job.weight, 350)

    def test_every_linux_test_built_on_a_fixed_wait_runs_in_a_waiting_lane(self):
        source = gpui.REPO / "crates/app/src"
        hook = r"wait_for\(\s*(?:&buffer\s*,\s*&app|Duration::from_\w+\([^)]+\))\s*,\s*\|_\|\s*false\b|\bpump_for\(\s*[^,]+,\s*Duration::from_\w+\([^)]+\)\s*\)"
        regression_children = tuple(
            (
                child.relative_to(source).as_posix(),
                "control_events::regressions::" + "::".join(child.relative_to(source / "control_events/regressions").with_suffix("").parts) + "::",
                hook,
                0,
            )
            for child in sorted((source / "control_events/regressions").rglob("*.rs"))
        )
        for path, module, waits, least in (
            ("control_events.rs", "control_events::tests::", hook, 0),
            ("control_events/regressions.rs", "control_events::regressions::", hook, 1),
            *regression_children,
        ):
            bodies = re.findall(
                r"^( *)#\[test\]\n(?: *#\[[^\n]*\n)*\1fn (\w+)\(\)[^{]*\{\n(.*?)^\1\}", (source / path).read_text(), re.MULTILINE | re.DOTALL,
            )
            names = [module + name for _, name, body in bodies if re.search(waits, body)]
            self.assertGreaterEqual(len(names), least, path)
            for name in names:
                with self.subTest(name=name):
                    self.assertTrue(gpui.LibtestJob("app", "app", Path("app"), self.scratch, [name]).waits)
                    self.assertTrue(gpui.is_singleton_libtest(name))

    def test_linux_longest_fixed_wait_starts_first_and_slow_ui_tests_leave_their_chunks(self):
        longest = "pin_handoff::open_in_split_view_splits_the_clicked_pin_when_another_window_holds_its_page"
        waits = [
            longest,
            "challenge::a_held_tab_announces_its_challenge_once_and_clears_once",
            "socket_methods::a_handoff_whose_client_closes_only_its_writing_half_waits_for_the_person",
        ]
        slow = {
            "tests::closed_tab_page_focus::no_control_on_an_internal_page_takes_the_keyboard_with_it": 410,
            "tests::window_buttons::linux_window_buttons_never_sit_on_the_page_on_any_desktop": 290,
            "tests::window_buttons::linux_window_buttons_leave_the_page_with_an_auto_hiding_toolbar": 170,
            "tests::window_buttons::linux_window_buttons_never_sit_on_a_side_panel_and_every_dock_rail": 120,
            "tests::window_buttons::linux_window_buttons_never_sit_on_a_side_panel": 70,
            "tests::window_buttons::linux_window_buttons_never_sit_on_a_left_dock_rail": 70,
            "tests::window_buttons::linux_window_buttons_never_sit_on_a_right_dock_rail": 70,
            "tests::window_buttons::linux_window_buttons_never_sit_on_a_top_dock_rail": 70,
        }
        fast = [f"content_blocker::tests::fast_{i}" for i in range(40)]
        standard = [("app", "app", ("lib",), Path("app"), self.scratch)]
        with patch.object(gpui, "list_libtests", side_effect=[[], [*fast, *slow, *waits]]):
            jobs, expected, _ = gpui.linux_libtest_jobs(standard, ["app"])
        self.assertCountEqual([job.names for job in jobs if job.waits], [[name] for name in waits])
        alone = {job.names[0]: job.weight for job in jobs if len(job.names) == 1}
        self.assertEqual({name: alone.get(name) for name in slow}, slow)
        self.assertEqual(max((job for job in jobs if job.waits), key=lambda job: job.weight).names, [longest])
        self.assertEqual(max(weight for _, weight in gpui.FIXED_WAITS), alone[longest])
        shards = [gpui.shard_linux_libtest_jobs(jobs, i, 3, []) for i in (1, 2, 3)]
        self.assertEqual([sum(job.waits for job in shard) for shard in shards], [1, 1, 1])
        self.assertCountEqual([job.identity(n) for shard in shards for job in shard for n in job.names], expected)

    def test_libtest_jobs_run_everything_before_reporting_every_failure(self):
        jobs = [gpui.LibtestJob("p", "t", Path("x.exe"), self.scratch, [name]) for name in ("a", "b", "c")]
        ran = []

        def run(job):
            ran.append(job.names[0])
            if job.names[0] != "b":
                raise ValueError(f"{job.names[0]} failed")
            return {job.identity("b")}

        progress = io.StringIO()
        with self.assertRaises(ValueError) as caught, contextlib.redirect_stdout(progress):
            gpui.run_libtest_jobs(jobs, workers=1, race_limit=2, run_job=run)
        self.assertEqual(progress.getvalue().count(" FAILED p/t "), 2)
        self.assertEqual(sorted(ran), ["a", "b", "c"])
        self.assertIn("a failed", str(caught.exception))
        self.assertIn("c failed", str(caught.exception))

    def test_a_libtest_chunk_must_report_every_name_it_was_given(self):
        job = gpui.LibtestJob("ui", "ui", Path("u.exe"), self.scratch, ["a::one", "a::two"])
        both = "running 2 tests\ntest a::one ... ok\ntest a::two ... ok\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.01s\n"
        one = "running 1 test\ntest a::one ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 10 filtered out; finished in 0.01s\n"

        def finished(stdout, code=0):
            return code, stdout

        with patch.object(gpui, "run_logged", return_value=finished(both)) as run:
            self.assertEqual(gpui.run_libtest_job(job), {"ui/ui/a::one", "ui/ui/a::two"})
        self.assertEqual(run.call_args.args[0][1:4], ["--exact", "--test-threads=1", "a::one"])
        with patch.object(gpui, "run_logged", return_value=finished(one)):
            with self.assertRaisesRegex(ValueError, "a::two"):
                gpui.run_libtest_job(job)
        with patch.object(gpui, "run_logged", return_value=finished(both, 101)):
            with self.assertRaisesRegex(ValueError, "exit 101"):
                gpui.run_libtest_job(job)

    def test_a_passing_should_panic_test_counts_as_passed(self):
        job = gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, ["calls::refused", "calls::plain"])
        stdout = (
            "running 2 tests\n"
            "test calls::refused - should panic ... ok\n"
            "test calls::plain ... ok\n\n"
            "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.01s\n"
        )
        with patch.object(gpui, "run_logged", return_value=(0, stdout)):
            self.assertEqual(
                gpui.run_libtest_job(job),
                {"app/app/calls::refused", "app/app/calls::plain"},
            )
        failed = (
            "test calls::refused - should panic ... FAILED\ntest calls::plain ... ok\n\n"
            "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.01s\n"
        )
        with patch.object(gpui, "run_logged", return_value=(101, failed)):
            with self.assertRaisesRegex(ValueError, "calls::refused"):
                gpui.run_libtest_job(job)

    def test_a_passing_chunk_counts_even_when_a_child_process_writes_into_its_result_line(self):
        job = gpui.LibtestJob(
            "app", "app", Path("a.exe"), self.scratch,
            ["sync_engine::tests::windows_sync_turn_on_refused", "tab_lifecycle::tests::switches_count"],
        )
        interleaved = (
            "running 2 tests\n"
            "test sync_engine::tests::windows_sync_turn_on_refused ... processed file: C:\\Temp\\.tmp\\Locked\n"
            "\nSuccessfully processed 1 files; Failed processing 0 files\n\n"
            "ok\n"
            "test tab_lifecycle::tests::switches_count ... ok\n\n"
            "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 7086 filtered out; finished in 0.01s\n"
        )
        with patch.object(gpui, "run_logged", return_value=(0, interleaved)):
            self.assertEqual(len(gpui.run_libtest_job(job)), 2)
        short = interleaved.replace("2 passed", "1 passed")
        with patch.object(gpui, "run_logged", return_value=(0, short)):
            with self.assertRaisesRegex(ValueError, "1 of 2 passed"):
                gpui.run_libtest_job(job)
        with patch.object(gpui, "run_logged", return_value=(0, "running 2 tests\n")):
            with self.assertRaisesRegex(ValueError, "no single libtest summary"):
                gpui.run_libtest_job(job)
        ignored = interleaved.replace(
            "test tab_lifecycle::tests::switches_count ... ok", "test tab_lifecycle::tests::switches_count ... ignored",
        ).replace("2 passed; 0 failed; 0 ignored", "1 passed; 0 failed; 1 ignored")
        with patch.object(gpui, "run_logged", return_value=(0, ignored)):
            with self.assertRaisesRegex(ValueError, "switches_count"):
                gpui.run_libtest_job(job)
        failed = interleaved.replace("\nok\n", "\nFAILED\n").replace(
            "test result: ok. 2 passed; 0 failed", "test result: FAILED. 1 passed; 1 failed",
        )
        with patch.object(gpui, "run_logged", return_value=(101, failed)):
            with self.assertRaisesRegex(ValueError, "exit 101.*windows_sync_turn_on_refused"):
                gpui.run_libtest_job(job)
        unstarted = interleaved.replace("test tab_lifecycle::tests::switches_count ... ok\n", "")
        with patch.object(gpui, "run_logged", return_value=(0, unstarted)):
            with self.assertRaisesRegex(ValueError, "switches_count"):
                gpui.run_libtest_job(job)

    def utf8_program(self, name, body, code=0):
        program = self.scratch / name
        program.write_bytes(
            b"#!/bin/sh\nprintf '" + body.encode("utf-8").replace(b"\n", b"\\n") + b"'\nexit " + str(code).encode() + b"\n"
        )
        program.chmod(0o755)
        return program

    def test_windows_libtest_output_decodes_as_utf8_whatever_the_locale(self):
        if gpui.os.name == "nt":
            self.skipTest("needs a POSIX shell")
        lister = self.utf8_program("lister", "caf\u00e9::\u2019quoted\u2019: test\n\n1 test, 0 benchmarks\n")
        panics = self.utf8_program(
            "panics",
            "test caf\u00e9::one ... FAILED\nthread panicked: \u201cexpected \u2713 got \u2717\u201d\n",
            code=101,
        )
        job = gpui.LibtestJob("ui", "ui", panics, self.scratch, ["caf\u00e9::one"])
        with patch.dict(os.environ, PYTHONIOENCODING="latin-1", LC_ALL="C"), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(gpui.list_libtests(lister, self.scratch), ["caf\u00e9::\u2019quoted\u2019"])
            with self.assertRaises(ValueError) as caught:
                gpui.run_libtest_job(job)
        message = str(caught.exception)
        self.assertIn("exit 101", message)
        self.assertIn("\u201cexpected \u2713 got \u2717\u201d", message)

    def test_chunk_and_harness_timeouts_are_independent_and_below_job_limits(self):
        for chunk, harness, expected in [("", "", (180, 600)), ("7", "29", (7, 29))]:
            with patch.dict(os.environ, GPUI_TESTS_CHUNK_TIMEOUT=chunk, GPUI_TESTS_HARNESS_TIMEOUT=harness):
                module = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(module)
                self.assertEqual((module.LIBTEST_CHUNK_TIMEOUT, module.HARNESS_TIMEOUT), expected)
        for value in ("0", "-1", "1800", "invalid"):
            with patch.dict(os.environ, GPUI_TESTS_CHUNK_TIMEOUT=value), self.assertRaisesRegex(SystemExit, "CHUNK_TIMEOUT"):
                spec.loader.exec_module(importlib.util.module_from_spec(spec))

    @unittest.skipIf(os.name == "nt", "needs a POSIX process group")
    def test_chunk_timeout_kills_a_child_holding_the_log_and_prints_every_test(self):
        reader, writer = os.pipe()
        self.addCleanup(os.close, reader)
        program = self.scratch / "stuck-libtest"
        program.write_text(
            "#!/usr/bin/env python3\nimport os, time\n"
            "if os.fork() == 0:\n"
            "    print('test io::read ... waiting for pipe', flush=True)\n"
            f"    os.write({writer}, b'!')\n"
            "time.sleep(30)\n"
        )
        program.chmod(0o755)
        names = ["io::open", "io::read", "io::write", "io::close"]
        job = gpui.LibtestJob("app", "app", program, self.scratch, names)
        popen = subprocess.Popen

        def launch(*args, **kwargs):
            if args[0][0] == "ps":
                return popen(*args, **kwargs)
            process = popen(*args, pass_fds=(writer,), **kwargs)
            os.close(writer)
            self.assertTrue(select.select([reader], [], [], 5)[0])
            self.assertEqual(os.read(reader, 1), b"!")
            return process

        with patch.object(gpui, "LIBTEST_CHUNK_TIMEOUT", 0), patch.object(subprocess, "Popen", side_effect=launch), \
                contextlib.redirect_stdout(io.StringIO()) as progress, self.assertRaises(ValueError) as caught:
            gpui.run_libtest_jobs([job], workers=2, race_limit=1)
        self.assertTrue(select.select([reader], [], [], 5)[0])
        self.assertEqual(os.read(reader, 1), b"")
        output = progress.getvalue()
        for detail in ["TIMEOUT", "app/app", program.name, *names, "waiting for pipe"]:
            self.assertIn(detail, output)
        self.assertLess(output.index("waiting for pipe"), output.index("FAILED"))
        self.assertIn("timed out", str(caught.exception))

    def test_a_harness_that_prints_a_hint_and_tests_nothing_fails_on_ci(self):
        hints = (
            "shots rendered nothing: set ARDIA_GOLDENS=check",
            "attached_linux: skipped, DISPLAY is not set",
            "skipping: no display",
        )
        worked = ("golden sidebar-dark-1x-wide-glass: same", "attached_linux: opacity checks skipped, this X server has no alpha visual")
        for ci, line, fails in [
            *(("true", hint, True) for hint in hints),
            *(("", hint, False) for hint in hints),
            *(("true", line, False) for line in worked),
        ]:
            with self.subTest(ci=ci, line=line), patch.dict(os.environ, {"CI": ci}), \
                    patch.object(gpui, "run_logged", return_value=(0, f"starting\n{line}\n")):
                run = lambda: gpui.run_harness_binary(self.scratch / "shots", self.scratch, capture_output=True)
                if fails:
                    with self.assertRaisesRegex(ValueError, "passed without testing anything"):
                        run()
                else:
                    self.assertIn(line, run())

    def test_a_known_failure_names_its_open_issue_in_one_line(self):
        url = "https://github.com/ardia-browser/ardia/issues"
        name = "launch_open::tests::forwarded_window_waits_for_the_hook_before_replying"
        stopped = "a stopped Back leaves the history on the page still there"
        with patch.dict(os.environ, {"CI": "true"}):
            for output, issue in (
                (f"test {name} ... FAILED\n", 16030),
                (f"test {name} ... a log line\nFAILED\n\n---- {name} stdout ----\n", 16030),
                (f"FAIL {stopped}\n", 16146),
            ):
                with self.subTest(output=output):
                    (notice,) = gpui.known_issue_notices(output)
                    self.assertTrue(notice.startswith(f"::notice::KNOWN ISSUE #{issue}: "), notice)
                    self.assertTrue(notice.endswith(f"{url}/{issue}"), notice)
            self.assertEqual(len(gpui.known_issue_notices(hung=[name])), 1)
            for output in (f"test {name} ... ok\n", f"ok   {stopped}\n", "test other::tests::new_bug ... FAILED\n", f"not seen passing ['{name}']"):
                self.assertEqual(gpui.known_issue_notices(output), [], output)
        with contextlib.redirect_stdout(io.StringIO()) as log:
            self.assertEqual(gpui.load_known_issues(self.scratch / "gone.json"), {})
        self.assertIn("Could not read the known issues", log.getvalue())

    def test_a_failed_run_ends_with_the_known_issue(self):
        output = "test a::forwarded_window_waits_for_the_hook_before_replying ... FAILED"
        with patch.dict(os.environ, {"CI": "true"}):
            first, second, last = gpui.failure_message(ValueError(f"app: exit 101:\n{output}")).splitlines()
        self.assertEqual((first, second), ("GPUI tests: app: exit 101:", output))
        self.assertRegex(last, r"^::notice::KNOWN ISSUE #16030: .*/issues/16030$")
        self.assertEqual(gpui.failure_message(ValueError("something new")), "GPUI tests: something new")

    def test_every_known_issue_names_a_test_or_message_that_still_exists(self):
        root = Path(__file__).resolve().parents[2]
        sources = "\n".join(
            path.read_text(encoding="utf-8") for folder in ("crates", "third_party/gpui") for path in (root / folder).rglob("*.rs")
        ) + (root / "scripts/lib/ci-status-watchers.mjs").read_text()
        for issue, known in gpui.load_known_issues().items():
            self.assertTrue(issue.isdecimal() and (known.get("tests") or known.get("output")), issue)
            self.assertLessEqual(set(known), {"tests", "output"}, issue)
            for name in known.get("tests", ()):
                self.assertIn(f"fn {name}(", sources, issue)
            for text in known.get("output", ()):
                self.assertIn(text.removeprefix("FAIL "), sources, issue)

    def test_a_virtual_screen_never_resets_between_two_connections(self):
        with patch.object(gpui, "run_logged", return_value=(0, "")) as run:
            gpui.run_harness_binary(self.scratch / "attached_linux", self.scratch, xvfb_display=99, capture_output=True)
        started = run.call_args.args[0]
        self.assertEqual(started[:4], ["xvfb-run", "-n", "99", "-s"])
        self.assertIn("-noreset", started[4].split())
        local = re.findall(r'xvfb-run .*?-s "([^"]*)"', (Path(__file__).resolve().parents[2] / "scripts/check.sh").read_text())
        self.assertEqual(len(local), 3)
        for server in local:
            self.assertIn("-noreset", server.split())

    def test_only_a_listed_harness_may_test_nothing_and_it_warns(self):
        self.assertEqual(gpui.IDLE_HARNESSES, {"framework_load": "#13277"}, "this list only shrinks")
        said = "framework_load: skipped, pass --ignored to load the real Chromium Framework"
        with patch.dict(os.environ, {"CI": "true"}), patch.object(gpui, "run_logged", return_value=(0, f"{said}\n")):
            with contextlib.redirect_stdout(io.StringIO()) as log:
                gpui.run_harness_binary(self.scratch / "framework_load-c19e7d43f71f9075", self.scratch, capture_output=True)
            self.assertIn("::warning::harness framework_load-c19e7d43f71f9075 tested nothing (#13277)", log.getvalue())
            with self.assertRaisesRegex(ValueError, "without testing anything"):
                gpui.run_harness_binary(self.scratch / "window_zoom-1", self.scratch, capture_output=True)

    def test_every_harness_linux_leaves_out_draws_nothing_there(self):
        left_out = {
            (package, target)
            for package in map(lambda manifest: manifest.parent.name, [
                *gpui.REPO.glob("crates/*/Cargo.toml"), *gpui.REPO.glob("third_party/gpui/*/Cargo.toml"),
            ])
            for target in gpui.manifest_custom_harnesses(package)
        } - set(gpui.LINUX_HARNESSES)
        self.assertEqual(left_out, {
            ("app", "macos_harnesses"), ("engine", "appkit_main_thread"), ("engine", "framework_load"),
            ("gpui_macos", "question_keeps_keyboard"), ("gpui_macos", "window_zoom"),
            ("gpui_platform", "attached_macos"), ("gpui_platform", "attached_windows"),
            ("test-features", "focused_attached_windows"), ("ui", "scale"),
        }, "add a new harness that tests something on Linux to LINUX_HARNESSES")

    def test_linux_draws_the_reference_images_only_when_asked(self):
        shots = gpui.GOLDEN_IMAGES
        self.assertNotIn(shots, gpui.linux_harnesses({"ui", "app"}, run_harnesses=True))
        self.assertEqual(gpui.linux_harnesses({"ui", "app"}, run_visual=True), [shots])
        self.assertEqual(gpui.linux_harnesses({"app"}, run_visual=True), [])

    def test_the_shots_harness_always_compares_its_reference_images(self):
        with patch.dict(os.environ, {"RUNNER_TEMP": str(self.scratch)}), \
                patch.object(gpui, "run_harness_binary", return_value="") as run:
            gpui.harness_job({("ui", "shots"): ("exe", "dir"), ("ui", "scale"): ("exe", "dir")}, ("ui", "shots"))()
            env = run.call_args.kwargs["env_extra"]
            self.assertEqual((env["ARDIA_GOLDENS"], env["ARDIA_GOLDENS_OUT"]), ("check", str(self.scratch / "ui-goldens")))
            self.assertTrue(Path(env["FONTCONFIG_FILE"]).is_file())
            gpui.harness_job({("ui", "scale"): ("exe", "dir")}, ("ui", "scale"), env_extra={"ARDIA_SCALE_PART": "owner"})()
            self.assertEqual(run.call_args.kwargs["env_extra"], {"ARDIA_SCALE_PART": "owner"})

    def test_windows_harness_timeout_kills_the_tree_and_falls_back_if_taskkill_fails(self):
        exe = self.scratch / "attached_windows.exe"
        for failure in (None, subprocess.CalledProcessError(1, "taskkill"), OSError(), subprocess.TimeoutExpired("taskkill", 10)):
            with self.subTest(failure=failure), contextlib.ExitStack() as stack:
                progress = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                stack.enter_context(patch.object(gpui.os, "name", "nt"))
                stack.enter_context(patch.object(subprocess, "CREATE_NEW_PROCESS_GROUP", 512, create=True))
                popen = stack.enter_context(patch.object(subprocess, "Popen"))
                kill = stack.enter_context(patch.object(subprocess, "run", side_effect=failure))
                process = popen.return_value
                process.pid = 123
                process.wait.side_effect = [subprocess.TimeoutExpired(str(exe), gpui.HARNESS_TIMEOUT), 1]
                process.poll.side_effect = [None, 1]
                with self.assertRaises(subprocess.TimeoutExpired):
                    gpui.run_harness_binary(exe, self.scratch, capture_output=True)
                self.assertEqual(popen.call_args.kwargs["creationflags"], 512)
                self.assertTrue(popen.call_args.kwargs["stdout"].closed)
                self.assertEqual(kill.call_args.args[0], ["taskkill", "/PID", "123", "/T", "/F"])
                self.assertTrue(kill.call_args.kwargs["check"])
                self.assertLess(kill.call_args.kwargs["timeout"], 30)
                self.assertEqual(process.kill.call_count, int(failure is not None))
                self.assertEqual(process.wait.call_args_list[0].kwargs["timeout"], gpui.HARNESS_TIMEOUT)
                self.assertEqual(process.wait.call_count, 2)
                self.assertIn(f"TIMEOUT after {gpui.HARNESS_TIMEOUT}s: harness {exe.name}", progress.getvalue())

    def test_windows_stops_every_child_with_one_taskkill_and_names_only_the_ones_left(self):
        def child(pid):
            return SimpleNamespace(pid=pid, code=None, poll=lambda: child.codes.get(pid), wait=lambda timeout: 1, kill=lambda: None)

        for left in ((), ("2",)):
            with self.subTest(left=left):
                child.codes = {}
                calls = []

                def taskkill(command, **_):
                    calls.append(command[1:-2])
                    child.codes.update({int(pid): 1 for pid in command[2:-2:2] if len(calls) > 1 or pid not in left})

                with patch.object(gpui.os, "name", "nt"), patch.object(subprocess, "run", side_effect=taskkill), \
                        patch.object(gpui, "ACTIVE_PROCESSES", [child(1), child(2), child(3)]):
                    gpui.stop_active_processes()
                self.assertEqual(calls, [["/PID", "1", "/PID", "2", "/PID", "3"], *(["/PID", pid] for pid in left)])

    def test_deadline_caps_each_timeout_and_names_what_it_stopped(self):
        now = [100.0]
        deadline = gpui.Deadline(30, clock=lambda: now[0])
        self.assertEqual(deadline.bound(180, "chunk a"), 30)
        now[0] = 120.0
        self.assertEqual(deadline.bound(5, "chunk b"), 5)
        self.assertEqual(deadline.bound(180, "chunk c"), 10)
        now[0] = 130.0
        with contextlib.redirect_stdout(io.StringIO()) as out, self.assertRaises(subprocess.TimeoutExpired):
            deadline.bound(180, "harness attached_windows")
        self.assertIn("30s test deadline passed before harness attached_windows started", out.getvalue())
        self.assertEqual(gpui.Deadline(clock=lambda: now[0]).bound(180, "anything"), 180)
        for value, expected in (("", None), ("900", 900)):
            with patch.dict(os.environ, GPUI_TESTS_DEADLINE=value):
                self.assertEqual(gpui.deadline_from_env().seconds, expected)
        for value in ("0", "7201", "soon"):
            with patch.dict(os.environ, GPUI_TESTS_DEADLINE=value), self.assertRaisesRegex(SystemExit, "GPUI_TESTS_DEADLINE"):
                gpui.deadline_from_env()

    @unittest.skipIf(os.name == "nt", "needs a POSIX shebang")
    def test_hung_libtest_child_is_named_dumped_and_stopped_at_the_test_deadline(self):
        program = self.scratch / "hung-libtest"
        program.write_text(
            "#!/usr/bin/env python3\nimport time\n"
            "print('running 2 tests', flush=True)\n"
            "print('test window::open ... ok', flush=True)\n"
            "print('test window::taskbar_flash ... ', end='', flush=True)\n"
            "time.sleep(120)\n"
        )
        program.chmod(0o755)
        job = gpui.LibtestJob("gpui_windows", "gpui_windows", program, self.scratch, ["window::open", "window::taskbar_flash"])
        outcome = {}

        def run():
            try:
                gpui.run_libtest_jobs([job], workers=1, race_limit=1)
            except ValueError as error:
                outcome["error"] = error

        with patch.object(gpui, "TEST_DEADLINE", gpui.Deadline(1)), \
                contextlib.redirect_stdout(io.StringIO()) as progress:
            started = gpui.time.monotonic()
            runner = threading.Thread(target=run, daemon=True)
            runner.start()
            runner.join(20)
            hung = runner.is_alive()
            if hung:
                gpui.stop_active_processes()
                runner.join(20)
        self.assertFalse(hung, "a hung test ran past the test deadline")
        self.assertLess(gpui.time.monotonic() - started, 15)
        output = progress.getvalue()
        self.assertIn("==> start libtest chunk gpui_windows/gpui_windows: window::open window::taskbar_flash", output)
        self.assertLess(output.index("==> start libtest chunk"), output.index("TIMEOUT"))
        self.assertIn("(the test deadline)", output)
        self.assertIn("TIMEOUT: libtest chunk gpui_windows/gpui_windows: window::open window::taskbar_flash hung in window::taskbar_flash", output)
        self.assertIn("Process tree under", output)
        self.assertIn(program.name, output)
        self.assertIn("FAILED gpui_windows/gpui_windows", output)
        self.assertIn("timed out", str(outcome["error"]))
        self.assertEqual(gpui.RUNNING, {})

    def test_runner_output_is_line_buffered_so_a_cancelled_job_keeps_every_line(self):
        stdout = unittest.mock.Mock(spec=["reconfigure"])
        with patch.object(gpui.sys, "stdout", stdout), patch.object(gpui.sys, "argv", ["test-runner.py", "verify-windows", "r.json"]), \
                patch.object(gpui.os, "chdir"), patch.object(gpui, "dispatch") as dispatch:
            gpui.main()
        stdout.reconfigure.assert_called_once_with(errors="replace", line_buffering=True)
        self.assertEqual(dispatch.call_args.args[0].command, "verify-windows")

    def test_unfinished_tests_names_the_test_that_never_reported(self):
        output = (
            "running 3 tests\ntest a::one ... ok\ntest a::two ... FAILED\n"
            "test a::three - should panic ... "
        )
        self.assertEqual(gpui.unfinished_tests(output), ["a::three"])
        self.assertEqual(gpui.unfinished_tests("running 1 test\ntest a::one ... ok\n"), [])

    def test_unfinished_tests_closes_a_test_whose_outcome_follows_its_child_output(self):
        output = (
            "running 3 tests\n"
            "test sync::locked ... processed file: C:\\Temp\\Locked\n"
            "\nSuccessfully processed 1 files; Failed processing 0 files\n\n"
            "ok\n"
            "test sync::refused ... ok\n"
            "test window::taskbar_flash ... "
        )
        self.assertEqual(gpui.unfinished_tests(output), ["window::taskbar_flash"])
        self.assertEqual(gpui.unfinished_tests(output.replace("\nok\n", "\nFAILED\n")), ["window::taskbar_flash"])
        self.assertEqual(gpui.unfinished_tests(output.rsplit("test window", 1)[0]), [])

    def test_process_tree_lines_walk_descendants_and_ignore_cycles(self):
        rows = [(1, 0, "init"), (10, 1, "python test-runner.py"), (11, 10, "app.exe --exact"),
                (12, 11, "msedgewebview2.exe"), (13, 10, "attached_windows.exe"), (20, 1, "unrelated"), (30, 30, "self")]
        self.assertEqual(
            gpui.process_tree_lines(rows, 10),
            ["10 python test-runner.py", "  11 app.exe --exact", "    12 msedgewebview2.exe", "  13 attached_windows.exe"],
        )
        self.assertEqual(gpui.process_tree_lines(rows, 99), ["99 (not listed)"])
        self.assertEqual(gpui.process_tree_lines(rows, 30), ["30 self"])

    def test_process_tree_parses_ps_and_powershell_rows_and_survives_failures(self):
        listings = {
            "posix": (" 7  1   00:05 /bin/bash\n 8  7   12:00 libtest --exact a::b\nbad row\n", "posix"),
            "nt": ("7\t1\tbash.exe C:\\bash.exe\r\n8\t7\tlibtest.exe libtest.exe --exact a::b\r\n", "nt"),
        }
        for name, (stdout, os_name) in listings.items():
            with self.subTest(name), patch.object(gpui.os, "name", os_name), \
                    patch.object(subprocess, "run", side_effect=lambda *a, **kw: kw["stdout"].write(stdout.encode())) as run:
                described = gpui.describe_process_tree(7)
                self.assertIn("a::b", described.splitlines()[-1])
                self.assertTrue(described.splitlines()[-1].startswith("  8 "))
                self.assertEqual(run.call_args.kwargs["timeout"], 10)
                self.assertNotEqual(run.call_args.kwargs["stdout"], subprocess.PIPE)
                self.assertEqual(run.call_args.args[0][0], "powershell" if os_name == "nt" else "ps")
        with patch.object(subprocess, "run", side_effect=subprocess.TimeoutExpired("ps", 30)):
            self.assertIn("Could not list the processes under 7", gpui.describe_process_tree(7))

    def test_heartbeat_names_long_running_children(self):
        self.assertEqual(
            gpui.heartbeat_lines([("harness b", 50.0), ("chunk a", 10.0), ("chunk new", 95.0)], 100.0, 30),
            ["... still running after 90s: chunk a", "... still running after 50s: harness b"],
        )
        marker = object()
        with gpui.ACTIVE_PROCESSES_LOCK:
            gpui.RUNNING[marker] = ("harness attached_windows", 0.0)
        self.addCleanup(gpui.RUNNING.pop, marker, None)
        with contextlib.redirect_stdout(io.StringIO()) as out:
            with gpui.heartbeat(interval=0.01, clock=lambda: 600.0):
                for _ in range(500):
                    if "still running" in out.getvalue():
                        break
                    threading.Event().wait(0.01)
        self.assertIn("... still running after 600s: harness attached_windows", out.getvalue())

    def test_a_heartbeat_that_fails_says_why_and_leaves_the_run_alone(self):
        failed = threading.Event()

        def fail(*_):
            failed.set()
            raise OSError("the output pipe closed")

        with patch.object(gpui, "heartbeat_lines", fail), contextlib.redirect_stderr(io.StringIO()) as err:
            with gpui.heartbeat(interval=0.01):
                self.assertTrue(failed.wait(20))
        self.assertIn("OSError: the output pipe closed", err.getvalue())

    def test_an_interrupt_while_the_heartbeat_starts_still_stops_it(self):
        stop = threading.Event()
        with patch.object(gpui.threading, "Event", return_value=stop), \
                patch.object(gpui.ThreadPoolExecutor, "submit", side_effect=KeyboardInterrupt), \
                self.assertRaises(KeyboardInterrupt):
            with gpui.heartbeat():
                self.fail("the run started after the interrupt")
        self.assertTrue(stop.is_set())

    def test_nextest_names_slow_tests_and_terminates_hung_ones(self):
        config = gpui.nextest_config(Path("/tmp/junit.xml"))
        self.assertTrue(config.startswith(
            f'[profile.ci]\nslow-timeout = {{ period = "{gpui.NEXTEST_SLOW_SECONDS}s", '
            f"terminate-after = {gpui.NEXTEST_SLOW_PERIODS} }}\n"
        ))
        self.assertLess(gpui.NEXTEST_SLOW_SECONDS * gpui.NEXTEST_SLOW_PERIODS, 900)
        for archive in (None, self.scratch / "tests.tar.zst"):
            with self.subTest(archive=archive), patch.object(gpui, "invoke") as invoke, \
                    patch.object(gpui.ET, "parse", return_value=ET_EMPTY):
                gpui.run_nextest([], {}, self.scratch, archive_file=archive)
                command = invoke.call_args.args[0]
                self.assertEqual(command[command.index("--status-level") + 1], "slow")

    def test_every_gpui_test_step_fails_with_a_log_before_its_job_times_out(self):
        github = Path(__file__).resolve().parents[2] / ".github"
        checked = set()
        for platform in ("macos", "windows"):
            workflow = (github / "workflows" / f"_os-{platform}.yml").read_text()
            for job in re.split(r"^  (?=[\w-]+:\n)", workflow.split("\njobs:\n", 1)[1], flags=re.MULTILINE):
                for step in re.split(r"^      - ", job, flags=re.MULTILINE)[1:]:
                    if not re.search(r"cargo test |test-runner\.py (?:macos|windows) |scripts/ci/desktop.sh keyboard", step):
                        continue
                    limit = int(re.search(r"^    timeout-minutes: (\d+)$", job, re.MULTILINE).group(1))
                    deadline = int(re.search(r"^        timeout-minutes: (\d+)$", step, re.MULTILINE).group(1))
                    self.assertGreater(deadline * 60, gpui.HARNESS_TIMEOUT)
                    self.assertLessEqual(deadline, limit - 5)
                    if f"test-runner.py {platform} " in step:
                        budget = int(re.search(r'^          GPUI_TESTS_DEADLINE: "?(\d+)"?$', step, re.MULTILINE).group(1))
                        self.assertLessEqual(budget, (deadline - 5) * 60)
                    checked.add((platform, step.splitlines()[0]))
        self.assertEqual(checked, {("windows", "name: Native tests"), ("macos", "name: Native tests"),
                                   ("macos", "name: Build the platform tests"),
                                   ("macos", "name: Build the AppKit keyboard tests for an unlocked Mac"),
                                   ("macos", "name: AppKit keyboard and activation regressions")})
        checks = (github / "actions/checks/action.yml").read_text()
        deadline = int(re.search(r"timeout --verbose -k 30s (\d+)m xvfb-run -a scripts/build/linux/keyring-session cargo test", checks).group(1))
        self.assertGreater(deadline * 60, gpui.HARNESS_TIMEOUT)
        def job_text(workflow, name):
            source = (github / "workflows" / f"{workflow}.yml").read_text()
            return re.split(r"^  [\w-]+:\n", source.split(f"\n  {name}:\n", 1)[1], flags=re.MULTILINE)[0]

        shards = job_text("ci", "rust-tests")
        seconds = int(re.search(r"GPUI_TESTS_DEADLINE: (\d+)", shards).group(1))
        self.assertGreater(seconds, gpui.HARNESS_TIMEOUT)
        self.assertLessEqual(seconds, (int(re.search(r"timeout-minutes: (\d+)", shards).group(1)) - 5) * 60)

    def test_deadline_counts_setup_time_since_the_job_started(self):
        now = [5000.0]
        deadline = gpui.Deadline(900, clock=lambda: now[0], elapsed=600)
        self.assertEqual(deadline.bound(180, "chunk"), 180)
        self.assertEqual(deadline.remaining(600), 300)
        now[0] += 300
        self.assertEqual(deadline.remaining(60), 0)
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(subprocess.TimeoutExpired):
            deadline.bound(180, "chunk")
        self.assertEqual(gpui.Deadline(clock=lambda: now[0]).remaining(60), 60)
        for started, remaining in (("1000", 500), ("", 900), ("2000", 900)):
            with self.subTest(started=started), patch.dict(os.environ, GPUI_TESTS_DEADLINE="900", GPUI_TESTS_JOB_STARTED=started):
                built = gpui.deadline_from_env(wall=lambda: 1400.0)
                self.assertAlmostEqual(built.end - built.clock(), remaining, delta=1)
        with patch.dict(os.environ, GPUI_TESTS_DEADLINE="900", GPUI_TESTS_JOB_STARTED="yesterday"), \
                self.assertRaisesRegex(SystemExit, "GPUI_TESTS_JOB_STARTED"):
            gpui.deadline_from_env()

    def test_log_read_stops_at_the_size_before_a_descendant_appends(self):
        with tempfile.TemporaryFile() as log:
            log.write(b"done")
            seek = log.seek

            def append_then_seek(offset):
                log.write(b"late")
                return seek(offset)

            with patch.object(log, "seek", side_effect=append_then_seek):
                self.assertEqual(gpui.read_log(log), "done")

    def test_tomllib_fallback_cannot_start_after_the_shard_deadline(self):
        with patch.object(gpui, "TEST_DEADLINE", gpui.Deadline(0)), patch.object(gpui, "tomllib", None), \
                patch.object(gpui, "TOML_CMD", ["python3"]), patch.object(subprocess, "run") as run, \
                contextlib.redirect_stdout(io.StringIO()), self.assertRaises(subprocess.TimeoutExpired):
            gpui.parse_manifest("")
        run.assert_not_called()

    def test_windows_shard_contains_descendants_before_dispatch(self):
        import ctypes

        kernel = unittest.mock.Mock()
        kernel.CreateJobObjectW.return_value = 42
        kernel.GetCurrentProcess.return_value = -1
        with patch.object(ctypes, "WinDLL", return_value=kernel, create=True):
            gpui.contain_windows_shard()
        kernel.CreateJobObjectW.assert_called_once_with(None, None)
        job, info, limits, size = kernel.SetInformationJobObject.call_args.args
        self.assertEqual((job, info, limits._obj.flags), (42, 9, 0x2000))
        self.assertEqual(size, 144)
        kernel.AssignProcessToJobObject.assert_called_once_with(42, -1)
        kernel.CloseHandle.assert_not_called()

    def test_windows_message_pump_rechecks_time_even_with_a_continuous_backlog(self):
        source = (gpui.REPO / "third_party/gpui/gpui_platform/tests/attached_windows.rs").read_text()
        pump = source.split("fn pump_until(", 1)[1].split("fn pump_for(", 1)[0]
        self.assertRegex(pump, r"(?s)for _ in 0\.\.\d+ \{\s*if !unsafe \{ PeekMessageW.*Instant::now\(\) < deadline")

    def test_watchdog_covers_stuck_joins_and_cleanup_even_when_diagnostics_block(self):
        timers = []
        with patch.object(threading, "Timer", side_effect=lambda *a: timers.append(unittest.mock.Mock(args=a)) or timers[-1]):
            gpui.arm_watchdog(gpui.Deadline())
            self.assertFalse(timers)
            gpui.arm_watchdog(gpui.Deadline(900, clock=lambda: 10, elapsed=875))
        self.assertTrue(all(timer.daemon and timer.start.called for timer in timers))
        force, dump = timers
        self.assertEqual([force.args[0], dump.args[0]], [55, 35])
        blocked = threading.Event()
        release = threading.Event()

        def stuck(pid):
            blocked.set()
            release.wait(10)
            return "tree"

        with patch.object(gpui, "describe_process_tree", side_effect=stuck), patch.object(gpui.os, "_exit") as exit_now, \
                patch.object(gpui.faulthandler, "dump_traceback"), contextlib.redirect_stderr(io.StringIO()):
            worker = threading.Thread(target=dump.args[1])
            worker.start()
            try:
                self.assertTrue(blocked.wait(5))
                force.args[1]()
                exit_now.assert_called_once_with(124)
            finally:
                release.set()
                worker.join(5)
            self.assertFalse(worker.is_alive())

    def test_watchdog_names_workers_and_kills_every_tree(self):
        children = [unittest.mock.Mock(pid=i) for i in (41, 42)]
        killed = {child: threading.Event() for child in children}
        with patch.object(gpui, "ACTIVE_PROCESSES", set(children)), patch.object(gpui, "RUNNING", {
                child: (f"chunk {child.pid}", 0) for child in children
        }), patch.object(gpui, "kill_test_tree", side_effect=lambda child: killed[child].set()), \
                patch.object(gpui, "describe_process_tree", return_value="shard tree") as tree, \
                patch.object(gpui.faulthandler, "dump_traceback"), contextlib.redirect_stderr(io.StringIO()) as out:
            gpui.deadline_diagnostics()
            self.assertTrue(all(event.wait(5) for event in killed.values()))
            tree.assert_called_once_with(os.getpid())
            for detail in ("HARD DEADLINE", "chunk 41", "chunk 42", "shard tree"):
                self.assertIn(detail, out.getvalue())

    def test_pipe_closes_the_read_end_before_waiting_and_reaps_both_sides(self):
        for hangs in (None, "tar", "zstd"):
            with self.subTest(hangs=hangs), contextlib.ExitStack() as stack:
                out = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                stack.enter_context(patch.object(gpui, "TEST_DEADLINE", gpui.Deadline(7, clock=lambda: 0)))
                stack.enter_context(patch.object(gpui, "describe_process_tree", return_value="Process tree under 41:"))
                upstream, downstream = [unittest.mock.MagicMock(pid=i, returncode=0) for i in (41, 42)]
                stack.enter_context(patch.object(subprocess, "Popen", side_effect=[upstream, downstream]))
                kill = stack.enter_context(patch.object(gpui, "kill_test_tree"))

                def wait(name, timeout):
                    self.assertEqual(timeout, 7)
                    upstream.stdout.close.assert_called_once()
                    self.assertEqual(gpui.ACTIVE_PROCESSES, {upstream, downstream})
                    if name == hangs:
                        raise subprocess.TimeoutExpired(name, timeout)
                    return 0

                upstream.wait.side_effect = lambda timeout: wait("zstd", timeout)
                downstream.wait.side_effect = lambda timeout: wait("tar", timeout)
                upstream.poll.return_value = None if hangs else 0
                downstream.poll.return_value = None if hangs == "tar" else 0
                with self.assertRaises(subprocess.TimeoutExpired) if hangs else contextlib.nullcontext():
                    gpui.pipe(["zstd", "-d"], ["tar", "-xf", "-"], cwd=self.scratch)
                self.assertFalse(gpui.ACTIVE_PROCESSES)
                self.assertFalse(gpui.RUNNING)
                self.assertEqual(kill.call_count, int(bool(hangs)) + int(hangs == "tar"))
                self.assertEqual("TIMEOUT: zstd | tar (41)" in out.getvalue(), bool(hangs))
                self.assertEqual("Process tree under 41:" in out.getvalue(), bool(hangs))

    def test_chunk_timeout_stops_the_queue_and_wakes_workers_waiting_for_race_slots(self):
        jobs = [gpui.LibtestJob("p", "t", Path("x"), self.scratch, [str(i)], race=True) for i in range(5)]
        active = threading.Barrier(2, timeout=5)
        ran = []

        def run(job):
            ran.append(job)
            active.wait()
            raise subprocess.TimeoutExpired(job.names, 180)

        with contextlib.redirect_stdout(io.StringIO()) as progress, self.assertRaises(ValueError) as caught:
            gpui.run_libtest_jobs(jobs, workers=4, race_limit=2, run_job=run)
        self.assertCountEqual(ran, jobs[:2])
        self.assertIn("cancelled 3 queued chunks", progress.getvalue())
        self.assertEqual(str(caught.exception).count("timed out"), 2)

    def test_a_chunk_returns_when_it_exits_even_if_a_child_keeps_its_output_open(self):
        if gpui.os.name == "nt":
            self.skipTest("needs a POSIX shell")
        program = self.scratch / "leaves_a_child"
        program.write_text(
            "#!/bin/sh\nsleep 30 &\nprintf 'test a::one ... ok\\n\\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.01s\\n'\nexit 0\n"
        )
        program.chmod(0o755)
        job = gpui.LibtestJob("app", "app", program, self.scratch, ["a::one"])
        started = gpui.time.monotonic()
        self.assertEqual(gpui.run_libtest_job(job), {"app/app/a::one"})
        self.assertLess(gpui.time.monotonic() - started, 10)

    def test_windows_fails_when_no_runnable_binary_lists_a_test(self):
        standard = [
            ("app", "app", ("lib",), Path("app.exe"), self.scratch),
            ("ui", "ui", ("lib",), Path("ui.exe"), self.scratch),
        ]
        with patch.object(gpui, "list_libtests", return_value=[]):
            with self.assertRaisesRegex(ValueError, "zero tests listed across 2 test binaries"):
                gpui.windows_libtest_jobs(standard, ["app", "ui"])
        with patch.object(gpui, "list_libtests", return_value=[]):
            with self.assertRaisesRegex(ValueError, "zero tests listed across 0 test binaries of shell"):
                gpui.windows_libtest_jobs(standard, ["shell"])
        with patch.object(gpui, "list_libtests", side_effect=AssertionError("nothing to list")):
            with self.assertRaisesRegex(ValueError, "zero tests listed across 0 test binaries of app"):
                gpui.windows_libtest_jobs([], ["app"])

    def test_a_test_list_that_disagrees_with_its_libtest_summary_fails(self):
        if gpui.os.name == "nt":
            self.skipTest("needs a POSIX shell")
        listed = self.utf8_program("listed", "a::one: test\nb::two: test\n\n2 tests, 0 benchmarks\n")
        self.assertEqual(gpui.list_libtests(listed, self.scratch), ["a::one", "b::two"])
        empty = self.utf8_program("empty", "0 tests, 0 benchmarks\n")
        self.assertEqual(gpui.list_libtests(empty, self.scratch), [])
        reshaped = self.utf8_program("reshaped", "test a::one\ntest b::two\n\n2 tests, 0 benchmarks\n")
        with self.assertRaisesRegex(ValueError, "could not read the test list of reshaped"):
            gpui.list_libtests(reshaped, self.scratch)
        unsummarised = self.utf8_program("unsummarised", "a::one: test\n")
        with self.assertRaisesRegex(ValueError, "summary missing"):
            gpui.list_libtests(unsummarised, self.scratch)

    def test_windows_runs_chunked_libtests_then_its_harnesses_one_at_a_time_beside_doctests(self):
        doc_started = threading.Event()

        def doctests(pkg_flags, packages):
            doc_started.set()
            self.note(("doctests",))
            return 7, 1

        jobs = [gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, ["a"])]
        expected = {"app/app/a"}
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(
                gpui, "build_all_tests", return_value=(self.executables(gpui.WINDOWS_HARNESSES), []),
            ))
            stack.enter_context(patch.object(
                gpui, "windows_libtest_jobs", return_value=(jobs, expected, {"app/app/b"}),
            ))
            stack.enter_context(patch.object(
                gpui, "run_libtest_jobs",
                side_effect=lambda jobs, **k: (self.note(("libtests", k["race_limit"])), expected)[1],
            ))
            stack.enter_context(patch.object(gpui, "run_doctests", side_effect=doctests))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=self.harness(doc_started)))
            gpui.run_windows(["app"], self.scratch / "windows.json", run_harnesses=True)
        self.assertEqual(self.events[0], ("libtests", 2))
        self.assertEqual(self.most_active, 1)
        starts = [e[1] for e in self.events if e[0] == "start"]
        self.assertEqual(starts, [target for _, target in gpui.WINDOWS_HARNESSES])
        result = json.loads((self.scratch / "windows.json").read_text())
        self.assertEqual(result["passed"], ["app/app/a"])
        self.assertEqual(result["ignored"], ["app/app/b"])
        self.assertEqual(result["doctests"], 7)
        self.assertEqual(len(result["harnesses"]), len(gpui.WINDOWS_HARNESSES))

    def windows_run_with_sweeps(self, *, harness, libtest):
        sweeps = sorted(gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS)
        names = ["window::a", "window::b", *sweeps]
        standard = [("app", "app", ("lib",), Path("a.exe"), self.scratch)]
        output = self.scratch / "windows.json"
        with patch.object(gpui, "build_all_tests", return_value=(self.executables(gpui.WINDOWS_HARNESSES), standard)), \
                patch.object(gpui, "list_libtests", side_effect=lambda *a, ignored=False, **k: [] if ignored else names), \
                patch.object(gpui, "run_libtest_job", side_effect=libtest), \
                patch.object(gpui, "run_harness_binary", side_effect=harness), \
                patch.object(gpui, "run_doctests", return_value=(0, 0)), contextlib.redirect_stdout(io.StringIO()):
            gpui.run_windows(["app"], output, run_harnesses=True)
        return sweeps, names, json.loads(output.read_text())

    def test_windows_harnesses_start_after_the_window_tests_while_the_sweeps_still_run(self):
        harness_ran = threading.Event()

        def libtest(job, *, cancelled=None):
            if gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS.keys() & set(job.names):
                self.assertEqual(len(job.names), 1)
                self.assertTrue(harness_ran.wait(20), f"no harness started beside {job.names}")
            self.note(("libtest", *job.names))
            return {job.identity(name) for name in job.names}

        def harness(exe, manifest_dir, **options):
            self.note(("harness", exe.name))
            harness_ran.set()
            return ""

        sweeps, names, report = self.windows_run_with_sweeps(harness=harness, libtest=libtest)
        self.assertEqual(self.events[:2], [("libtest", "window::a", "window::b"), ("harness", gpui.WINDOWS_HARNESSES[0][1])])
        self.assertEqual([event[1] for event in self.events if event[0] == "harness"], [target for _, target in gpui.WINDOWS_HARNESSES])
        self.assertEqual({event[1:] for event in self.events if event[0] == "libtest"}, {("window::a", "window::b"), *((name,) for name in sweeps)})
        self.assertEqual(report["passed"], sorted(f"app/app/{name}" for name in names))

    def test_the_slow_windows_plugin_file_tests_never_hold_the_harnesses_back(self):
        slow = [
            "plugins::os_fs::tests::a_reader_never_puts_two_versions_together",
            "plugins::programs::tests::concurrent_readers_always_find_the_launcher_and_both_version_pointers",
        ]
        names = [*slow, "plugins::os_fs::tests::quick"]
        standard = [("app", "app", ("lib",), Path("a.exe"), self.scratch)]
        desktop_started = threading.Event()

        def libtest(job, *, cancelled=None):
            if set(slow) & set(job.names):
                self.assertEqual(len(job.names), 1)
                self.assertTrue(desktop_started.wait(20), f"the desktop waited for {job.names}")
            return {job.identity(name) for name in job.names}

        with patch.object(gpui, "list_libtests", side_effect=lambda *a, ignored=False, **k: [] if ignored else names), \
                patch.object(gpui, "run_libtest_job", side_effect=libtest), contextlib.redirect_stdout(io.StringIO()):
            jobs, expected, _ = gpui.windows_libtest_jobs(standard, ["app"])
            passed, _ = gpui.run_windows_tests(jobs, 4, desktop_started.set)
        self.assertEqual(passed, expected)
        self.assertEqual(len(passed), len(names))

    def test_a_windows_sweep_that_fails_beside_the_harnesses_fails_the_run(self):
        broken = min(gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS)

        def libtest(job, *, cancelled=None):
            if broken in job.names:
                raise ValueError("the sweep broke")
            return {job.identity(name) for name in job.names}

        def harness(exe, manifest_dir, **options):
            raise ValueError(f"{exe.name} broke")

        with self.assertRaisesRegex(ValueError, "the sweep broke"):
            self.windows_run_with_sweeps(harness=lambda *a, **k: "", libtest=libtest)
        with self.assertRaisesRegex(ValueError, "attached_windows broke(.|\n)*the sweep broke"):
            self.windows_run_with_sweeps(harness=harness, libtest=libtest)

    def test_an_interrupt_on_the_desktop_stops_the_running_sweep_and_starts_no_queued_one(self):
        started, stopped = threading.Event(), threading.Event()
        jobs = [
            gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, [name], weight=weight)
            for name, weight in gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS.items()
        ]

        def libtest(job, *, cancelled=None):
            started.set()
            self.note((job.names[0], stopped.wait(5)))
            return {job.identity(name) for name in job.names}

        def on_the_desktop():
            self.assertTrue(started.wait(10))
            raise KeyboardInterrupt

        with patch.object(gpui, "stop_active_processes", side_effect=stopped.set), \
                patch.object(gpui, "run_libtest_job", side_effect=libtest), \
                contextlib.redirect_stdout(io.StringIO()), self.assertRaises(KeyboardInterrupt):
            gpui.run_windows_tests(jobs, 2, on_the_desktop)
        self.assertEqual(self.events, [(next(iter(gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS)), True)])

    def stream_windows(self, build, *, libtest, harness, checks, listed=None):
        packages = ["app", "app-host", "gpui_windows"]
        exe = lambda name: self.scratch / f"{name}.exe"
        executables = {pair: (exe(pair[1]), self.scratch) for pair in gpui.WINDOWS_HARNESSES}
        executables[gpui.WINDOWS_ATTACHED] = (exe("attached_windows"), gpui.package_dir("gpui_platform"))
        standard = [(pkg, target, ("lib",), exe(target), self.scratch)
                    for pkg, target in (("app", "app"), ("gpui_windows", "gpui_windows"))]
        for path in [path for path, _ in executables.values()] + [entry[3] for entry in standard]:
            path.write_bytes(b"x")
        names = {"app.exe": [*gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS, "window::a"], "gpui_windows.exe": ["native::b"]}

        def compile_tests(built_packages, harnesses, *, on_executable, cancelled, **_):
            self.assertEqual((built_packages, harnesses), (packages, list(gpui.WINDOWS_HARNESSES)))
            on_executable(gpui.WINDOWS_FOCUSED_ATTACHED, (exe("attached_windows"), self.scratch), ("test",))
            on_executable(("theme", "theme"), (exe("other_crate"), self.scratch), ("lib",))
            on_executable(("app", "macos_harnesses"), (exe("other_harness"), self.scratch), ("test",))
            for pkg, target, kinds, path, folder in standard * 2:
                on_executable((pkg, target), (path, folder), kinds)
            for pair in gpui.WINDOWS_HARNESSES[1:] * 2:
                on_executable(pair, executables[pair], ("test",))
            build(cancelled)
            return executables, standard, []

        def listing(path, _folder, *, ignored=False, **_):
            if listed is not None:
                listed(path)
            return [] if ignored else names[path.name]

        output = self.scratch / "in-place.json"
        output.unlink(missing_ok=True)
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            for name, options in {
                "windows_selectors": {"return_value": dict.fromkeys(packages)},
                "package_has_doctests": {"return_value": False},
                "build_focused_windows_tests": {"side_effect": compile_tests},
                "list_libtests": {"side_effect": listing},
                "run_libtest_job": {"side_effect": libtest},
                "run_harness_binary": {"side_effect": harness},
                "run_gpui_windows_checks": {"side_effect": checks},
                "prune_stale_artifacts": {"side_effect": lambda *a, **k: self.note("prune artifacts")},
                "prune_compiler_outputs": {"side_effect": lambda *a, **k: self.note("prune outputs")},
            }.items():
                stack.enter_context(patch.object(gpui, name, **options))
            gpui.run_windows_in_place(packages, output, gpui_windows_checks=True, prune_stale=True)
            gpui.verify_shards("windows", [output])
        return names, json.loads(output.read_text())

    def test_windows_streams_one_desktop_harness_at_a_time_and_two_sweeps_while_cargo_builds(self):
        two_sweeps, checked, linked, built = (threading.Event() for _ in range(4))
        ran, folders = [], {}

        def libtest(job, **_):
            with self.lock:
                ran.extend(job.names)
                if len(ran) == gpui.WINDOWS_EARLY_WORKERS:
                    two_sweeps.set()
            if gpui.runs_beside_harnesses(job):
                self.assertTrue(built.wait(20))
            self.note(("libtest", *job.names))
            return {job.identity(name) for name in job.names}

        def on_the_desktop(name):
            with self.lock:
                self.active += 1
                self.most_active = max(self.most_active, self.active)
            self.assertTrue((built if name == "fake_engine.exe" else linked).wait(20))
            with self.lock:
                self.active -= 1
                self.events.append(name)

        def harness(exe, folder, **_):
            folders[exe.name] = folder
            on_the_desktop(exe.name)
            return ""

        def checks(entries, **_):
            self.assertEqual([entry[:2] for entry in entries], [("gpui_windows", "gpui_windows")])
            on_the_desktop("checks")
            checked.set()
            return ["window icon"]

        def build(cancelled):
            linked.set()
            self.assertTrue(two_sweeps.wait(20), "no sweep ran while Cargo was building")
            self.assertTrue(checked.wait(20), "no desktop harness ran while Cargo was building")
            self.assertFalse(cancelled.is_set())
            with self.lock:
                self.assertEqual(len(ran), gpui.WINDOWS_EARLY_WORKERS)
                self.assertEqual(self.events, ["attached_windows.exe", "checks"] + self.events[2:])
                self.assertTrue(set(self.events[2:]) <= {"refusal_dialog_attached.exe"})
            built.set()

        names, report = self.stream_windows(build, libtest=libtest, harness=harness, checks=checks)
        listed = [name for group in names.values() for name in group]
        self.assertCountEqual(ran, listed)
        self.assertEqual(self.most_active, 1)
        self.assertEqual(folders["attached_windows.exe"], gpui.package_dir("gpui_platform"))
        desktop = [event for event in self.events if isinstance(event, str)]
        self.assertEqual(desktop, [
            "attached_windows.exe", "checks", "refusal_dialog_attached.exe", "fake_engine.exe", "prune artifacts", "prune outputs",
        ])
        self.assertEqual(self.events[-2:], ["prune artifacts", "prune outputs"])
        for name in ("window::a", "native::b"):
            self.assertGreater(self.events.index(("libtest", name)), self.events.index("fake_engine.exe"), name)
        self.assertEqual(len(report["passed"]), len(listed))
        self.assertEqual((report["passed"], report["checks"]), (report["listed"], ["window icon"]))
        self.assertEqual(report["harnesses"], [f"{pkg}/{target}" for pkg, target in gpui.WINDOWS_HARNESSES])

    def test_windows_waits_for_an_early_sweep_that_outlasts_every_other_test(self):
        slow = max(gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS, key=gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS.get)
        started, last = threading.Event(), threading.Event()
        streams = []

        def tests(*args, **options):
            streams.append(real_tests(*args, **options))
            return streams[-1]

        def wait(future):
            if future in getattr(streams[0], "early", ()) and not future.done():
                last.set()
            return real_wait(future)

        def libtest(job, **_):
            if slow in job.names:
                started.set()
                self.assertTrue(last.wait(20))
            return {job.identity(name) for name in job.names}

        real_tests, real_wait = gpui.WindowsTests, gpui.wait_for_result
        with patch.object(gpui, "WindowsTests", side_effect=tests), patch.object(gpui, "wait_for_result", side_effect=wait), \
                patch.object(gpui, "stop_active_processes", side_effect=last.set):
            _, report = self.stream_windows(
                lambda _cancelled: self.assertTrue(started.wait(20)), libtest=libtest,
                harness=lambda *a, **k: "", checks=lambda *a, **k: [],
            )
        self.assertTrue(last.is_set())
        self.assertIn(f"app/app/{slow}", report["passed"])
        self.assertEqual(report["passed"], report["listed"])

    def test_a_streamed_windows_failure_stops_the_build_and_prunes_nothing(self):
        for failure in ("harness", "check", "list", "sweep", "chunk"):
            with self.subTest(failure=failure):
                self.events.clear()
                stopped = threading.Event()

                def fail(kind, result=None):
                    if kind == failure:
                        raise ValueError(f"{kind} broke")
                    return result

                def build(cancelled):
                    if failure != "chunk":
                        self.assertTrue(stopped.wait(20), "the failure never stopped Cargo")
                        self.assertTrue(cancelled.is_set())
                        raise ValueError("cargo killed")

                def libtest(job, **_):
                    kind = "sweep" if gpui.runs_beside_harnesses(job) else "chunk"
                    return fail(kind, {job.identity(name) for name in job.names})

                with patch.object(gpui, "stop_active_processes", side_effect=stopped.set), \
                        self.assertRaisesRegex(ValueError, f"^{failure} broke$"):
                    self.stream_windows(
                        build, libtest=libtest, harness=lambda *a, **k: fail("harness", ""),
                        checks=lambda *a, **k: fail("check", []), listed=lambda _path: fail("list"),
                    )
                self.assertTrue(stopped.is_set())
                self.assertEqual(self.events, [])
                self.assertFalse((self.scratch / "in-place.json").exists())

    def test_every_windows_sweep_beside_the_harnesses_is_a_test_in_the_sources(self):
        for name in gpui.WINDOWS_BESIDE_HARNESSES_WEIGHTS:
            found = subprocess.run(
                ["git", "grep", "-lE", rf"fn {name.rsplit('::', 1)[1]}\(", "--", "crates", "third_party/gpui"],
                cwd=gpui.REPO, capture_output=True, text=True, check=False,
            )
            self.assertEqual(len(found.stdout.split()), 1, name)

    def test_focused_windows_inventory_keeps_native_modules_and_functions_only(self):
        with tempfile.TemporaryDirectory() as directory:
            src = Path(directory) / "crates" / "demo" / "src"
            src.mkdir(parents=True)
            (src / "lib.rs").write_text(
                '#[cfg(windows)]\nmod win { #[test] fn inside() {} }\n'
                '#[cfg(target_os = "windows")]\n#[test] fn specific() {}\n'
                '#[test] fn portable() {}\n'
            )
            selectors = gpui.discover_selectors("demo", root=Path(directory), platform="windows")
        listings = {Path("demo.exe"): ["win::inside", "specific", "portable"], Path("gpui_windows.exe"): ["native"]}
        with patch.object(gpui, "discover_selectors", return_value=selectors), patch.object(
            gpui, "list_libtests", side_effect=lambda exe, _m, *, ignored=False, **_kw: [] if ignored else listings[exe],
        ):
            binaries = [(name, name, ("lib",), Path(f"{name}.exe"), self.scratch) for name in ("demo", "gpui_windows")]
            _, expected, _ = gpui.windows_libtest_jobs(binaries, ["demo", "gpui_windows"], focused=True)
        self.assertEqual(expected, {"demo/demo/win::inside", "demo/demo/specific", "gpui_windows/gpui_windows/native"})

    def test_windows_focused_scope_builds_and_runs_only_the_gpui_windowing_harness(self):
        jobs = [gpui.LibtestJob("gpui_windows", "gpui_windows", Path("w.exe"), self.scratch, ["w"])]
        expected = {"gpui_windows/gpui_windows/w"}
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            built = stack.enter_context(patch.object(
                gpui, "build_focused_windows_tests", return_value=(self.executables([("gpui_platform", "attached_windows")]), [], []),
            ))
            stack.enter_context(patch.object(gpui, "windows_libtest_jobs", return_value=(jobs, expected, set())))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", return_value=expected))
            docs = stack.enter_context(patch.object(gpui, "run_doctests", return_value=(0, 0)))
            ran = stack.enter_context(patch.object(gpui, "run_harness_binary", return_value=""))
            gpui.run_windows(["gpui_windows"], self.scratch / "windows.json", run_harnesses="focused")
        docs.assert_not_called()
        self.assertEqual(built.call_args.args[1], [("gpui_platform", "attached_windows")])
        self.assertEqual(built.call_args.args[0], ["gpui_windows"])
        self.assertEqual([call.args[0] for call in ran.call_args_list], [Path("attached_windows")])
        result = json.loads((self.scratch / "windows.json").read_text())
        self.assertEqual(result["harnesses"], ["gpui_platform/attached_windows"])
        self.assertEqual(result["passed"], ["gpui_windows/gpui_windows/w"])

    def test_focused_windows_runs_and_verifies_a_harness_without_libtests(self):
        report = self.scratch / "harness.json"
        workspace = {
            "portable": {"manifest_path": "portable/Cargo.toml", "targets": [{"name": "portable", "kind": ["lib"]}]},
            "gpui_platform": {"manifest_path": "gpui_platform/Cargo.toml", "targets": [{"name": "attached_windows", "kind": ["test"]}]},
        }
        with patch.object(gpui, "workspace_packages", return_value=workspace), \
                patch.object(gpui, "build_all_tests", return_value=(self.executables(gpui.WINDOWS_PLATFORM_HARNESSES), [])) as built, \
                patch.object(gpui, "run_harness_binary", return_value="") as ran, \
                patch.object(gpui, "run_doctests") as docs, contextlib.redirect_stdout(io.StringIO()):
            gpui.run_windows(["portable"], report, run_harnesses="focused")
            gpui.verify_shards("windows", [report])
        built.assert_called_once()
        self.assertEqual(built.call_args.args[0], ["-p", "gpui_platform"])
        self.assertEqual(built.call_args.kwargs["target_flags"], ["--test", "attached_windows"])
        ran.assert_called_once()
        docs.assert_not_called()
        self.assertEqual(json.loads(report.read_text())["listed"], [])
        with self.assertRaisesRegex(ValueError, "zero tests listed"):
            gpui.windows_libtest_jobs([], ["gpui_windows"], focused=True)

    def run_windows_once(self, jobs):
        every_test = {job.identity(name) for job in jobs for name in job.names}

        def libtests(dealt, **options):
            return {job.identity(name) for job in dealt for name in job.names}

        def doctests(pkg_flags, packages):
            self.note(("doctests",))
            return 7, 1

        def harness(exe, manifest_dir, **options):
            self.note(("harness", exe.name))
            return ""

        build = patch.object(
            gpui, "build_all_tests", return_value=(self.executables(gpui.WINDOWS_HARNESSES), []),
        )
        output = self.scratch / "windows.json"
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            built = stack.enter_context(build)
            stack.enter_context(patch.object(
                gpui, "windows_libtest_jobs", return_value=(jobs, every_test, {"app/app/skipped"}),
            ))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", side_effect=libtests))
            stack.enter_context(patch.object(gpui, "run_doctests", side_effect=doctests))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
            gpui.run_windows(["app"], output, run_harnesses=True)
        self.assertEqual(built.call_args.args[1], list(gpui.WINDOWS_HARNESSES))
        return json.loads(output.read_text())

    def shard_report(self, index, count, passed, listed=("a", "b", "c")):
        path = self.scratch / f"shard-{index}-{count}-{len(list(self.scratch.iterdir()))}.json"
        path.write_text(json.dumps({"shard": [index, count], "listed": sorted(listed), "passed": sorted(passed)}))
        return path

    def test_verify_windows_rejects_shards_that_drop_repeat_or_disagree(self):
        cases = {
            "never ran \\['c'\\]": [self.shard_report(1, 2, ["a"]), self.shard_report(2, 2, ["b"])],
            "ran twice \\['b'\\]": [self.shard_report(1, 2, ["a", "b"]), self.shard_report(2, 2, ["b", "c"])],
            "not listed \\['d'\\]": [self.shard_report(1, 2, ["a", "b"]), self.shard_report(2, 2, ["c", "d"])],
            "2 different test inventories": [
                self.shard_report(1, 2, ["a", "b"]), self.shard_report(2, 2, ["c"], listed=("a", "b", "c", "d")),
            ],
            "not one from each of 1..2": [self.shard_report(1, 2, ["a", "b"]), self.shard_report(1, 2, ["c"])],
        }
        for message, paths in cases.items():
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                gpui.verify_shards("windows", paths)
        with self.assertRaisesRegex(ValueError, "not one from each"):
            gpui.verify_shards("windows", [self.shard_report(2, 2, ["a", "b", "c"])])
        with contextlib.redirect_stdout(io.StringIO()):
            gpui.verify_shards("windows", [self.shard_report(2, 2, ["c"]), self.shard_report(1, 2, ["a", "b"])])

    def test_windows_runs_doctests_and_harnesses_together(self):
        jobs = [gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, ["a"])]
        report = self.run_windows_once(jobs)
        self.assertEqual(report["passed"], ["app/app/a"])
        self.assertEqual(report["doctests"], 7)
        self.assertEqual(len(report["harnesses"]), len(gpui.WINDOWS_HARNESSES))

    def test_shard_argument_names_one_of_n(self):
        self.assertEqual(gpui.parse_shard("2/3"), (2, 3))
        self.assertEqual(gpui.parse_shard("1/1"), (1, 1))
        for bad in ("0/2", "3/2", "2", "a/b", "1/", "/2", "-1/2"):
            with self.assertRaises(gpui.argparse.ArgumentTypeError):
                gpui.parse_shard(bad)

    def test_slow_libtest_chunks_name_their_tests(self):
        jobs = [gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, ["slow_one", "slow_two"])]
        clock = itertools.count(0.0, 25.3)
        out = io.StringIO()
        with patch.object(gpui.time, "monotonic", side_effect=lambda: next(clock)), contextlib.redirect_stdout(out):
            gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, run_job=lambda job: set(job.names))
        self.assertIn("2 test(s) in 25.3s: slow_one slow_two", out.getvalue())
        fast = itertools.count(0.0, 1.0)
        out = io.StringIO()
        with patch.object(gpui.time, "monotonic", side_effect=lambda: next(fast)), contextlib.redirect_stdout(out):
            gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, run_job=lambda job: set(job.names))
        self.assertNotIn("slow_one", out.getvalue())

    def test_a_singleton_weight_is_never_hidden_by_a_broader_prefix_before_it(self):
        prefixes = [prefix for prefix, _ in gpui.LIBTEST_SINGLETON_WEIGHTS]
        for index, prefix in enumerate(prefixes):
            self.assertEqual([wider for wider in prefixes[:index] if prefix.startswith(wider)], [], prefix)

    def test_recalibrated_linux_singletons_prioritize_pinned_peers_and_isolate_slow_tail_tests(self):
        weights = dict(gpui.LIBTEST_SINGLETON_WEIGHTS)
        working = {prefix: weight for prefix, weight in weights.items() if not prefix.startswith(gpui.LIBTEST_WAITING_TESTS)}
        self.assertEqual(working["stateright_adapters::model::pinned_peers"], max(working.values()))
        for name in (
            "tests::peek_glass::command_t_on_a_new_tab_page_draws_one_search_box_without_nested_glass",
            "tests::peek_glass::chip_glass_and_its_shadow_cut_out_follow_the_chip_on_every_frame_of_a_sidebar_toggle",
            "tests::peek_glass::pinned_tiles_on_the_hover_sidebar_are_the_same_native_glass_as_when_docked",
            "tests::top_app_popout::background_tile_in_top_strip",
            "tests::profile_swipe_backdrop::raster_top_strip_light_colour",
            "tests::motion_check::folds_keep_drawing_when_only_their_own_frame_requests_drive_them",
            "drain_store_stuck::a_save_stuck_past_the_deadline_fails_the_drain_on_time_and_never_lands",
            "hosted_desktop::tests::a_stuck_write_ends_a_linux_or_windows_quit_at_the_drain_deadline",
            "logging::tests::stalled_stderr_drops_records_instead_of_blocking_the_logger",
            "store::migrate::tests::every_recorded_crash_under_a_weak_data_dir_flush_and_real_fs_cut_converges",
            "gpu_access::tests::without_a_bundle_the_notice_says_to_reopen_and_times_out",
        ):
            self.assertTrue(gpui.is_singleton_libtest(name), name)
            self.assertGreater(gpui.libtest_test_weight(name, "app"), gpui.LIBTEST_SECRET_SERVICE_WEIGHT, name)

    def test_windows_fails_when_a_listed_test_never_passes(self):
        jobs = [gpui.LibtestJob("app", "app", Path("a.exe"), self.scratch, ["a"])]
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "build_all_tests", return_value=({}, [])))
            stack.enter_context(patch.object(
                gpui, "windows_libtest_jobs", return_value=(jobs, {"app/app/a"}, set()),
            ))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", return_value=set()))
            with self.assertRaisesRegex(ValueError, "windows: missing"):
                gpui.run_windows(["app"], self.scratch / "windows.json")

    def portable_mocks(self, harnesses, doctests):
        listed = ({}, {"app/app/a"}, {"app/app/b"}, {}, [])
        return contextlib.ExitStack(), [
            patch.object(gpui, "build_all_tests", return_value=(self.executables(harnesses), [])),
            patch.object(gpui, "standard_nextest_filter", return_value="package(=app)"),
            patch.object(gpui, "list_nextest", return_value=listed),
            patch.object(gpui, "run_nextest", side_effect=lambda *a, **k: (self.note(("nextest", k)), {"app/app/a"})[1]),
            patch.object(gpui, "run_doctests", side_effect=doctests),
        ]

    def run_linux_shard(self, shard, listing):
        def nextest(*args, **options):
            self.note(("nextest", shard, options.get("partition")))
            return listing[shard][1]

        def doctests(pkg_flags, packages):
            self.note(("doctests", shard))
            return 5, 1

        output = self.scratch / f"linux-{shard[0]}.json"
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            built = stack.enter_context(patch.object(
                gpui, "build_all_tests", return_value=(self.executables(gpui.LINUX_HARNESSES), []),
            ))
            stack.enter_context(patch.object(gpui, "standard_nextest_filter", return_value="package(=app)"))
            listed = stack.enter_context(patch.object(gpui, "list_nextest", side_effect=lambda *a, **k: listing[shard][0]))
            stack.enter_context(patch.object(gpui, "run_nextest", side_effect=nextest))
            stack.enter_context(patch.object(gpui, "run_doctests", side_effect=doctests))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=self.harness()))
            gpui.run_linux(["app", "app-host", "gpui_platform"], output, run_harnesses=True, shard=shard)
        self.assertEqual(built.call_args.args[1], [pair for pair in gpui.LINUX_HARNESSES if pair != gpui.GOLDEN_IMAGES])
        self.assertEqual(listed.call_args.kwargs["partition"], f"count:{shard[0]}/{shard[1]}")
        return json.loads(output.read_text())

    def test_linux_shards_split_nextest_by_partition_and_share_one_build(self):
        names = [f"app/app/t{i}" for i in range(4)]
        skipped = "app/app/skipped"
        identities = {("app", name): name for name in [*names, skipped]}
        listing = {
            (index, 2): (({}, set(names[index - 1::2]), {skipped}, identities, []), set(names[index - 1::2]))
            for index in (1, 2)
        }
        reports = [self.run_linux_shard((index, 2), listing) for index in (1, 2)]
        self.assertEqual([e[2] for e in self.events if e[0] == "nextest"], ["count:1/2", "count:2/2"])
        self.assertEqual([report["passed"] for report in reports], [names[0::2], names[1::2]])
        self.assertTrue(all(report["listed"] == names for report in reports))
        self.assertEqual([report["ignored"] for report in reports], [[skipped], []])
        self.assertEqual([report["doctests"] for report in reports], [5, 0])
        self.assertEqual([len(report["harnesses"]) for report in reports], [0, len(gpui.LINUX_HARNESSES) - 1])
        self.assertEqual([e for e in self.events if e[0] == "doctests"], [("doctests", (1, 2))])
        self.assertEqual(sorted(e[2] for e in self.events if e[0] == "start"), [99, 100, 101])
        paths = sorted(self.scratch.glob("linux-*.json"))
        with contextlib.redirect_stdout(io.StringIO()) as out:
            gpui.verify_shards("linux", paths)
        self.assertIn("all 4 listed tests passed exactly once across 2 shards", out.getvalue())

    def test_a_linux_shard_fails_when_a_test_in_its_partition_never_passes(self):
        names = {"app/app/a", "app/app/b"}
        identities = {("app", name): name for name in names}
        listing = {(2, 2): (({}, {"app/app/b"}, set(), identities, []), set())}
        with self.assertRaisesRegex(ValueError, "linux: missing \\['app/app/b'\\]"):
            self.run_linux_shard((2, 2), listing)

    def test_linux_harnesses_do_not_pull_in_unaffected_crates(self):
        stack, mocks = self.portable_mocks(gpui.LINUX_HARNESSES, lambda flags, packages: (0, 0))
        with stack, contextlib.redirect_stdout(io.StringIO()):
            built = stack.enter_context(mocks[0])
            for mock in mocks[1:]:
                stack.enter_context(mock)
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=self.harness()))
            gpui.run_linux(["app"], self.scratch / "linux.json", run_harnesses=True)
        self.assertEqual(built.call_args.args[1], [("app", "refusal_dialog_attached")])

    def test_linux_runs_nextest_and_each_harness_on_its_own_display(self):
        stack, mocks = self.portable_mocks(gpui.LINUX_HARNESSES, lambda pkg_flags, packages: (0, 0))
        with stack, contextlib.redirect_stdout(io.StringIO()):
            for mock in mocks:
                stack.enter_context(mock)
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=self.harness()))
            gpui.run_linux(["app", "app-host", "gpui_platform"], self.scratch / "linux.json", run_harnesses=True)
        self.assertEqual(len([e for e in self.events if e[0] == "nextest"]), 1)
        displays = sorted(e[2] for e in self.events if e[0] == "start")
        self.assertEqual(displays, [99, 100, 101])
        result = json.loads((self.scratch / "linux.json").read_text())
        self.assertEqual(result["passed"], ["app/app/a"])

    def test_foreground_worker_joins_libtests_only_after_its_whole_lane_finishes(self):
        for fails in (False, True):
            started = threading.Event()
            finished = threading.Event()
            overlap = threading.Barrier(2, timeout=5)
            jobs = [gpui.LibtestJob("app", "lib", Path("app"), self.scratch, [n]) for n in ("a", "b")]

            def harness():
                self.assertTrue(started.wait(5))
                finished.set()
                if fails:
                    raise ValueError("harness failed")
                return ""

            def run(job):
                if job.names == ["a"]:
                    started.set()
                else:
                    self.assertTrue(finished.is_set())
                overlap.wait()
                return set(job.names)

            def beside(*lanes):
                return gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, reserved_lanes=lanes, run_job=run)

            with contextlib.redirect_stdout(io.StringIO()):
                with self.assertRaisesRegex(ValueError, "harness failed") if fails else contextlib.nullcontext():
                    self.assertEqual(gpui.run_lanes([[lambda: "", harness]], beside=beside, reserved=1), {"a", "b"})
            self.assertFalse(overlap.broken)

    def test_pixel_readers_and_the_harness_that_ends_webkit_never_share_the_gpu(self):
        ender, shots = next(iter(gpui.MACOS_ENDS_WEBKIT_HARNESSES)), next(iter(gpui.MACOS_READS_GPU_PIXELS_HARNESSES))
        toast = "platform::toast_icons::case_"
        for early in (True, False):
            gpu, seen, lock, busy = gpui.SharedGpu(), [], threading.Lock(), threading.Event()

            @contextlib.contextmanager
            def using(kind):
                with lock:
                    seen.append((kind, +1))
                busy.wait(0.01)
                yield
                with lock:
                    seen.append((kind, -1))

            def run_job(job):
                with using("reads" if job.reads_gpu else "other"):
                    return {job.identity(name) for name in job.names}

            def harness(pair, manifest, **options):
                kind = {ender: "ends", shots: "reads"}.get((pair, manifest), "other")
                with using(kind):
                    return ""

            executables = {pair: pair for pair in (ender, shots, ("app", "window_layers"))}
            queue = gpui.LibtestQueue(1, gpu=gpu)
            names = [f"{toast}{index}" for index in range(12)] + [f"menu_marks::case_{index}" for index in range(12)]
            queue.add([gpui.LibtestJob("app", "integration", Path("app"), gpui.REPO, [name]) for name in names])
            with patch.object(gpui, "run_harness_binary", side_effect=harness):
                jobs = {pair: gpui.harness_job(executables, pair, gpu=gpu) for pair in executables}
                lanes = [[jobs[ender], jobs[("app", "window_layers")]], [jobs[shots]]]
                beside = lambda: gpui.run_libtest_jobs(queue, workers=4, race_limit=1, run_job=run_job)
                passed = gpui.run_lanes(lanes if early else lanes[::-1], beside=beside)
            self.assertEqual(len(passed), 24)
            running = gpui.Counter()
            for kind, change in seen:
                running[kind] += change
                self.assertFalse(running["reads"] and running["ends"], seen)
            self.assertEqual((gpu.readers, gpu.enders), (0, 0))
            self.assertEqual(gpui.Counter(kind for kind, change in seen if change > 0)["reads"], 13)

    def test_every_order_of_gpu_turns_keeps_readers_and_enders_apart_and_gives_each_turn_back(self):
        pairs = {"ends": next(iter(gpui.MACOS_ENDS_WEBKIT_HARNESSES)), "shots": next(iter(gpui.MACOS_READS_GPU_PIXELS_HARNESSES))}
        outcomes = set()

        class Actor(threading.Thread):
            def __init__(self, order, kind):
                super().__init__(daemon=True)
                self.order, self.kind, self.at, self.locks = order, kind, "start", 0
                self.go, self.back = threading.Semaphore(0), threading.Semaphore(0)

            def pause(self, at):
                self.at = at
                self.back.release()
                self.go.acquire()

            def use(self):
                self.order.inside.append(self.kind)
                try:
                    self.pause("inside")
                    if self.order.fails:
                        raise ValueError("the test failed")
                finally:
                    self.order.inside.remove(self.kind)

            def act(self):
                gpu = self.order.gpu
                if self.kind in pairs:
                    with gpu.turn(pairs[self.kind], self.order.cancelled):
                        self.use()
                elif not gpu.start_reading():
                    return "refused"
                else:
                    try:
                        self.use()
                    finally:
                        gpu.stop_reading()
                return "ran"

            def run(self):
                self.go.acquire()
                try:
                    ending = self.act()
                except (gpui.TestStopped, ValueError) as error:
                    ending = type(error).__name__
                outcomes.add((self.kind, ending))
                self.at = "ended"
                self.back.release()

        class Turns:
            def __enter__(self):
                actor = threading.current_thread()
                actor.locks += 1
                actor.pause("locks")

            def __exit__(self, *error):
                return False

            def notify_all(self):
                pass

            def wait(self, timeout):
                threading.current_thread().pause("waits")

        class Order:
            def __init__(self, test, fails):
                self.test, self.fails, self.inside = test, fails, []
                self.gpu, self.cancelled = gpui.SharedGpu(), threading.Event()
                self.gpu.changed = Turns()
                self.actors = {kind: Actor(self, kind) for kind in (*pairs, "reads")}
                for actor in self.actors.values():
                    actor.start()

            def choices(self):
                running = [kind for kind, actor in self.actors.items() if actor.at != "ended"]
                return running if self.cancelled.is_set() else [*running, "cancel"]

            def step(self, choice):
                if choice == "cancel":
                    return self.cancelled.set()
                readers, enders = self.gpu.readers, self.gpu.enders
                actor = self.actors[choice]
                actor.go.release()
                self.test.assertTrue(actor.back.acquire(timeout=30), "an actor is stuck")
                self.test.assertFalse("ends" in self.inside and len(self.inside) > 1, self.inside)
                self.test.assertFalse(enders and self.gpu.readers > readers, "a reader went before a waiting harness")

            def state(self):
                actors = tuple((actor.at, actor.locks) for actor in self.actors.values())
                return actors, self.gpu.readers, self.gpu.enders, self.cancelled.is_set()

            def finish(self):
                for _ in range(20):
                    for kind in [kind for kind in self.choices() if kind != "cancel"]:
                        self.step(kind)
                self.test.assertEqual({actor.at for actor in self.actors.values()}, {"ended"})
                self.test.assertEqual((self.gpu.readers, self.gpu.enders, self.inside), (0, 0, []))

        with contextlib.redirect_stdout(io.StringIO()):
            for fails in (False, True):
                seen, orders = set(), [()]
                while orders:
                    path = orders.pop()
                    order = Order(self, fails)
                    for choice in path:
                        order.step(choice)
                    state = order.state()
                    if state not in seen:
                        seen.add(state)
                        orders += [(*path, choice) for choice in order.choices()]
                    order.finish()
        ran = {(kind, ending) for kind in ("ends", "shots", "reads") for ending in ("ran", "ValueError")}
        self.assertEqual(outcomes, ran | {("ends", "TestStopped"), ("shots", "TestStopped"), ("reads", "refused")})

    def test_a_waiting_webkit_harness_goes_next_and_stops_with_the_run(self):
        ender = next(iter(gpui.MACOS_ENDS_WEBKIT_HARNESSES))
        gpu, cancelled, stopped = gpui.SharedGpu(), threading.Event(), []
        self.addCleanup(cancelled.set)
        self.assertTrue(gpu.start_reading())

        def end():
            try:
                with gpu.turn(ender, cancelled):
                    stopped.append("ran")
            except gpui.TestStopped:
                stopped.append("stopped")

        for ending in ("stopped", "ran"):
            thread = threading.Thread(target=end, daemon=True)
            thread.start()
            with gpu.changed:
                self.assertTrue(gpu.changed.wait_for(lambda: gpu.enders, timeout=10))
            self.assertFalse(gpu.start_reading(), "a new reader would keep the harness waiting")
            cancelled.set() if ending == "stopped" else gpu.stop_reading()
            thread.join(timeout=10)
            self.assertEqual((stopped, gpu.enders), ([ending], 0))
            stopped.clear()
            cancelled.clear()
        self.assertTrue(gpu.start_reading())

    def test_a_run_never_waits_for_pixel_readers_of_another_run(self):
        ender = next(iter(gpui.MACOS_ENDS_WEBKIT_HARNESSES))
        left_over = gpui.LibtestQueue(1)
        left_over.add([gpui.LibtestJob("gpui_apple", "gpui_apple", Path("apple"), gpui.REPO, ["fast::case"])])
        self.assertTrue(left_over.take().reads_gpu)
        self.assertEqual(left_over.gpu.readers, 1)
        cancelled = threading.Event()
        limit = threading.Timer(10, cancelled.set)
        limit.start()
        self.addCleanup(limit.cancel)
        with patch.object(gpui, "run_harness_binary", return_value="ran"):
            job = gpui.harness_job({ender: (Path("app"), gpui.REPO)}, ender, cancelled=cancelled, gpu=gpui.StreamedTests().gpu)
            self.assertEqual(job(), "ran")

    def test_every_macos_queue_and_harness_shares_the_gpu_of_its_run(self):
        tree = ast.parse(Path(gpui.__file__).read_text())
        parts = [node for node in tree.body if getattr(node, "name", "") in ("MacosTests", "run_macos_tests")]
        self.assertEqual(len(parts), 2)
        shared = ("LibtestQueue", "harness_job", "harness_lanes", "run_libtest_jobs")
        calls = [
            node for part in parts for node in ast.walk(part)
            if isinstance(node, ast.Call) and getattr(node.func, "id", "") in shared
        ]
        self.assertEqual({call.func.id for call in calls}, set(shared))
        for call in calls:
            given = [ast.unparse(keyword.value) for keyword in call.keywords if keyword.arg == "gpu"]
            self.assertIn(given, (["self.gpu"], ["streaming.gpu"]), f"line {call.lineno}")

    def test_a_gpu_hang_names_the_process_macos_blames(self):
        facts = "Date/Time:  Sun Dec 27\nApplication:  \nPath:  /x/com.apple.WebKit.GPU\n"
        waited = []

        def root(budget, *command):
            if command[0] == "cat":
                return f"Event: GPU Reset\n{facts}Version: 1\n"
            return "/logs/Kernel_0.gpuRestart\n" + ("/logs/Kernel_1.gpuRestart\n" if len(waited) > 2 else "")

        with patch.object(gpui, "read_as_root", side_effect=root), patch.object(gpui.time, "sleep", side_effect=waited.append):
            told = gpui.gpu_resets(gpui.recent_gpu_resets(gpui.gpu_reset_budget()))
        self.assertEqual(len(waited), 3, "macOS writes a report a moment after the hang, and an earlier one isn't it")
        self.assertEqual(f"{told}\n", f"GPU reset Kernel_1.gpuRestart\n{facts}")

    def test_a_failure_is_kept_when_the_reports_cannot_be_read(self):
        for problem in (FileNotFoundError("sudo"), PermissionError("sudo")):
            with patch.object(gpui.subprocess, "Popen", side_effect=problem), patch.object(gpui, "GPU_RESET_WAIT", 0):
                self.assertEqual(gpui.recent_gpu_resets(gpui.gpu_reset_budget()), set())
                self.assertIn("no new GPU reset report", gpui.gpu_resets(set()))
        with patch.object(gpui.tempfile, "TemporaryFile", side_effect=OSError(24, "Too many open files")):
            self.assertEqual(gpui.read_as_root(gpui.Deadline(30), "cat", "/a"), "")

    def test_every_read_of_the_reports_shares_one_budget_that_ends_with_the_test_deadline(self):
        for left, read in ((None, 1), (100, 1), (10, 1), (5, 0), (0, 0), (-3, 0)):
            now, listed = [1000.0], [f"/logs/{index}.gpuRestart" for index in range(4)]

            def root(budget, *command):
                spent = budget.remaining(9)
                now[0] += spent
                if spent < 9:
                    return None
                return "\n".join(listed) if command[0] == "find" else "Path:  /x/WebKit.GPU\n"

            deadline = gpui.Deadline(left, clock=lambda: now[0])
            allowed = 15 if left is None else max(0, min(15, left))
            with (
                patch.object(gpui, "TEST_DEADLINE", deadline), patch.object(gpui, "read_as_root", side_effect=root),
                patch.object(gpui.time, "sleep", side_effect=lambda seconds: now.__setitem__(0, now[0] + seconds)),
            ):
                told = gpui.gpu_resets(set())
            self.assertLessEqual(now[0] - 1000, allowed + 1e-6, left)
            self.assertEqual(told.count("not read: no time left"), 4 * read, told)
            self.assertEqual("no new GPU reset report" in told, not read, told)

    def test_a_report_is_read_when_there_is_time_and_the_rest_are_named(self):
        now = [0.0]

        def root(budget, *command):
            spent = budget.remaining(1 if command[0] == "find" else 6)
            now[0] += spent
            if command[0] == "find":
                return "/a.gpuRestart\n/b.gpuRestart\n/c.gpuRestart"
            return "Path:  /x\n" if spent == 6 else None

        with (
            patch.object(gpui, "TEST_DEADLINE", gpui.Deadline(None, clock=lambda: now[0])),
            patch.object(gpui, "read_as_root", side_effect=root),
        ):
            told = gpui.gpu_resets(set())
        self.assertEqual(told, "\n".join((
            "GPU reset a.gpuRestart", "Path:  /x", "GPU reset b.gpuRestart", "Path:  /x",
            "GPU reset c.gpuRestart", "not read: no time left",
        )))

    def test_a_read_gets_only_the_time_that_is_left(self):
        now, waits = [0.0], []
        budget = gpui.Deadline(4, clock=lambda: now[0])
        child = SimpleNamespace(wait=lambda timeout: waits.append(timeout))

        def start(*command, **options):
            now[0] += 0.5
            return child

        with patch.object(gpui.subprocess, "Popen", side_effect=start):
            for spent, shown in ((0, ""), (2, ""), (1, None)):
                now[0] += spent
                self.assertEqual(gpui.read_as_root(budget, "cat", "/a"), shown)
        self.assertEqual(waits, [3.5, 1], "starting the read counts too")

    def test_a_read_that_cannot_be_killed_is_left_behind_at_the_limit(self):
        for refused in (None, PermissionError("a process of root")):
            waits = []

            def wait(timeout=None):
                waits.append(timeout)
                raise subprocess.TimeoutExpired("sudo", timeout)

            child = SimpleNamespace(wait=wait, kill=unittest.mock.Mock(side_effect=refused))
            with patch.object(gpui.subprocess, "Popen", return_value=child):
                self.assertIsNone(gpui.read_as_root(gpui.Deadline(4, clock=lambda: 0), "cat", "/a"))
            self.assertEqual(waits, [4], "it waited for the read to end")
            child.kill.assert_called_once_with()

    @unittest.skipIf(os.name == "nt", "needs a POSIX shebang")
    def test_a_real_read_shows_what_the_command_printed(self):
        with tempfile.TemporaryDirectory() as folder:
            sudo = Path(folder, "sudo")
            sudo.write_text(f"#!{sys.executable}\nimport sys\nprint(*sys.argv[1:])\n")
            sudo.chmod(0o755)
            with patch.dict(os.environ, {"PATH": folder}):
                self.assertEqual(gpui.read_as_root(gpui.Deadline(30), "cat", "/a"), "-n cat /a\n")

    def test_a_report_that_was_read_without_facts_is_never_called_unread(self):
        for left_after in (5, 0):
            now = [0.0]

            def root(budget, *command):
                if command[0] == "find":
                    return "/a.gpuRestart"
                now[0] = 15 - left_after
                return "Version: 1\n"

            deadline = gpui.Deadline(None, clock=lambda: now[0])
            with patch.object(gpui, "TEST_DEADLINE", deadline), patch.object(gpui, "read_as_root", side_effect=root):
                self.assertEqual(gpui.gpu_resets(set()), "GPU reset a.gpuRestart\nunreadable")

    def test_waiting_for_a_report_never_sleeps_past_the_limit(self):
        for left in (0.05, 0.2, 0.5, 5, 100):
            now, slept = [1000.0], []

            def sleep(seconds):
                slept.append(seconds)
                now[0] += seconds

            deadline = gpui.Deadline(left, clock=lambda: now[0])
            with (
                patch.object(gpui, "TEST_DEADLINE", deadline), patch.object(gpui, "read_as_root", return_value=""),
                patch.object(gpui.time, "sleep", side_effect=sleep),
            ):
                gpui.gpu_resets(set())
            self.assertAlmostEqual(sum(slept), min(left, gpui.GPU_RESET_WAIT))
            self.assertLessEqual(max(slept), gpui.SIGNAL_CHECK_SECONDS)

    def test_only_a_failed_mac_run_with_a_gpu_hang_reads_the_reports(self):
        options = {"cwd": gpui.REPO, "env": os.environ.copy(), "timeout": 30, "label": "hang"}
        for platform, ci, text, code in itertools.product(("darwin", "linux"), ("true", ""), (gpui.GPU_HANG, "fine"), (0, 1)):
            command = [sys.executable, "-c", f"print('{text}'); raise SystemExit({code})"]
            with (
                patch.object(gpui, "gpu_resets", side_effect=lambda earlier: f"blamed after {sorted(earlier)}"),
                patch.object(gpui, "recent_gpu_resets", return_value={"old"}) as looked,
                patch.dict(os.environ, {"CI": ci}), patch.object(gpui.sys, "platform", platform),
            ):
                _, output = gpui.run_logged(command, **options)
            self.assertEqual(looked.called, (platform, ci) == ("darwin", "true"))
            self.assertIn(text, output)
            self.assertEqual("blamed after" in output, looked.called and (text, code) == (gpui.GPU_HANG, 1))

    def program_with_symbols(self, symbols):
        names, table = bytearray(4), bytearray()
        for name, address in symbols:
            encoded = name.encode()
            if len(encoded) > 8:
                encoded, long = bytes(4) + len(names).to_bytes(4, "little"), encoded
                names += long + b"\0"
            table += encoded.ljust(8, b"\0") + address.to_bytes(4, "little") + (1).to_bytes(2, "little") + bytes([0, 0, 2, 1]) + b"\xff" * 18
        header = b"PE\0\0" + bytes(2) + (1).to_bytes(2, "little") + bytes(4) + (152).to_bytes(4, "little")
        header += (2 * len(symbols)).to_bytes(4, "little") + bytes(4)
        section = b".text".ljust(12, b"\0") + (0x1000).to_bytes(4, "little") + bytes(24)
        image = (bytes(0x3C) + (0x40).to_bytes(4, "little") + header).ljust(88, b"\0") + section
        exe = self.scratch / "a-program.exe"
        exe.write_bytes(image.ljust(152, b"\0") + bytes(table) + bytes(names))
        return exe

    CRASH_SAID = "\n".join([
        "CommandLine: a-program.exe planted-secret",
        "Subcode: 0x7 FAST_FAIL_FATAL_APP_EXIT",
        "ExceptionAddress: 00007ff700001105 (a_program+0x0000000000001105)",
        "ExceptionCode: c0000409 (Security check failure or stack buffer overrun)",
        "   Parameter[0]: 0000000000000007",
        "Subcode: 0x7 FAST_FAIL_FATAL_APP_EXIT",
        "rip=00007ff700001105 rsp=000000f18dfff5e0",
        "00 000000f1`8dfff5e0 00007ff7`00001200     a_program+0x1105",
        "01 000000f1`8dfff610 00007ffd`e2bedd37     a_program+0x1200",
        "02 000000f1`8dfff680 00000000`00000000     kernel32!BaseThreadInitThunk+0x17",
        "other threads",
        "rip=00007ffdf0dc0014",
        "rip=00007ff700001190",
        "   0  Id: 5d0.1b3c Suspend: 0 Teb: 000000f1`8d9c4000 Unfrozen",
        "00 000000f1`8dfff5e0 00007ff7`00001200     ntdll!NtWaitForSingleObject+0x14",
        "01 000000f1`8dfff5e0 00000000`00000000     a_program+0x1200",
        ".  1  Id: 5d0.1b3d Suspend: 0 Teb: 000000f1`8d9c6000 Unfrozen",
        "00 000000f1`8dfff5e0 00000000`00000000     a_program+0x1190",
        "00007ff7`00000000 00007ff7`00030000   a_program   (no symbols)",
    ])

    def test_a_crashed_windows_program_names_its_functions_and_leaves_no_dump(self):
        exe = self.program_with_symbols([
            ("_RNvCseNxXbEvwlY8_10probe_dump26a_named_function_that_dies", 0x100), ("_RNCNvCseNxXbEvwlY8_10probe_dump4main0B3_", 0x180), ("next", 0x200),
        ])
        dump = self.scratch / "a-program.exe.77.dmp"
        done = subprocess.CompletedProcess([], 0, self.CRASH_SAID)
        dump.write_bytes(b"planted-secret")
        with patch.object(gpui, "crash_dumps", self.scratch), patch.object(gpui.subprocess, "run", return_value=done) as run:
            shown = gpui.crash_stack(exe, 77, 0xC0000409)
        self.assertIn(str(dump), run.call_args.args[0])
        self.assertEqual(shown.strip().splitlines(), [
            "CRASHED with 0xc0000409, a-program.exe (77):",
            "ExceptionCode: c0000409 (Security check failure or stack buffer overrun)",
            "Parameter[0]: 0000000000000007",
            "Subcode: 0x7 FAST_FAIL_FATAL_APP_EXIT",
            "00 probe_dump::a_named_function_that_dies+0x5",
            "01 probe_dump::main+0x80",
            "02 kernel32!BaseThreadInitThunk+0x17",
            "other threads",
            "0  Id: 5d0.1b3c",
            "00 ntdll!NtWaitForSingleObject+0x14",
            "01 probe_dump::main+0x80",
            ".  1  Id: 5d0.1b3d",
            "00 probe_dump::main+0x10",
        ])
        self.assertFalse(dump.exists())

    def test_a_crash_that_cannot_be_read_still_reports_itself_and_deletes_its_dump(self):
        exe, dump = self.program_with_symbols([]), self.scratch / "a-program.exe.77.dmp"
        for problem in (FileNotFoundError("no cdb"), subprocess.TimeoutExpired("cdb", 60), subprocess.CalledProcessError(1, "cdb"), MemoryError()):
            dump.write_bytes(b"")
            with patch.object(gpui, "crash_dumps", self.scratch), patch.object(gpui.subprocess, "run", side_effect=problem):
                self.assertIn("its stack can't be read", gpui.crash_stack(exe, 77, 0xC0000005))
            self.assertFalse(dump.exists())
        with patch.object(gpui, "crash_dumps", self.scratch), patch.object(gpui, "CRASH_DUMP_BYTES", 1), \
                patch.object(gpui.subprocess, "run", side_effect=AssertionError("too large to open")):
            dump.write_bytes(b"22")
            self.assertIn("the dump has 2 bytes", gpui.crash_stack(exe, 77, 0xC0000005))
        self.assertFalse(dump.exists())
        long = "\n".join(f"{index % 256:02x} 0000 0000 ntdll!X" for index in range(4 * gpui.CRASH_ROWS))
        self.assertEqual(len(gpui.crash_rows(long, [], "a_program")), gpui.CRASH_ROWS)

    def test_only_a_native_crash_on_a_github_windows_runner_is_looked_at(self):
        with patch.object(gpui.subprocess, "run", side_effect=AssertionError("not a crash")):
            self.assertEqual(gpui.crash_stack("x.exe", 1, 0xC0000005), "")
            with patch.object(gpui, "crash_dumps", self.scratch):
                self.assertEqual([gpui.crash_stack("x.exe", 1, code) for code in (0, 1, 101)], ["", "", ""])
                for code in (0xC0000005, 0xC0000409, 0x80000003, 0x40000015):
                    self.assertIn("CRASHED", gpui.crash_stack("x.exe", 1, code))
        for platform, github in (("linux", "true"), ("darwin", "true"), ("win32", ""), ("win32", "false")):
            with patch.object(gpui.sys, "platform", platform), patch.dict(os.environ, {"GITHUB_ACTIONS": github}), \
                    patch.object(gpui.tempfile, "mkdtemp", side_effect=AssertionError("someone's own computer")), \
                    gpui.keep_crash_dumps():
                self.assertIsNone(gpui.crash_dumps)

    def test_every_dump_is_deleted_when_the_run_ends(self):
        registry, windows = MagicMock(), MagicMock()
        windows.windll.kernel32.GetErrorMode.return_value = 3
        registry.DeleteValue.side_effect = [FileNotFoundError("already gone"), None, None]
        with patch.dict(sys.modules, winreg=registry, ctypes=windows), patch.object(gpui.sys, "platform", "win32"), \
                patch.dict(os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_TEMP": str(self.scratch)}), \
                self.assertRaisesRegex(ValueError, "a test failed"), gpui.keep_crash_dumps():
            folder = gpui.crash_dumps
            (folder / "a-child-of-a-test.exe.5.dmp").write_bytes(b"planted-secret")
            raise ValueError("a test failed")
        windows.windll.kernel32.SetErrorMode.assert_called_once_with(1)
        self.assertEqual(
            [call.args[1] for call in registry.DeleteValue.call_args_list],
            [call.args[1] for call in registry.SetValueEx.call_args_list],
        )
        self.assertEqual((gpui.crash_dumps, folder.exists()), (None, False))

    def test_encoded_constants_are_not_part_of_a_rust_name(self):
        for name, readable in (
            ("_RINvCs1_4demo4fillKj10_KpKRe616263_KB2_Kan5_E", "demo::fill"),
            ("_RINvC4demo4fillL0_G1_NtB2_4ItemE", "demo::fill::Item"),
            ("_RINvC4demo4fillAhj10_E", "_RINvC4demo4fillAhj10_E"),
            ("ZSTD_compress", "ZSTD_compress"),
        ):
            self.assertEqual(gpui.readable_name(name), readable)

    def test_a_crash_is_part_of_the_failed_tests_output(self):
        command = [sys.executable, "-c", "print('said before')"]
        options = {"cwd": gpui.REPO, "env": os.environ.copy(), "timeout": 30, "label": "crash"}
        with patch.object(gpui, "crash_stack", return_value="\nCRASHED\n") as looked:
            _, output = gpui.run_logged(command, **options)
            with contextlib.redirect_stdout(io.StringIO()) as shown:
                gpui.run_logged(command, capture_output=False, **options)
        self.assertRegex(output, r"said before\s+CRASHED")
        self.assertIn("CRASHED", shown.getvalue())
        self.assertEqual(looked.call_args.args[0], sys.executable)

    def test_a_slow_look_at_earlier_resets_counts_against_the_test_deadline(self):
        order = []
        with (
            patch.object(gpui, "recent_gpu_resets", side_effect=lambda budget: order.append("looked") or set()),
            patch.object(gpui, "bounded", side_effect=lambda timeout, label: order.append("limit") or timeout),
            patch.dict(os.environ, {"CI": "true"}), patch.object(gpui.sys, "platform", "darwin"),
        ):
            gpui.run_logged([sys.executable, "-c", ""], cwd=gpui.REPO, env=os.environ.copy(), timeout=30, label="late")
        self.assertEqual(order, ["looked", "limit"])

    def test_a_failed_lane_still_waits_for_the_others_and_reports_every_failure(self):
        def broken():
            raise ValueError("harness one failed")

        finished = []
        with contextlib.redirect_stdout(io.StringIO()) as log:
            with self.assertRaisesRegex(ValueError, "harness one failed"):
                gpui.run_lanes(
                    [[lambda: "earlier harness passed\n", broken], [lambda: finished.append("two") or ""]],
                    beside=lambda: finished.append("doc"),
                )
        self.assertIn("earlier harness passed", log.getvalue())
        self.assertEqual(sorted(finished), ["doc", "two"])

    def test_macos_harnesses_have_distinct_objc_classes_and_relaunch_with_a_selector(self):
        directory = gpui.REPO / "crates/app/tests/macos_harnesses"
        classes = []
        for path in directory.glob("*.rs"):
            source = path.read_text()
            classes.extend(re.findall(r'#\[name = "(\w+)"\]', source))
            for relaunch in source.split("std::env::current_exe()")[1:]:
                command = re.split(r"\.(?:spawn|output|status)\(", relaunch)[0]
                self.assertRegex(command, rf'\.arg\("{path.stem}"\)|\.arg0\("ardia-content-rules"\)', path.name)
        self.assertCountEqual(classes, set(classes))

    def test_macos_app_builds_one_target_and_dispatches_each_case_in_its_own_process(self):
        directory = gpui.REPO / "crates/app/tests/macos_harnesses"
        names = sorted(path.stem for path in directory.glob("*.rs") if path.name != "main.rs")
        self.assertEqual(len(names), 11)
        self.assertEqual(list(gpui.MACOS_APP_CASES), names)
        dispatch = (directory / "cases/mod.rs").read_text()
        self.assertCountEqual(re.findall(r'Some\("(\w+)"\) => \1::run\(\)', dispatch), names)
        all_cases = dispatch.split("for name in [", 1)[1].split("]", 1)[0]
        self.assertEqual(re.findall(r'"(\w+)"', all_cases), names)
        target = ("app", "macos_harnesses")
        exe = Path(sys.executable)
        for name in names:
            (self.scratch / name).write_text(
                "import os\npart = os.environ.get('ARDIA_WEBKIT_NATIVE_PART', '')\n"
                "with open(f'{__file__}{part}.pid', 'x') as output: output.write(str(os.getpid()))"
            )
        report = self.scratch / "macos.json"
        workspace = {"app": {"manifest_path": str(directory.parents[1] / "Cargo.toml"), "targets": []}}
        with patch.object(gpui, "workspace_packages", return_value=workspace), \
                patch.object(gpui, "focused_selectors", return_value={"app": {}}), \
                patch.object(gpui, "build_all_tests", return_value=({target: (exe, self.scratch)}, [(*target, ("test",), exe, self.scratch)])) as build, \
                patch.object(gpui, "list_libtests") as listing, \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.run_macos(["app"], report)
        build.assert_called_once()
        self.assertEqual(build.call_args.args[1], [target])
        self.assertEqual(build.call_args.kwargs["target_flags"], ["--test", "macos_harnesses"])
        listing.assert_not_called()
        processes = [name for name in names if name != "webkit_native"]
        processes += [f"webkit_native{part}" for part in gpui.MACOS_WEBKIT_NATIVE_PARTS]
        self.assertCountEqual([path.stem for path in self.scratch.glob("*.pid")], processes)
        self.assertEqual(len({(self.scratch / f"{name}.pid").read_text() for name in processes}), len(processes))
        result = json.loads(report.read_text())
        for key in ("expected", "passed"):
            self.assertCountEqual(result[key], [f"app/{name}/@harness" for name in names])

    def test_macos_joins_attached_then_overlaps_serial_webkit_headless_and_libtest(self):
        targets = gpui.expected_macos_harnesses(
            ["app", "engine", "ui"], run_visual=True, run_attached=True,
        )
        executables = self.executables(targets)
        harnesses = gpui.macos_harness_commands(targets, executables)
        headless, own_lane, serial, attached = gpui.split_macos_harnesses(harnesses)
        self.assertEqual(sorted(own_lane), [("app", "webkit_native"), ("app", "webkit_tab_stores")])
        self.assertEqual(sorted(headless), [
            ("engine", "appkit_main_thread"), ("engine", "framework_load"),
            ("ui", "scale"), ("ui", "shots"),
        ])
        self.assertEqual(attached, [("gpui_platform", "attached_macos")])
        self.assertEqual(sorted(headless + own_lane + serial + attached), sorted(harnesses))
        self.assertIn(("app", "hosted_input"), serial)
        self.assertIn(("app", "native_windows"), serial)

        foreground_lanes = len(own_lane) - 1 + len(gpui.MACOS_WEBKIT_NATIVE_PARTS) + 1
        concurrent = threading.Barrier(foreground_lanes + 1, timeout=5)
        foreground = [name for _, name in serial]
        headless_started = threading.Barrier(len(headless) + 1, timeout=5)
        scale_session = gpui.os.environ.get("ARDIA_SCALE_SESSION_DIR")
        standard = [("app", "app", ("lib",), Path("app"), self.scratch)]

        def libtest(*args, **kwargs):
            self.assertFalse(kwargs.pop("cancelled").is_set())
            self.assertEqual(len(kwargs.pop("reserved_lanes")), foreground_lanes)
            self.assertTrue(callable(kwargs.pop("note")))
            self.assertIsInstance(kwargs.pop("gpu"), gpui.SharedGpu)
            self.assertEqual(kwargs, {"workers": 3, "race_limit": 1})
            headless_started.wait()
            concurrent.wait()
            self.note(("libtest",))
            return {"app/app/a"}

        def harness(exe, manifest_dir, selector=None, **options):
            name = selector or exe.name
            if name in ("webkit_native", "webkit_tab_stores", foreground[0]):
                concurrent.wait()
            if name == "webkit_native":
                self.note(("webkit part", options["env_extra"]["ARDIA_WEBKIT_NATIVE_PART"]))
            if exe.name in {name for _, name in headless}:
                part = options.get("env_extra", {}).get("ARDIA_SCALE_PART")
                if exe.name == "scale":
                    self.note(("scale part", part))
                if part in (None, "owner"):
                    headless_started.wait()
            self.note(("harness", name))
            return ""

        def start_clippy(crates):
            self.note(("clippy",))
            return "lint"

        run_lanes = gpui.run_lanes

        def check_lanes(lanes, *, beside, reserved):
            self.assertEqual(reserved, foreground_lanes)
            self.assertEqual(self.events, [("clippy",), ("ffmpeg",), ("harness", "attached_macos")])
            self.assertEqual([len(lane) for lane in lanes if len(lane) > 1], [len(serial)])
            return run_lanes(lanes, beside=beside, reserved=reserved)

        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=foreground_lanes + 3))
            stack.enter_context(patch.object(gpui, "run_lanes", side_effect=check_lanes))
            stack.enter_context(patch.object(gpui, "build_all_tests", return_value=(executables, standard)))
            stack.enter_context(patch.object(gpui, "list_libtests", side_effect=[[], ["a"]]))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", side_effect=libtest))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
            stack.enter_context(patch.object(gpui, "start_clippy", side_effect=start_clippy))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=lambda lint, cancel=False: self.note(("finished",))))
            stack.enter_context(patch.object(gpui, "wait_for_ffmpeg", side_effect=lambda: self.note(("ffmpeg",))))
            gpui.run_macos(
                ["app", "engine", "ui"], self.scratch / "macos.json",
                all_tests=True, run_visual=True, run_attached=True, macos_clippy=True,
            )
        order = [e[1] if e[0] == "harness" else e[0] for e in self.events if e[0] not in ("scale part", "webkit part")]
        self.assertEqual(order[:3], ["clippy", "ffmpeg", "attached_macos"])
        self.assertEqual([name for name in order if name in foreground], foreground)
        self.assertCountEqual(order[3:-1], [
            "libtest", *["webkit_native"] * len(gpui.MACOS_WEBKIT_NATIVE_PARTS), "webkit_tab_stores", *foreground,
            "shots", "appkit_main_thread", "framework_load",
            *(["scale"] * (1 if scale_session is not None else len(gpui.MACOS_SCALE_PARTS))),
        ])
        self.assertEqual(order[-1], "finished")
        self.assertCountEqual(
            [e[1] for e in self.events if e[0] == "webkit part"], gpui.MACOS_WEBKIT_NATIVE_PARTS)
        parts = sorted(e[1] for e in self.events if e[0] == "scale part")
        self.assertEqual(parts, [None] if scale_session is not None else sorted(gpui.MACOS_SCALE_PARTS))
        result = json.loads((self.scratch / "macos.json").read_text())
        self.assertEqual(set(result["passed"]), set(result["expected"]))

    def test_macos_lists_every_batch_before_clippy_and_finishes_before_pruning(self):
        packages = ["app", "engine"]
        binaries = [(pkg, pkg, ("lib",), Path(pkg), self.scratch) for pkg in packages]

        def listing(exe, manifest, *, ignored=False):
            if ignored:
                return []
            self.note(exe.name)
            return ["bundle_script::a"]

        def run(jobs, *, workers, race_limit, reserved_lanes, cancelled, note, gpu):
            self.assertFalse(cancelled.is_set())
            self.assertFalse(reserved_lanes)
            self.assertEqual(self.events, [*packages, "clippy"])
            self.assertEqual([job.exe for job in jobs], [Path(pkg) for pkg in packages])
            self.assertTrue(all(job.race for job in jobs))
            self.assertEqual(race_limit, 1)
            return {f"{pkg}/{pkg}/bundle_script::a" for pkg in packages}

        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[]))
            stack.enter_context(patch.object(gpui, "workspace_packages", return_value={}))
            stack.enter_context(patch.object(gpui, "focused_selectors", return_value=dict.fromkeys(packages)))
            stack.enter_context(patch.object(gpui, "focused_test_batches", return_value=[
                ([pkg], ["--lib"], []) for pkg in packages
            ]))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=[({}, [entry]) for entry in binaries]))
            stack.enter_context(patch.object(gpui, "list_libtests", side_effect=listing))
            capture = stack.enter_context(patch.object(gpui, "capture"))
            stack.enter_context(patch.object(gpui, "start_clippy", side_effect=lambda crates: self.note("clippy") or "lint"))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", side_effect=run))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=lambda lint: self.note("finished")))
            stack.enter_context(patch.object(gpui, "prune_stale_artifacts", side_effect=lambda active, **kwargs: self.note("prune")))
            stack.enter_context(patch.object(gpui, "prune_compiler_outputs"))
            gpui.run_macos(packages, self.scratch / "macos.json", macos_clippy=True, prune_stale=True)
        capture.assert_not_called()
        self.assertEqual(self.events, [*packages, "clippy", "finished", "prune"])

    def test_macos_overlaps_attached_with_one_build_and_joins_before_test_lanes(self):
        pair = ("gpui_platform", "attached_macos")
        serial = ("app", "native_windows")
        parallel = [("app", "webkit_native"), ("app", "webkit_tab_stores"), ("gpui_macos", "window_zoom")]
        pairs = [pair, serial, *parallel]
        target = ["--test", pair[1]]
        flags = gpui.package_flags(["app"], pairs)
        standard = [("app", "app", ("lib",), Path("app"), self.scratch)]
        selected = {"app/app/a"}
        for case, error in (("success", None), ("conflict", ValueError), ("libtest", ValueError),
                            ("interrupt", KeyboardInterrupt), ("attached", ValueError)):
            with self.subTest(case=case), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                together = threading.Barrier(2, timeout=5)
                overlap = threading.Barrier(len(parallel) + len(gpui.MACOS_WEBKIT_NATIVE_PARTS) + 1, timeout=5)
                finished = threading.Event()
                self.events.clear()

                def build(packages, expected, *, target_flags, **kwargs):
                    self.assertEqual(packages, flags)
                    self.assertEqual(target_flags, ["--lib", *target])
                    built = self.executables(expected)
                    kwargs["on_executable"](pair, built[pair])
                    together.wait()
                    if case == "conflict":
                        kwargs["on_executable"](pair, (Path("rebuilt"), self.scratch))
                    return built, standard

                def harness(exe, *args, **options):
                    if exe.name == pair[1]:
                        self.note("attached")
                        together.wait()
                        if case == "attached":
                            raise ValueError("attached failed")
                        finished.set()
                    else:
                        self.assertTrue(finished.is_set(), exe.name)
                        if exe.name == serial[1]:
                            self.note(exe.name)
                        overlap.wait()
                    return ""

                def libtest(args, *rest, **options):
                    self.assertTrue(finished.is_set(), "libtest")
                    self.assertEqual(options["workers"], 1)
                    self.assertEqual([job.exe for job in args], [Path("app")])
                    self.note("libtest")
                    overlap.wait()
                    if case in ("libtest", "interrupt"):
                        raise error("libtest failed")
                    return selected.copy()

                stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=2))
                stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=pairs))
                stack.enter_context(patch.object(gpui, "workspace_packages", return_value={}))
                stack.enter_context(patch.object(gpui, "focused_selectors", return_value={"app": None}))
                stack.enter_context(patch.object(gpui, "focused_test_batches", return_value=[
                    (["app", pair[0]], ["--lib", *target], pairs),
                ]))
                stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
                stack.enter_context(patch.object(gpui, "wait_for_ffmpeg", side_effect=lambda cancelled: self.note("ffmpeg")))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
                stack.enter_context(patch.object(gpui, "list_libtests", side_effect=[[], ["a"]]))
                capture = stack.enter_context(patch.object(gpui, "capture"))
                lanes = stack.enter_context(patch.object(gpui, "run_lanes", wraps=gpui.run_lanes))
                run = stack.enter_context(patch.object(gpui, "run_libtest_jobs", side_effect=libtest))
                stack.enter_context(patch.object(gpui, "start_clippy", side_effect=lambda pkgs: self.note("clippy") or "lint"))
                finish = stack.enter_context(patch.object(gpui, "finish_clippy"))
                output = self.scratch / f"warm-{case}.json"
                message = {"attached": "attached failed", "conflict": "conflicting harness"}.get(case, "libtest failed")
                with self.assertRaisesRegex(error, message) if error else contextlib.nullcontext():
                    gpui.run_macos(["app"], output, run_attached=True, macos_clippy=True)
                expected = ["ffmpeg", "attached"]
                if case in ("attached", "conflict"):
                    lanes.assert_not_called()
                    run.assert_not_called()
                    self.assertEqual(self.events, expected)
                    self.assertFalse(output.exists())
                    continue
                capture.assert_not_called()
                self.assertEqual(self.events[:-2], [*expected, "clippy"])
                self.assertCountEqual(self.events[-2:], ["libtest", serial[1]])
                if error:
                    finish.assert_called_once_with("lint", cancel=True)
                    self.assertFalse(output.exists())
                else:
                    finish.assert_called_once_with("lint")
                    self.assertCountEqual(json.loads(output.read_text())["passed"], [*selected, *(f"{pkg}/{name}/@harness" for pkg, name in pairs)])

    def test_cargo_emits_test_executables_before_exit_and_cleans_up_on_deadline(self):
        manifest = self.scratch / "Cargo.toml"
        pair = ("app", "macos_harnesses")
        artifact = dict(reason="compiler-artifact", target=dict(kind=["test"], name=pair[1]),
                        manifest_path=str(manifest), executable=str(self.scratch / "exe"))
        marker = self.scratch / "seen"
        script = (
            "import pathlib, time, sys\n"
            f"print({json.dumps(dict(artifact, profile=dict(test=False)))!r})\n"
            f"print({json.dumps(dict(artifact, profile=dict(test=True)))!r}, flush=True)\n"
            "end = time.monotonic() + 10\n"
            f"while not pathlib.Path({str(marker)!r}).exists() and time.monotonic() < end: time.sleep(0.01)\n"
            "sys.exit(int(sys.argv[1]))"
        )
        for code in (0, 2, None):
            with self.subTest(code=code), contextlib.ExitStack() as stack:
                marker.unlink(missing_ok=True)
                seen = []

                def linked(target, executable, kinds):
                    self.assertEqual(kinds, ("test",))
                    seen.append((target, executable))
                    if code is None:
                        self.assertEqual(timer.call_args.args[0], 1)
                        timer.call_args.args[1]()
                    else:
                        marker.touch()

                stack.enter_context(patch.object(gpui, "cargo_test_command", return_value=[sys.executable, "-c", script, str(code)]))
                stack.enter_context(patch.object(gpui, "COMMAND_TIMEOUT", 5))
                if code is None:
                    stack.enter_context(patch.object(gpui, "TEST_DEADLINE", gpui.Deadline(1, clock=lambda: 0)))
                    timer = stack.enter_context(patch.object(threading, "Timer"))
                    timer.return_value.is_alive.return_value = False
                log = stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                if code != 0:
                    stack.enter_context(self.assertRaises(subprocess.TimeoutExpired if code is None else subprocess.CalledProcessError))
                try:
                    gpui.build_all_tests(
                        [], [pair], manifest_names={manifest.resolve(): pair[0]}, on_executable=linked, package_bins={},
                    )
                finally:
                    self.assertEqual(seen, [(pair, (self.scratch / "exe", self.scratch.resolve()))])
                    self.assertFalse(gpui.ACTIVE_PROCESSES)
                    if code == 2:
                        self.assertIn(json.dumps(dict(artifact, profile=dict(test=True))), log.getvalue().splitlines())

    def stream_artifacts(self, records, manifests, package_bins, *, fail=False):
        events = []

        def stream(command, consume, cancelled):
            for package, name, kinds, test in records:
                events.append(("cargo", package, name))
                consume(json.dumps(dict(
                    reason="compiler-artifact", target=dict(kind=list(kinds), name=name), profile=dict(test=test),
                    manifest_path=str(manifests[package]), executable=str(self.scratch / package / name),
                )))
            if fail:
                raise subprocess.CalledProcessError(101, command)

        def linked(pair, unit, kinds):
            events.append(("run", *pair))

        names = {path.resolve(): package for package, path in manifests.items()}
        with patch.object(gpui, "stream_cargo", side_effect=stream), contextlib.redirect_stdout(io.StringIO()):
            try:
                gpui.build_all_tests([], manifest_names=names, on_executable=linked, package_bins=package_bins)
            except subprocess.CalledProcessError:
                pass
        return events

    def test_streamed_integration_tests_wait_until_cargo_uplifts_their_package_binaries(self):
        manifests = {package: self.scratch / package / "Cargo.toml" for package in ("app", "ui", "tools")}
        workspace = {
            "app": {"targets": [
                {"name": "ardia", "kind": ["bin"], "test": False},
                {"name": "app", "kind": ["lib"]},
                {"name": "integration", "kind": ["test"]},
            ]},
            "ui": {"targets": [
                {"name": "ui-preview", "kind": ["bin"], "required-features": ["preview"]},
                {"name": "integration", "kind": ["test"]},
            ]},
            "tools": {"targets": [{"name": "one", "kind": ["bin"]}, {"name": "two", "kind": ["bin"]}]},
        }
        bins = gpui.workspace_bins(workspace)
        self.assertEqual(bins, {"app": {"ardia"}, "tools": {"one", "two"}})
        issue_order = [
            ("app", "app", ("lib",), True),
            ("app", "integration", ("test",), True),
            ("ui", "integration", ("test",), True),
            ("app", "ardia", ("bin",), False),
        ]
        self.assertEqual(self.stream_artifacts(issue_order, manifests, bins), [
            ("cargo", "app", "app"), ("run", "app", "app"),
            ("cargo", "app", "integration"),
            ("cargo", "ui", "integration"), ("run", "ui", "integration"),
            ("cargo", "app", "ardia"), ("run", "app", "integration"),
        ])
        bench_order = [
            ("tools", "speed", ("bench",), True),
            ("tools", "one", ("bin",), False),
            ("tools", "cli", ("test",), True),
            ("tools", "two", ("bin",), False),
        ]
        self.assertEqual(self.stream_artifacts(bench_order, {**manifests}, bins), [
            ("cargo", "tools", "speed"), ("cargo", "tools", "one"), ("cargo", "tools", "cli"),
            ("cargo", "tools", "two"), ("run", "tools", "speed"), ("run", "tools", "cli"),
        ])
        unlinked = [("app", "integration", ("test",), True)]
        self.assertEqual(self.stream_artifacts(unlinked, manifests, bins), [
            ("cargo", "app", "integration"), ("run", "app", "integration"),
        ])
        self.assertEqual(self.stream_artifacts(unlinked, manifests, bins, fail=True), [
            ("cargo", "app", "integration"),
        ])

    def test_every_bin_an_integration_test_runs_is_one_the_stream_waits_for(self):
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--format-version", "1", "--manifest-path", str(gpui.REPO / "Cargo.toml")],
            text=True,
        ))
        workspace = {package["name"]: package for package in metadata["packages"]}
        awaited = gpui.workspace_bins(workspace)
        referenced = []
        for name, package in workspace.items():
            root = Path(package["manifest_path"]).parent
            for source in sorted(root.rglob("*.rs")):
                if "target" in source.relative_to(root).parts:
                    continue
                for bin_name in re.findall(r"CARGO_BIN_EXE_([A-Za-z0-9_-]+)", source.read_text(errors="ignore")):
                    referenced.append((name, bin_name))
                    self.assertIn(bin_name, awaited.get(name, ()), f"{source} runs {bin_name} before the stream waits for it")
        self.assertNotIn(("app", "ardia"), referenced)
        self.assertNotIn("app", awaited)

    def test_streamed_app_waits_for_attached_in_both_orders_and_reports_once(self):
        app = ("app", "macos_harnesses")
        attached = ("gpui_platform", "attached_macos")
        for order in ([app], [app, attached], [attached, app]):
            with self.subTest(order=order), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                built = self.executables(order)
                started = threading.Event()
                complete = threading.Event()
                release = threading.Event()
                calls = []
                webkit = threading.Barrier(1 + len(gpui.MACOS_WEBKIT_NATIVE_PARTS), timeout=5)
                webkit_together = threading.Event()

                def harness(exe, folder, selector=None, **options):
                    if exe.name == attached[1]:
                        self.assertTrue(release.wait(5))
                        complete.set()
                    else:
                        self.assertTrue(attached not in order or complete.is_set())
                        started.set()
                        if selector in ("webkit_native", "webkit_tab_stores"):
                            webkit.wait()
                            webkit_together.set()
                    calls.append(options.get("env_extra", {}).get("ARDIA_WEBKIT_NATIVE_PART", selector or exe.name))
                    return ""

                def build(*args, on_executable, **options):
                    for pair in order:
                        on_executable(pair, built[pair])
                        on_executable(pair, built[pair])
                    if attached in order:
                        self.assertFalse(started.is_set())
                    release.set()
                    self.assertTrue(started.wait(5))
                    self.assertTrue(webkit_together.wait(5), "every WebKit lane starts during the build")
                    return built, []

                stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=12))
                stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
                ffmpeg = stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
                output = self.scratch / "streamed.json"
                gpui.run_macos(["app"], output, all_tests=True, run_attached=attached in order)
                self.assertEqual(ffmpeg.call_count, int(attached in order))
                commands = gpui.macos_harness_commands(order, built)
                names = [name for _, name in commands if name != "webkit_native"]
                self.assertCountEqual(calls, [*names, *gpui.MACOS_WEBKIT_NATIVE_PARTS])
                ids = {f"{pkg}/{name}/@harness" for pkg, name in commands}
                self.assertEqual(json.loads(output.read_text()), gpui.report(ids, set(), ids))
                gpui.verify(output)

    def test_attached_overlaps_discovery_scale_and_audited_chunks_only(self):
        attached = ("gpui_platform", "attached_macos")
        targets = [gpui.MACOS_APP_HARNESS, *sorted(gpui.MACOS_HEADLESS_HARNESSES)]
        cases = [
            ("app", "integration", "test", "platform::private_pasteboard::read"),
            ("engine", "integration", "test", "macos::pip_document_window::probe"),
            ("gpui_macos", "gpui_macos", "lib", "metal_prewarm::tests::first_frame"),
            ("app", "app", "lib", "platform::power_up::platform::glow_pixels::draw"),
            ("ui", "ui", "lib", "native"),
            ("webkit", "webkit", "lib", "native"),
            ("hotpatch", "ardia-hotpatch", "bin", "check"),
            ("sync", "sync", "lib", "store"),
            ("import-readers", "import_readers", "lib", "read"),
            ("gpui", "gpui", "lib", "layout"),
        ]
        standard = [(p, t, (k,), Path(p), self.scratch) for p, t, k, _ in cases]
        safe = {p for p, _, _, _ in cases[-4:]}
        for first, fail in itertools.product((True, False), repeat=2):
            with self.subTest(first=first, fail=fail), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                built = self.executables([attached, *targets])
                started, release, complete = threading.Event(), threading.Event(), threading.Event()
                ran, scales, listed = [], [], []

                def harness(exe, folder, selector=None, **options):
                    if exe.name == attached[1]:
                        started.set()
                        self.assertTrue(release.wait(15))
                        if fail:
                            raise subprocess.TimeoutExpired("attached", 1)
                        complete.set()
                    elif exe.name == "scale":
                        scales.append(options["env_extra"]["ARDIA_SCALE_PART"])
                    else:
                        self.assertTrue(complete.is_set(), selector or exe.name)
                    return ""

                def listing(exe, folder, *, ignored=False, cancelled):
                    listed.append((exe.name, ignored))
                    return [] if ignored else [next(name for p, _, _, name in cases if p == exe.name)]

                def run(job, *, cancelled):
                    self.assertTrue(job.package in safe or complete.is_set(), job.package)
                    ran.append(job.package)
                    return {job.identity(name) for name in job.names}

                def build(packages, harnesses, all_tests, unify, active, stream):
                    if first:
                        stream.linked(attached, built[attached])
                    for pair in targets:
                        stream.linked(pair, built[pair])
                    for pkg, target, kinds, exe, folder in standard:
                        stream.linked((pkg, target), (exe, folder), kinds)
                    if not first:
                        stream.linked(attached, built[attached])
                    try:
                        self.assertTrue(started.wait(5))
                        for future in stream.listed.values():
                            future.result(timeout=5)
                        for future in stream.early:
                            future.result(timeout=5)
                        for _, future in stream.streamed[("ui", "scale")]:
                            future.result(timeout=5)
                        self.assertEqual(set(stream.streamed), {("ui", "scale")})
                        self.assertFalse(stream.lanes)
                        self.assertCountEqual(listed, itertools.product(packages, (True, False)))
                        self.assertCountEqual(scales, gpui.MACOS_SCALE_PARTS)
                        self.assertCountEqual(ran, safe)
                    finally:
                        release.set()
                    return built, standard, {}

                stack.enter_context(patch.dict(os.environ))
                os.environ.pop("ARDIA_SCALE_SESSION_DIR", None)
                stack.enter_context(patch.object(gpui, "build_macos_tests", side_effect=build))
                stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
                stack.enter_context(patch.object(gpui, "list_libtests", side_effect=listing))
                stack.enter_context(patch.object(gpui, "run_libtest_job", side_effect=run))
                output = self.scratch / f"overlap-{first}-{fail}.json"
                packages = [p for p, *_ in cases]
                with self.assertRaisesRegex(subprocess.TimeoutExpired, "attached") if fail else contextlib.nullcontext():
                    gpui.run_macos(packages, output, run_visual=True, run_attached=True, all_tests=True)
                self.assertEqual(output.exists(), not fail)
                self.assertCountEqual(ran, safe if fail else packages)

    def test_attached_rejects_mixed_chunks_and_incidental_integration_targets(self):
        for package, target, prefix in [
            ("app", "integration", "platform::bundle_script::"),
            ("app", "app", "platform::adversarial_tests::macos::"),
            ("app", "app", "platform::folder_watch::tests::"),
            ("app", "app", "platform::update_prewarm::tests::"),
        ]:
            job = gpui.LibtestJob(package, target, Path("app"), self.scratch, [prefix + "check"])
            kinds = ("test",) if target == "integration" else ("lib",)
            self.assertTrue(gpui.can_overlap_attached(job, kinds))
            job.names.append("platform::private_pasteboard::read")
            self.assertFalse(gpui.can_overlap_attached(job, kinds))
        job = gpui.LibtestJob("gpui", "gpui", Path("gpui"), self.scratch, ["check"])
        self.assertFalse(gpui.can_overlap_attached(job, ("test",)))

    def test_streamed_visual_and_libtests_share_one_inventory_across_build_exit(self):
        pairs = sorted(gpui.MACOS_HEADLESS_HARNESSES)
        attached = ("gpui_platform", "attached_macos")
        packages = ["ui", "gpui_macos", "app", "engine"]
        standard = [
            ("app", "integration", ("test",), Path("integration"), self.scratch),
            ("ui", "ui", ("lib",), Path("ui"), self.scratch),
        ]
        names = {"integration": ["bundle_script::first", "bundle_script::second", *[f"case_{i}" for i in range(42)]],
                 "ui": ["native", "portable"]}
        for order in ([attached, *pairs], [*pairs, attached], pairs):
            with self.subTest(order=order), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                calls, listed, ran = [], [], []
                built = self.executables(order)
                attached_done = threading.Event()
                release = threading.Event()
                two = threading.Event()
                visual = threading.Event()
                engines = {name: threading.Event() for name in gpui.MACOS_HARNESSES["engine"]}
                four = threading.Barrier(4, timeout=10)
                lock = threading.Lock()
                serial = threading.Lock()

                def harness(exe, folder, **options):
                    if exe.name == "attached_macos":
                        attached_done.set()
                    else:
                        if exe.name != "scale":
                            self.assertTrue(attached not in order or attached_done.is_set())
                        visual.set()
                        if exe.name in engines:
                            engines[exe.name].set()
                    calls.append(options.get("env_extra", {}).get("ARDIA_SCALE_PART", exe.name))
                    return ""

                def listing(exe, folder, *, ignored=False, cancelled):
                    listed.append((exe.name, ignored))
                    return ["ignored"] if ignored else [*names[exe.name], "ignored"]

                def run(job, *, cancelled):
                    self.assertTrue(attached not in order or attached_done.is_set())
                    if job.race:
                        self.assertTrue(serial.acquire(blocking=False))
                    with lock:
                        index = len(ran)
                        ran.append(job)
                        if index == 1:
                            two.set()
                    if index < 4:
                        self.assertTrue(release.wait(10))
                        four.wait()
                    if job.race:
                        serial.release()
                    return {job.identity(name) for name in job.names}

                def build(*args, on_executable, **kwargs):
                    for pair in order:
                        on_executable(pair, built[pair])
                        on_executable(pair, built[pair])
                        for pkg, target, kinds, exe, folder in standard:
                            on_executable((pkg, target), (exe, folder), kinds)
                    self.assertTrue(visual.wait(10))
                    self.assertTrue(all(event.wait(10) for event in engines.values()))
                    self.assertTrue(two.wait(10))
                    self.assertEqual(len(ran), 2)
                    release.set()
                    return built, standard

                stack.enter_context(patch.dict(os.environ))
                os.environ.pop("ARDIA_SCALE_SESSION_DIR", None)
                stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=4))
                stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=order))
                stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
                stack.enter_context(patch.object(gpui, "list_libtests", side_effect=listing))
                stack.enter_context(patch.object(gpui, "run_libtest_job", side_effect=run))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
                stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
                output = self.scratch / "visual.json"
                gpui.run_macos(packages, output, all_tests=True, run_visual=True)
                self.assertCountEqual(calls, [*(name for _, name in order if name != "scale"), *gpui.MACOS_SCALE_PARTS])
                self.assertCountEqual(listed, itertools.product(names, (True, False)))
                tests = {f"{p}/{t}/{name}" for p, t, _, exe, _ in standard for name in names[exe.name]}
                self.assertCountEqual([job.identity(n) for job in ran for n in job.names], tests)
                expected = tests | {f"{p}/{t}/@harness" for p, t in order}
                ignored = {f"{p}/{t}/ignored" for p, t, *_ in standard}
                self.assertEqual(output.read_bytes(), (json.dumps(gpui.report(expected, ignored, expected), indent=2) + "\n").encode())
                gpui.verify(output)

    def test_streaming_failure_stops_build_and_workers_without_a_report(self):
        for failure in ("list", "chunk", "visual", "build"):
            with self.subTest(failure=failure), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                started = threading.Event()
                stopped = threading.Event()
                output = self.scratch / "failed.json"
                pair = ("ui", "shots")
                error = f"{failure} failed"

                def build(*args, on_executable, cancelled, **kwargs):
                    target = pair if failure == "visual" else ("ui", "integration")
                    on_executable(target, (Path("test"), self.scratch))
                    self.assertTrue(started.wait(5))
                    if failure == "build":
                        raise ValueError(error)
                    self.assertTrue(stopped.wait(5))
                    self.assertTrue(cancelled.is_set())
                    raise ValueError("cargo killed")

                def fail(*args, cancelled, **kwargs):
                    started.set()
                    if failure == "build":
                        self.assertTrue(stopped.wait(5))
                        self.assertTrue(cancelled.is_set())
                        return set()
                    raise ValueError(error) if failure == "list" else subprocess.TimeoutExpired(error, 1)

                stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
                stack.enter_context(patch.object(gpui, "list_libtests", side_effect=fail if failure == "list" else [[], ["a"]]))
                stack.enter_context(patch.object(gpui, "run_libtest_job", side_effect=fail))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=fail))
                stack.enter_context(patch.object(gpui, "stop_active_processes", side_effect=stopped.set))
                with self.assertRaisesRegex((ValueError, subprocess.SubprocessError), error):
                    gpui.run_macos(["ui"], output, all_tests=True, run_visual=True)
                self.assertTrue(stopped.is_set())
                self.assertFalse(output.exists())

    def macos_run(self, stack, pairs, harness, chunk=None, *, executables=None):
        built = executables or self.executables(pairs)
        standard = [("ui", "integration", ("test",), Path("integration"), self.scratch)] if chunk else []

        def build(*args, on_executable, **kwargs):
            for pair in pairs:
                on_executable(pair, built[pair])
            for package, target, kinds, exe, folder in standard:
                on_executable((package, target), (exe, folder), kinds)
            return built, standard

        stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=pairs))
        stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
        stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
        stack.enter_context(patch.object(gpui, "list_libtests", side_effect=lambda *a, ignored=False, **k: [] if ignored else ["a"]))
        if harness:
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
        if chunk:
            stack.enter_context(patch.object(gpui, "run_libtest_job", side_effect=chunk))
        output = self.scratch / "macos.json"
        output.unlink(missing_ok=True)
        try:
            gpui.run_macos(["ui"], output, all_tests=True, run_visual=True)
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            self.assertFalse(output.exists())
            return str(error)
        self.assertTrue(output.exists())
        return ""

    def test_macos_reports_every_failed_test_and_only_a_timeout_stops_the_others(self):
        attached, headless = ("gpui_platform", "attached_macos"), ("ui", "shots")
        names = [attached[1], headless[1], "integration"]
        for outcomes in itertools.product(("ok", "fails", "hangs"), repeat=3):
            with self.subTest(outcomes=outcomes), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                planned, ran = dict(zip(names, outcomes)), []

                def end(name):
                    ran.append(name)
                    if planned[name] == "fails":
                        raise gpui.TestFailed(f"{name} failed")
                    if planned[name] == "hangs":
                        raise subprocess.TimeoutExpired(name, 1)

                def harness(exe, *args, **kwargs):
                    end(exe.name)
                    return ""

                def chunk(job, *, cancelled):
                    end(job.target)
                    return {job.identity(name) for name in job.names}

                stop = stack.enter_context(patch.object(gpui, "stop_active_processes"))
                error = self.macos_run(stack, [attached, headless], harness, chunk)
                failed = {name for name in names if planned[name] == "fails"}
                self.assertEqual({name for name in names if f"{name} failed" in error}, failed & set(ran))
                self.assertEqual("timed out" in error, "hangs" in outcomes)
                if "hangs" in outcomes:
                    stop.assert_called()
                else:
                    self.assertCountEqual(ran, names)
                    stop.assert_not_called()
                    self.assertEqual(bool(error), bool(failed))

    def pipe(self, name):
        path = self.scratch / name
        os.mkfifo(path)
        handle = os.open(path, os.O_RDWR)
        self.addCleanup(os.close, handle)
        return path, handle

    def script(self, name, body):
        exe = self.scratch / name
        exe.write_text(f"#!/bin/sh\n{body}\n")
        exe.chmod(0o755)
        return exe, self.scratch

    @unittest.skipIf(os.name == "nt", "runs shell scripts")
    def test_macos_lets_a_running_harness_finish_and_reports_its_own_failure(self):
        pairs = sorted(pair for pair in gpui.MACOS_HEADLESS_HARNESSES if pair != gpui.MACOS_RENDERER_FREE_SCALE)[:2]
        gate, opened = self.pipe("gate")
        executables = {
            pairs[0]: self.script(pairs[0][1], "echo first broke; exit 3"),
            pairs[1]: self.script(pairs[1][1], f"read _ < '{gate}'; echo second broke; exit 4"),
        }
        note = gpui.MacosTests.note

        def noted(tests, error):
            os.write(opened, b"\n")
            return note(tests, error)

        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui.MacosTests, "note", noted))
            error = self.macos_run(stack, pairs, None, executables=executables)
        for pair, code, said in zip(pairs, (3, 4), ("first broke", "second broke")):
            self.assertIn(f"harness {pair[1]} failed (exit {code}):\n{said}", error)
        self.assertNotIn("exit -9", error)

    def test_an_interrupt_after_a_failed_macos_test_keeps_its_whole_output(self):
        pair = ("ui", "shots")
        noted = threading.Event()
        note = gpui.MacosTests.note

        def noting(tests, error):
            result = note(tests, error)
            noted.set()
            return result

        def build(*args, on_executable, **kwargs):
            on_executable(pair, (Path(pair[1]), self.scratch))
            self.assertTrue(noted.wait(20))
            raise KeyboardInterrupt

        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()) as said:
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[pair]))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=build))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=gpui.TestFailed("shots failed\nthe assertion")))
            stack.enter_context(patch.object(gpui.MacosTests, "note", noting))
            with self.assertRaises(KeyboardInterrupt):
                gpui.run_macos(["ui"], self.scratch / "macos.json", all_tests=True, run_visual=True)
        self.assertIn("shots failed\nthe assertion", said.getvalue())

    @unittest.skipIf(os.name == "nt", "runs a shell script")
    def test_a_harness_killed_by_a_stop_is_not_listed_as_a_failure(self):
        gate, _ = self.pipe("gate")
        up, started = self.pipe("up")
        waits = self.script("waits", f"echo up > '{up}'; read _ < '{gate}'")
        cancelled = threading.Event()

        def hangs():
            self.assertTrue(select.select([started], [], [], 20)[0])
            cancelled.set()
            gpui.stop_active_processes()
            raise subprocess.TimeoutExpired("the hung test", 1)

        lane = [gpui.harness_job({("p", "waits"): waits}, ("p", "waits"), cancelled=cancelled)]
        with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(ValueError) as raised:
            gpui.run_lanes([lane, [hangs]])
        self.assertIn("the hung test", str(raised.exception))
        self.assertNotIn("waits", str(raised.exception))

    def test_cancelled_harness_stops_workers_from_taking_more_chunks(self):
        cancelled = threading.Event()
        jobs = [gpui.LibtestJob("p", "t", Path("t"), self.scratch, [name]) for name in ("a", "b")]

        def run(job):
            cancelled.set()
            return {job.identity(job.names[0])}

        with contextlib.redirect_stdout(io.StringIO()):
            actual = gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, run_job=run, cancelled=cancelled)
        self.assertEqual(actual, {"p/t/a"})

    def test_a_streamed_harness_timeout_stops_cargo_and_preserves_the_cause(self):
        pair = ("app", "macos_harnesses")
        output = self.scratch / "failed.json"
        manifest = (self.scratch / "Cargo.toml").resolve()
        artifact = dict(reason="compiler-artifact", target=dict(kind=["test"], name=pair[1]), profile=dict(test=True),
                        manifest_path=str(manifest), executable=str(self.scratch / "exe"))
        script = f"import threading; print({json.dumps(artifact)!r}, flush=True); threading.Event().wait(30)"
        with contextlib.ExitStack() as stack:
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            stack.enter_context(patch.object(gpui, "workspace_packages", return_value={pair[0]: {"targets": []}}))
            stack.enter_context(patch.object(gpui, "workspace_manifest_names", return_value={manifest: pair[0]}))
            stack.enter_context(patch.object(gpui, "cargo_test_command", return_value=[sys.executable, "-c", script]))
            run = stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=subprocess.TimeoutExpired("the harness", 1)))
            kill = stack.enter_context(patch.object(gpui, "kill_test_tree", wraps=gpui.kill_test_tree))
            with self.assertRaisesRegex(subprocess.TimeoutExpired, "the harness"):
                gpui.run_macos(["app"], output, all_tests=True)
            self.assertTrue(run.call_args.kwargs["cancelled"].is_set())
            self.assertIsNotNone(kill.call_args.args[0].returncode)
            self.assertFalse(gpui.ACTIVE_PROCESSES)
            self.assertFalse(output.exists())

    def test_macos_listing_failure_cancels_attached_even_during_spawn(self):
        pair = ("gpui_platform", "attached_macos")
        spawning = threading.Event()
        cancelled = threading.Event()
        executable = self.executables([pair])[pair]

        def built(packages, harnesses, all_tests, unify, active, start):
            start.linked(pair, executable)
            return {pair: executable}, [], {}

        def listing(*args, **kwargs):
            self.assertTrue(spawning.wait(5))
            raise ValueError("listing failed")

        def spawn(*args, **kwargs):
            spawning.set()
            self.assertTrue(cancelled.wait(5))
            return process

        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[pair]))
            stack.enter_context(patch.object(gpui, "build_macos_tests", side_effect=built))
            stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
            stack.enter_context(patch.object(gpui, "macos_libtest_jobs", side_effect=listing))
            process = stack.enter_context(patch.object(subprocess, "Popen", side_effect=spawn)).return_value
            kill = stack.enter_context(patch.object(gpui, "kill_test_tree"))
            stack.enter_context(patch.object(gpui, "stop_active_processes", side_effect=cancelled.set))
            with self.assertRaisesRegex(ValueError, "listing failed"):
                gpui.run_macos(["app"], self.scratch / "failed.json", run_attached=True)
            kill.assert_called_once_with(process)
            self.assertNotIn(process, gpui.ACTIVE_PROCESSES)

    def test_macos_follow_up_scheduling_and_timeout(self):
        pair = ("ui", "scale")
        for session in ("", "/tmp/scale-session"):
            with patch.dict(gpui.os.environ, {"ARDIA_SCALE_SESSION_DIR": session}):
                with patch.object(gpui, "harness_job", return_value="job") as job:
                    self.assertEqual(gpui.harness_lanes({}, [pair]), [["job"]])
                    job.assert_called_once_with({}, pair)
        if gpui.os.name != "nt":
            for failure, cancel in ((gpui.subprocess.TimeoutExpired("clippy", 2400), False), (KeyboardInterrupt(), False), (KeyboardInterrupt(), True)):
                process = unittest.mock.Mock(pid=123)
                process.wait.side_effect = [0] if cancel else [failure, 0]
                with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                    popen = stack.enter_context(patch.object(gpui.subprocess, "Popen", return_value=process))
                    kill = stack.enter_context(patch.object(gpui.os, "killpg"))
                    signals = stack.enter_context(patch.object(gpui.signal, "signal", return_value=gpui.signal.default_int_handler))
                    with self.assertRaises(type(failure)):
                        gpui.finish_clippy(gpui.start_clippy(["ui"], self.scratch), cancel=cancel)
                    self.assertTrue(popen.call_args.kwargs["start_new_session"])
                    kill.assert_called_once_with(123, gpui.signal.SIGKILL)
                    self.assertEqual(process.wait.call_count, 1 if cancel else 2)
                    self.assertEqual(signals.call_args_list, [
                        unittest.mock.call(gpui.signal.SIGINT, gpui.signal.SIG_IGN),
                        unittest.mock.call(gpui.signal.SIGINT, gpui.signal.default_int_handler),
                    ])
        serial = ("app", "native_windows")
        for fails in (False, True):
            events = []

            def lanes(lanes, beside, reserved):
                result = beside()
                self.assertEqual(len(lanes), 1)
                gpui.run_lane(lanes[0])
                events.append("lanes finished")
                if fails:
                    raise ValueError("lane failed")
                return result

            with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[serial]))
                stack.enter_context(patch.object(gpui, "build_all_tests", return_value=({serial: ("exe", "manifest")}, [])))
                stack.enter_context(patch.object(gpui, "discover_selectors", return_value={}))
                stack.enter_context(patch.object(gpui, "run_lanes", side_effect=lanes))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=lambda *a, **k: events.append("serial") or ""))
                if fails:
                    with self.assertRaisesRegex(ValueError, "lane failed"):
                        gpui.run_macos(["app"], self.scratch / "failed.json")
                else:
                    gpui.run_macos(["app"], self.scratch / "success.json")
            self.assertEqual(events, ["serial", "lanes finished"])

    def test_macos_runs_every_test_of_a_crate_only_macos_builds(self):
        name = "hotpatch/ardia-hotpatch/ast_guard::tests::body_only_edits_are_patchable"
        standard = [("hotpatch", "ardia-hotpatch", ("bin",), Path("hotpatch"), self.scratch)]
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[]))
            stack.enter_context(patch.object(gpui, "build_all_tests", return_value=({}, standard)))
            stack.enter_context(patch.object(gpui, "list_libtests", side_effect=[[], [name.split("/")[-1]]]))
            stack.enter_context(patch.object(gpui, "discover_selectors", return_value={}))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", return_value={name}))
            gpui.run_macos(["hotpatch"], self.scratch / "hotpatch.json")
        result = json.loads((self.scratch / "hotpatch.json").read_text())
        self.assertIn(name, result["passed"])
        self.assertIn("hotpatch", gpui.MACOS_ONLY_TEST_CRATES)
        self.assertIn("hotpatch", gpui.planner_cfg_helpers().MACOS_CLIPPY_CRATES)

    def test_macos_scale_parts_match_the_parts_the_harness_knows(self):
        source = (gpui.REPO / "crates" / "ui" / "tests" / "scale" / "cases.rs").read_text(encoding="utf-8")
        self.assertIn("gpui_platform::current_platform(true)", source)
        self.assertRegex(source, r"HeadlessAppContext::with_platform\([^;]*\|\|\s*\{\s*Ok\(None\)\s*\}\s*\)")
        self.assertNotRegex(source, r"current_headless_renderer|NSPasteboard|NSWindow|MacPlatform|MetalHeadlessRenderer")
        declared = re.search(r"const SCALE_PARTS: &\[&str\] = &\[([^\]]*)\];", source)
        self.assertIsNotNone(declared)
        self.assertEqual(tuple(re.findall(r'"([^"]+)"', declared.group(1))), gpui.MACOS_SCALE_PARTS)

    def test_the_webkit_native_parts_run_every_check_group_exactly_once(self):
        source = (gpui.REPO / "crates/app/tests/macos_harnesses/webkit_native.rs").read_text(encoding="utf-8")
        lists = {
            name: re.findall(r"(\w+)\(", body)
            for name, body in re.findall(r"const (\w+): &\[Group\] =\s*groups!\[(.*?)\];", source, re.DOTALL)
        }
        self.assertEqual(len(lists), len(re.findall(r"= *\s*groups!\[", source)))
        self.assertTrue(all(lists.values()))
        groups = [group for names in lists.values() for group in names]
        self.assertCountEqual(groups, set(groups))
        table = re.search(r"const GROUP_PARTS: [^=]+= &\[(.*?)\];", source, re.DOTALL).group(1)
        parts = re.findall(r'\("([\w-]+)", (\w+)\)', table)
        self.assertCountEqual([name for _, name in parts], set(lists) - {"RESTORED_GROUPS"})
        pages = re.search(r'const PAGES_PART: &str = "([\w-]+)";', source).group(1)
        self.assertCountEqual([pages, *(part for part, _ in parts)], gpui.MACOS_WEBKIT_NATIVE_PARTS)
        everything = source[source.index("pub fn run() -> i32"):]
        self.assertEqual(everything.count("in RESTORED_GROUPS {"), 1)
        self.assertRegex(
            everything,
            r"if part\.is_none\(\) \{\s*for \(_, group\) in GROUP_PARTS\.iter\(\)\.flat_map\(\|\(_, groups\)\| \*groups\) \{\s*group\(",
        )
        self.assertLess(everything.index("let _own_folder = match keep_files_apart("), everything.index("serve()"))
        self.assertIn('for name in ["ARDIA_DATA_DIR", "TMPDIR"] {', source)

    def test_the_autoplay_name_still_picks_every_autoplay_case(self):
        source = (gpui.REPO / "crates/app/tests/macos_harnesses/webkit_native.rs").read_text(encoding="utf-8")
        name = "a_blocked_site_plays_only_what_somebody_asks_for"
        autoplay = re.findall(r"fn (\w+)\(\s*run: &mut Run,\s*base: &str,?\s*\) \{\s*let cases = \[(.*?)\];\n", source, re.DOTALL)
        self.assertEqual(len(autoplay), source.count("videos_play_as_expected(run, base, &cases)"))
        self.assertEqual([group for group, _ in autoplay if name not in group], [])
        self.assertEqual(sum(len(re.findall(r'"on an? \w+ site ', cases)) for _, cases in autoplay), 8)
        groups = "".join(re.findall(r"groups!\[(.*?)\]", source, re.DOTALL))
        self.assertCountEqual(re.findall(rf"\w*{name}\w*", groups), [group for group, _ in autoplay])

    def test_macos_clippy_runs_beside_the_test_build_and_finishes_before_any_test(self):
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=12))
            stack.enter_context(patch.object(gpui, "start_clippy", side_effect=lambda pkgs, target: self.note(("clippy start", tuple(pkgs), target)) or "lint"))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=lambda lint: self.note(("clippy end", lint))))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=lambda *a, **k: (self.note(("build",)), ({}, []))[1]))
            stack.enter_context(patch.object(gpui, "macos_libtest_jobs", side_effect=lambda *a, **k: (self.note(("list",)), ([], set(), set()))[1]))
            gpui.run_macos(["fs"], self.scratch / "macos.json", clippy_target_dir=self.scratch / "clippy")
        self.assertEqual(
            [e[0] for e in self.events],
            ["clippy start", "build", "clippy end", "list"],
        )
        self.assertEqual(self.events[0][1:], (("fs",), self.scratch / "clippy"))

    def test_macos_clippy_runs_after_the_test_build_on_a_runner_with_few_cores(self):
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=3))
            stack.enter_context(patch.object(gpui, "start_clippy", side_effect=lambda pkgs, target: self.note(("clippy start", tuple(pkgs), target)) or "lint"))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=lambda lint: self.note(("clippy end", lint))))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=lambda *a, **k: (self.note(("build",)), ({}, []))[1]))
            stack.enter_context(patch.object(gpui, "macos_libtest_jobs", side_effect=lambda *a, **k: (self.note(("list",)), ([], set(), set()))[1]))
            gpui.run_macos(["fs"], self.scratch / "macos.json", clippy_target_dir=self.scratch / "clippy")
        self.assertEqual([e[0] for e in self.events], ["build", "clippy start", "clippy end", "list"])

    def test_macos_build_failure_stops_clippy_at_once_and_reports_the_build_error(self):
        finished = []
        def finish(lint, cancel=False):
            finished.append(cancel)
            if cancel:
                raise KeyboardInterrupt
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui.os, "cpu_count", return_value=12))
            stack.enter_context(patch.object(gpui, "start_clippy", return_value="lint"))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=finish))
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=gpui.subprocess.TimeoutExpired("cargo test --no-run", 2400)))
            with self.assertRaises(gpui.subprocess.TimeoutExpired):
                gpui.run_macos(["fs"], self.scratch / "macos.json", clippy_target_dir=self.scratch / "clippy")
        self.assertEqual(finished, [True])

    def test_macos_scoped_clippy_runs_beside_serial_and_attached_harnesses_and_when_empty(self):
        serial_pair = ("app", "native_windows")
        attached_pair = ("gpui_platform", "attached_macos")
        started = []
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[serial_pair, attached_pair]))
            stack.enter_context(patch.object(
                gpui, "build_all_tests",
                side_effect=lambda *a, **k: (self.note(("build",)), (self.executables([serial_pair, attached_pair]), []))[1],
            ))
            stack.enter_context(patch.object(gpui, "macos_libtest_jobs", side_effect=lambda *a, **k: (self.note(("list",)), ([], set(), set()))[1]))
            stack.enter_context(patch.object(
                gpui, "start_clippy",
                side_effect=lambda pkgs, target=None: (self.note(("clippy start",)), started.append((list(pkgs), target)), "lint")[2],
            ))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=lambda lint, cancel=False: self.note(("clippy end", cancel))))
            stack.enter_context(patch.object(gpui, "wait_for_ffmpeg", side_effect=lambda: self.note(("ffmpeg",))))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=lambda exe, *a, **k: self.note(("harness", exe.name)) or ""))
            gpui.run_macos(["ui", "app", "engine", "gpui_macos"], self.scratch / "macos.json", macos_clippy=True)
        self.assertEqual(
            self.events,
            [
                ("build",),
                ("list",),
                ("clippy start",),
                ("ffmpeg",),
                ("harness", "attached_macos"),
                ("harness", "native_windows"),
                ("clippy end", False),
            ],
        )
        self.assertEqual(started, [(["app", "engine"], None)])

        self.events.clear()
        started.clear()
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[]))
            stack.enter_context(patch.object(gpui, "build_all_tests", return_value=({}, [])))
            stack.enter_context(patch.object(
                gpui, "start_clippy",
                side_effect=lambda pkgs, target=None: (self.note(("clippy start",)), started.append((list(pkgs), target)), "lint")[2],
            ))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=ValueError("clippy failed (exit 101)")))
            with self.assertRaisesRegex(ValueError, "clippy failed"):
                gpui.run_macos(["webkit"], self.scratch / "macos-fail.json", macos_clippy=True)
        self.assertEqual(started, [(["webkit"], None)])

    def test_macos_cancels_clippy_on_a_harness_timeout(self):
        pairs = [
            ("ui", "shots"), ("app", "webkit_native"),
            ("app", "native_windows"), ("gpui_platform", "attached_macos"),
        ]
        for _, failing in pairs:
            with self.subTest(failing=failing), contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                started = threading.Event()

                def harness(exe, *args, **kwargs):
                    if exe.name == failing:
                        self.assertTrue(started.wait(5))
                        raise subprocess.TimeoutExpired(failing, 1)
                    return ""

                stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=pairs))
                stack.enter_context(patch.object(gpui, "build_all_tests", return_value=(self.executables(pairs), [])))
                stack.enter_context(patch.object(gpui, "start_clippy", side_effect=lambda crates: started.set() or "lint"))
                finish = stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=KeyboardInterrupt))
                stack.enter_context(patch.object(gpui, "wait_for_ffmpeg"))
                stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=harness))
                with self.assertRaisesRegex((ValueError, subprocess.SubprocessError), failing):
                    gpui.run_macos(["app"], self.scratch / "macos-cancel.json", all_tests=True, macos_clippy=True)
                finish.assert_called_once_with("lint", cancel=True)

    def test_wait_for_ffmpeg_checks_status_and_tools(self):
        status = self.scratch / "ffmpeg.status"
        log = self.scratch / "ffmpeg.log"
        log.write_text("installed\n", encoding="utf-8")
        status.write_text("0\n", encoding="utf-8")
        seen = []
        with patch.dict(gpui.os.environ, {"GPUI_FFMPEG_STATUS": str(status), "GPUI_FFMPEG_LOG": str(log)}, clear=False), \
                patch.object(gpui.subprocess, "run", side_effect=lambda cmd, **k: seen.append(cmd)), \
                contextlib.redirect_stdout(io.StringIO()) as out:
            gpui.wait_for_ffmpeg()
        self.assertIn("installed", out.getvalue())
        self.assertEqual(seen, [["/opt/homebrew/bin/ffmpeg", "-version"], ["/opt/homebrew/bin/ffprobe", "-version"]])
        status.write_text("1\n", encoding="utf-8")
        with patch.dict(gpui.os.environ, {"GPUI_FFMPEG_STATUS": str(status), "GPUI_FFMPEG_LOG": str(log)}, clear=False), \
                contextlib.redirect_stdout(io.StringIO()), \
                self.assertRaisesRegex(ValueError, "exit code 1"):
            gpui.wait_for_ffmpeg()

    def test_run_doctests_skips_cargo_when_selected_crates_disable_doctests(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            crate = root / "crates" / "ardia-demo"
            (crate / "src").mkdir(parents=True)
            (crate / "Cargo.toml").write_text('[package]\nname = "ardia-demo"\n[lib]\ndoctest = false\n', encoding="utf-8")
            (crate / "src" / "lib.rs").write_text("/// ```\n/// assert!(true);\n/// ```\npub fn x() {}\n", encoding="utf-8")
            self.assertFalse(gpui.package_has_doctests("ardia-demo", root=root))
            with patch.object(gpui, "package_has_doctests", return_value=False), \
                 patch.object(gpui, "capture") as captured:
                self.assertEqual(gpui.run_doctests(["-p", "ardia-demo"], ["ardia-demo"]), (0, 0))
            captured.assert_not_called()

    def test_a_dead_test_tree_that_answers_permission_error_still_gets_collected(self):
        if gpui.os.name == "nt":
            self.skipTest("needs POSIX process groups")
        for error in (ProcessLookupError(), PermissionError(1, "Operation not permitted")):
            process = unittest.mock.Mock(pid=456)
            with patch.object(gpui.os, "killpg", side_effect=error):
                gpui.kill_test_tree(process)
            process.wait.assert_called_once_with(timeout=10)

    def test_finish_clippy_ignores_permission_error_on_cancel_without_masking_harness_failure(self):
        if gpui.os.name == "nt":
            self.skipTest("needs POSIX process groups")
        for error in (ProcessLookupError(), PermissionError(1, "Operation not permitted")):
            process = unittest.mock.Mock(pid=456)
            process.wait.return_value = 0
            log = tempfile.TemporaryFile(mode="w+", **gpui.UTF8_OUTPUT)
            log.write("clippy output\n")
            with patch.object(gpui.os, "killpg", side_effect=error) as kill, \
                    patch.object(gpui.signal, "signal", return_value=gpui.signal.default_int_handler) as signals, \
                    contextlib.redirect_stdout(io.StringIO()) as out:
                with self.assertRaises(KeyboardInterrupt):
                    gpui.finish_clippy((process, log), cancel=True)
            kill.assert_called_once_with(456, gpui.signal.SIGKILL)
            process.wait.assert_called_once_with(timeout=10)
            self.assertEqual(out.getvalue(), "clippy output\n")
            self.assertTrue(log.closed)
            self.assertEqual(signals.call_args_list, [
                unittest.mock.call(gpui.signal.SIGINT, gpui.signal.SIG_IGN),
                unittest.mock.call(gpui.signal.SIGINT, gpui.signal.default_int_handler),
            ])
        serial_pair = ("app", "native_windows")
        process = unittest.mock.Mock(pid=789)
        process.wait.return_value = 0
        log = tempfile.TemporaryFile(mode="w+", **gpui.UTF8_OUTPUT)
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "expected_macos_harnesses", return_value=[serial_pair]))
            stack.enter_context(patch.object(gpui, "build_all_tests", return_value=(self.executables([serial_pair]), [])))
            stack.enter_context(patch.object(gpui, "start_clippy", return_value=(process, log)))
            stack.enter_context(patch.object(gpui.os, "killpg", side_effect=PermissionError(1, "Operation not permitted")))
            stack.enter_context(patch.object(gpui, "run_harness_binary", side_effect=ValueError("serial boom")))
            with self.assertRaisesRegex(ValueError, "serial boom"):
                gpui.run_macos(["app"], self.scratch / "macos-eperm.json", macos_clippy=True)
        process.wait.assert_called_once_with(timeout=10)

    def test_macos_clippy_failure_fails_the_run_after_the_build(self):
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "start_clippy", return_value="lint"))
            stack.enter_context(patch.object(gpui, "finish_clippy", side_effect=ValueError("clippy failed (exit 101)")))
            stack.enter_context(patch.object(gpui, "build_all_tests", return_value=({}, [])))
            listing = stack.enter_context(patch.object(gpui, "macos_libtest_jobs"))
            with self.assertRaisesRegex(ValueError, "clippy failed"):
                gpui.run_macos(["app-host"], self.scratch / "macos.json", clippy_target_dir=self.scratch / "clippy")
        listing.assert_not_called()


class CacheTimeTest(unittest.TestCase):
    def test_matching_mtime_avoids_a_metadata_write_and_preserves_atime(self):
        spec = importlib.util.spec_from_file_location("gpui_cache_times", Path(__file__).with_name("cache-times.py"))
        cache = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cache)
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "source")
            Path(path).touch()
            os.utime(path, ns=(1_000_000_000, 2_000_000_000))
            entries = [(path, "blob"), (path + ".missing", "blob")]
            receipt = {name: [identity, 2_000_000_000] for name, identity in entries}
            with patch.object(cache, "tracked_entries", return_value=entries):
                self.assertEqual(cache.restore_times("commit", receipt), 1)
            self.assertEqual(os.lstat(path).st_atime_ns, 1_000_000_000)

    def test_regular_files_restore_on_hosts_without_symlink_timestamp_support(self):
        spec = importlib.util.spec_from_file_location("gpui_cache_times", Path(__file__).with_name("cache-times.py"))
        cache = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cache)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, target, link = (root / name for name in ("source", "target", "link"))
            source.touch()
            target.touch()
            link.symlink_to(target)
            original_target_time = target.stat().st_mtime_ns
            restored = 2_000_000_000
            entries = [(str(path), "blob") for path in (source, target, link)]
            receipt = {
                str(source): ["blob", restored],
                str(target): ["old blob", restored],
                str(link): ["blob", restored],
            }
            with patch.object(cache, "tracked_entries", return_value=entries), \
                 patch.object(cache.os, "supports_follow_symlinks", set()):
                self.assertEqual(cache.restore_times("commit", receipt), 1)
            self.assertEqual(source.stat().st_mtime_ns, restored)
            self.assertEqual(target.stat().st_mtime_ns, original_target_time)


class CacheTimeAgreementTest(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("gpui_cache_times", Path(__file__).with_name("cache-times.py"))
        self.cache = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.cache)

    def test_a_source_keeps_a_cached_time_only_when_every_target_dir_built_the_same_blob(self):
        pr_target = {"a.rs": ["pr blob", 300], "b.rs": ["same", 500], "c.rs": ["same", 100]}
        main_clippy = {"a.rs": ["main blob", 900], "b.rs": ["same", 200], "d.rs": ["only here", 50]}
        self.assertEqual(self.cache.agreed_times([pr_target, main_clippy]), {"b.rs": ["same", 500]})
        self.assertEqual(self.cache.agreed_times([pr_target]), pr_target)
        self.assertEqual(self.cache.agreed_times([]), {})

    def test_a_crate_one_scoped_build_skipped_is_rebuilt_not_reused(self):
        stale_clippy_artifact = 400
        pr_target = {"crates/ui/src/lib.rs": ["blob", 300]}
        clippy_target = {"crates/ui/src/lib.rs": ["blob", 450]}
        stamped = self.cache.agreed_times([pr_target, clippy_target])["crates/ui/src/lib.rs"][1]
        cargo_reuses = stamped <= stale_clippy_artifact
        self.assertFalse(cargo_reuses, "the clippy target kept an artifact older than the source it recorded, so Cargo must rebuild it")
        for receipt in (pr_target, clippy_target):
            self.assertGreaterEqual(stamped, receipt["crates/ui/src/lib.rs"][1], "no target dir sees a source older than its own receipt says")

    def test_a_scoped_receipt_leaves_out_packages_the_build_skipped(self):
        root = Path("/repo")
        metadata = {"packages": [
            {"name": "app", "manifest_path": "/repo/crates/app/Cargo.toml", "dependencies": [{"name": "ui", "path": "/repo/crates/ui"}, {"name": "serde"}]},
            {"name": "ui", "manifest_path": "/repo/crates/ui/Cargo.toml", "dependencies": [{"name": "gpui", "path": "/repo/third_party/gpui"}]},
            {"name": "gpui", "manifest_path": "/repo/third_party/gpui/Cargo.toml", "dependencies": []},
            {"name": "shell", "manifest_path": "/repo/crates/shell/Cargo.toml", "dependencies": []},
        ]}
        self.assertEqual(self.cache.built_closure(metadata, ["app"]), {"app", "ui", "gpui"})
        skipped = self.cache.skipped_package_dirs(metadata, root, ["app"])
        self.assertEqual(skipped, ["crates/shell"])
        self.assertFalse(self.cache.recordable("crates/shell/src/lib.rs", skipped))
        self.assertTrue(self.cache.recordable("crates/shell-extra/src/lib.rs", skipped), "a sibling folder sharing a prefix isn't skipped")
        self.assertTrue(self.cache.recordable("crates/app/src/lib.rs", skipped))
        self.assertTrue(self.cache.recordable("Cargo.lock", skipped), "workspace files outside any package keep their time")
        with self.assertRaisesRegex(ValueError, "no workspace package named nope"):
            self.cache.built_closure(metadata, ["nope"])

    def test_real_cargo_rebuilds_a_crate_a_scoped_build_skipped_after_a_late_cache_restore(self):
        import os
        import shutil
        import subprocess
        if not (os.environ.get("CI") or os.environ.get("GPUI_CACHE_TIMES_CARGO")):
            self.skipTest("builds a scratch Cargo workspace; runs on CI or with GPUI_CACHE_TIMES_CARGO=1")
        cargo = shutil.which("cargo")
        self.assertIsNotNone(cargo, "cargo is needed to prove the skipped-crate case")
        script = Path(__file__).with_name("cache-times.py").resolve()
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory) / "repo"
            target = Path(directory) / "target"
            env = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_INCREMENTAL": "0", "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}

            def run(*args):
                return subprocess.run(args, cwd=repo, env=env, check=True, capture_output=True, text=True)

            def write(path, text):
                (repo / path).parent.mkdir(parents=True, exist_ok=True)
                (repo / path).write_text(text)

            write("Cargo.toml", '[workspace]\nresolver = "2"\nmembers = ["built", "skipped"]\n')
            for name in ("built", "skipped"):
                write(f"{name}/Cargo.toml", f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n')
            write("built/src/lib.rs", "pub fn f() -> u32 { 1 }\n")
            write("skipped/src/lib.rs", "pub const VALUE: u32 = 1;\n")
            write(".gitignore", "Cargo.lock\n")
            run("git", "init", "-q")
            run("git", "add", "-A")
            run("git", "commit", "-qm", "one")
            run(cargo, "build", "-q", "--offline")
            write("skipped/src/lib.rs", "pub const VALUE: u32 = 2;\n")
            run("git", "commit", "-qam", "two")
            run(cargo, "build", "-q", "--offline", "-p", "built")
            sha = run("git", "rev-parse", "HEAD").stdout.strip()
            tracked = run("git", "ls-files").stdout.split()
            base = 1_700_000_000

            def stamp_sources(seconds):
                for path in tracked:
                    os.utime(repo / path, (seconds, seconds))

            def stamp_target(seconds):
                for folder, _, files in os.walk(target):
                    for name in files:
                        os.utime(Path(folder) / name, (seconds, seconds))

            def rebuilds_skipped(scope):
                receipt = Path(directory) / f"receipt-{len(scope)}.json"
                stamp_sources(base)
                stamp_target(base + 100)
                run("python3", "-I", str(script), "record", sha, str(receipt), "--crates", scope)
                stamp_sources(base + 200)
                run("python3", "-I", str(script), "restore", sha, str(receipt))
                output = run(cargo, "build", "-v", "--offline", "-p", "skipped").stderr
                return "Compiling skipped" in output or "Dirty skipped" in output

            self.assertFalse(rebuilds_skipped(""), "unscoped, the receipt backdates skipped's new source below its stale artifact and Cargo reuses it")
            self.assertTrue(rebuilds_skipped("built"), "scoped to what the build compiled, skipped's source keeps its checkout time and Cargo rebuilds it")

    def test_a_missing_receipt_restores_nothing(self):
        with tempfile.TemporaryDirectory() as directory:
            present = Path(directory) / "present.json"
            present.write_text('{"a.rs": ["blob", 1]}')
            missing = Path(directory) / "missing.json"
            with patch.object(self.cache, "restore_times") as restore, \
                 patch.object(sys, "argv", ["cache-times.py", "restore", "commit", str(present), str(missing)]), \
                 contextlib.redirect_stdout(io.StringIO()) as out:
                self.cache.main()
            restore.assert_not_called()
            self.assertIn("Restored no timestamps", out.getvalue())

    def test_missing_directory_skips_descendant_lstats_on_record_and_restore(self):
        with tempfile.TemporaryDirectory() as directory:
            present_dir = Path(directory) / "present"
            present_dir.mkdir()
            present_file = present_dir / "lib.rs"
            present_file.touch()
            os.utime(present_file, ns=(1_000_000_000, 2_000_000_000))
            missing_dir = str(Path(directory) / "absent")
            entries = [
                (missing_dir, "040000 tree deadbeef"),
                (f"{missing_dir}/a.rs", "100644 blob 1111"),
                (f"{missing_dir}/sub/b.rs", "100644 blob 2222"),
                (f"{missing_dir}-sibling", "040000 tree cafebabe"),
                (str(present_file), "100644 blob 3333"),
            ]
            seen = []
            real_lstat = os.lstat

            def spy_lstat(path):
                seen.append(path)
                return real_lstat(path)

            with patch.object(self.cache, "tracked_entries", return_value=entries), \
                    patch.object(self.cache.os, "lstat", side_effect=spy_lstat):
                recorded = self.cache.record_entries("commit")
            self.assertEqual(seen, [missing_dir, f"{missing_dir}-sibling", str(present_file)])
            self.assertEqual(list(recorded), [str(present_file)])

            seen.clear()
            receipt = {path: [identity, 2_000_000_000] for path, identity in entries}
            with patch.object(self.cache, "tracked_entries", return_value=entries), \
                    patch.object(self.cache.os, "lstat", side_effect=spy_lstat):
                count = self.cache.restore_times("commit", receipt)
            self.assertEqual(count, 1)
            self.assertEqual(seen, [missing_dir, f"{missing_dir}-sibling", str(present_file)])

    def test_parse_workspace_metadata_matches_cargo_metadata_closure(self):
        if self.cache.tomllib is None:
            self.skipTest("tomllib requires Python 3.11+")
        parsed = self.cache.parse_workspace_metadata(gpui.REPO)
        self.assertIsNotNone(parsed)
        cargo_meta = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
            cwd=gpui.REPO,
        ))
        for crates in (["app"], ["ui"], ["webkit", "engine"], ["state"]):
            self.assertEqual(
                self.cache.skipped_package_dirs(parsed, gpui.REPO, crates),
                self.cache.skipped_package_dirs(cargo_meta, gpui.REPO, crates),
            )


class ScopeTest(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("gpui_plan", Path(__file__).with_name("plan.py"))
        self.planner = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.planner)
        self.packages = {
            "crates/app": {"name": "app", "dependencies": [self.dependency("ui")]},
            "crates/ui": {"name": "ui", "dependencies": [self.dependency("state")]},
            "crates/state": {"name": "state", "dependencies": []},
        }

    def dependency(self, name):
        return {"path": str(self.planner.ROOT / "crates" / name)}

    def plan(self, *paths, full=False):
        return self.planner.plan(self.packages, paths, full)

    def test_vendored_workspace_tests_are_planned_per_platform(self):
        names = ("gpui", "gpui_platform", "gpui_linux", "gpui_windows", "gpui_macos", "gpui_apple")
        packages = [
            {"id": name, "name": name, "dependencies": [] if name == "gpui" else [
                 {"path": str(self.planner.ROOT / "third_party/gpui/gpui")},
             ],
             "manifest_path": str(self.planner.ROOT / "third_party" / "gpui" / name / "Cargo.toml")}
            for name in names
        ]
        metadata = {"packages": packages, "workspace_members": list(names)}
        with patch.object(self.planner, "tomllib", None), \
                patch.object(self.planner.subprocess, "check_output", return_value=json.dumps(metadata)):
            discovered = self.planner.cargo_packages()
        self.assertEqual({package["name"] for package in discovered.values()}, set(names))
        gpui_pr = self.planner.plan(discovered, ["third_party/gpui/gpui/src/app.rs"])
        self.assertFalse(gpui_pr["run_macos"])
        self.assertEqual(gpui_pr["macos_crates_csv"], "")
        for scope in (
            self.planner.plan(discovered, [], full=True),
            self.planner.plan(discovered, ["third_party/gpui/gpui/src/app.rs"], land=True),
        ):
            for platform, backend in (("linux", "gpui_linux"), ("windows", "gpui_windows"), ("macos", "gpui_macos")):
                expected = {"gpui", "gpui_platform", backend}
                if platform == "macos":
                    expected.add("gpui_apple")
                self.assertEqual(set(scope["windows_test_crates_csv" if platform == "windows" else f"{platform}_crates_csv"].split(",")), expected)
            macos = scope["macos_crates_csv"].split(",")
            harnesses = gpui.expected_macos_harnesses(macos)
            self.assertEqual(gpui.split_macos_harnesses(harnesses), ([("gpui_macos", "question_keeps_keyboard"), ("gpui_macos", "window_zoom")], [], [], []))
        self.assertEqual(gpui.manifest_custom_harnesses("gpui_platform"), {
            "attached_linux", "attached_windows", "attached_macos",
        })
        self.assertEqual(gpui.expected_macos_harnesses(["gpui", "gpui_platform"]), [])

    def test_os_matrix_and_packaging(self):
        for name in ("gpui_windows", "gpui_macos", "gpui_apple", "gpui_linux"):
            self.packages[f"third_party/gpui/{name}"] = {"name": name, "dependencies": []}
        flags = ("linux_portable", "linux_os", "macos", "macos_bundle", "windows_lint", "windows_tests")
        for expected, paths in (
            ({"linux_portable"}, [
                "crates/state/src/lib.rs", "crates/telemetry/src/lib.rs",
            ]),
            ({"linux_portable", "macos_bundle"}, [
                "crates/state/Cargo.toml",
            ]),
            ({"macos", "macos_bundle"}, [
                "crates/engine/src/macos/pip/view.mm",
                "crates/app/swift/One.swift",
                "third_party/gpui/gpui_apple/Cargo.toml",
                "scripts/build/macos.sh", "scripts/ci/metal-toolchain.sh", "scripts/ci/xcode-cache-build.sh",
            ]),
            ({"macos"}, [
                "scripts/ci/metal-inputs.py", "scripts/ci/metal-fallback/xcrun",
                "crates/app/src/view_mac.rs",
                "third_party/gpui/gpui_macos/src/lib.rs",
                "crates/app/tests/macos_harnesses/native_windows.rs",
                "crates/app/tests/macos_integration/main.rs",
            ]),
            ({"windows_lint", "windows_tests"}, [
                "third_party/gpui/gpui_windows/src/window.rs", "crates/app/src/fs_windows.rs",
                "crates/engine/src/windows/view.rs", "scripts/build/windows/sign-update.mjs", "scripts/release/windows-feeds.sh",
            ]),
            ({"linux_portable", "linux_os"}, [
                "third_party/gpui/gpui_linux/src/window.rs", "crates/ui/src/view_linux.rs",
                "crates/engine/src/linux/view.rs", "scripts/build/linux/package.py", "scripts/ci/linux-dev-packages.sh",
            ]),
        ):
            for path in paths:
                with self.subTest(path=path):
                    scope = self.plan(path)
                    self.assertEqual({flag for flag in flags if scope[f"run_{flag}"]}, expected - {"macos_bundle"})
                    self.assertFalse(scope["full"])
                    self.assertEqual(scope["windows_tests"], "focused" if "windows_tests" in expected else "none")
                    self.assertEqual(scope["windows_portable_crates_csv"], "")
                    self.assertFalse(scope["macos_all_tests"])
                    land_scope = self.planner.plan(self.packages, [path], land=True)
                    self.assertEqual({flag for flag in flags if land_scope[f"run_{flag}"]}, expected)
                    for platform in ("linux", "windows"):
                        self.assertEqual(self.planner.package_depth(platform, [path])["build"], f"{platform}_os" in expected or f"{platform}_tests" in expected)
        for path in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates/engine/src/lib.rs", "crates/app-host/src/lib.rs"):
            for platform in ("linux", "windows"):
                self.assertTrue(self.planner.package_depth(platform, [path])["build"], path)
        for path in (
            "version.env",
            ".github/actions/linux-setup/action.yml",
            ".github/actions/linux-update-verify/action.yml",
            "scripts/ci/plan.py",
            "crates/mobile/src/lib.rs",
            "crates/uniffi-bindgen/src/main.rs",
        ):
            for platform in ("linux", "windows"):
                depth = self.planner.package_depth(platform, [path])
                self.assertFalse(depth["build"], f"{platform}: {path}")
                self.assertFalse(depth["full"], f"{platform}: {path}")
        for platform in ("linux", "windows"):
            self.assertFalse(self.planner.package_depth(platform, ["engine/core/src/ardia/core/view.mm"])["build"])
        self.assertTrue(self.planner.package_depth("linux", ["scripts/ci/test-runner.py"])["build"])
        self.assertTrue(self.planner.package_depth("linux", ["engine/prebuilt/linux-arm64.tsv"])["arm64"])
        self.assertFalse(self.planner.package_depth("linux", ["scripts/build/linux/package.py"])["arm64"])
        full = self.plan(full=True)
        self.assertTrue(all(full[f"run_{flag}"] for flag in flags))
        self.assertFalse(full["macos_all_tests"])
        self.assertEqual(full["windows_tests"], "focused")
        self.assertEqual(full["linux_shards"], list(range(1, 9)))
        for size, count in ((1, 1), (2, 1), (3, 3), (6, 6), (8, 8), (13, 8)):
            names = {f"crate-{i}" for i in range(size)}
            self.assertEqual(self.planner.shard_list(names, self.planner.LINUX_SHARDS), list(range(1, count + 1)))
        for names, count in (({"app"}, 6), ({"ui"}, 8), ({"app", "ui"}, 8)):
            self.assertEqual(self.planner.shard_list(names, self.planner.LINUX_SHARDS), list(range(1, count + 1)))
        self.assertIn("state", full["windows_test_crates_csv"])
        self.assertNotIn("gpui_macos", full["windows_test_crates_csv"])

    def test_a_stale_windows_cache_makes_a_main_push_build_every_windows_crate(self):
        packages = self.planner.cargo_packages()
        full = self.planner.plan(packages, [], full=True)
        portable = "crates/state/src/lib.rs"
        fresh = self.planner.plan(packages, [portable], land=True)
        self.assertEqual(fresh["windows_tests"], "none")
        stale = self.planner.plan(packages, [portable], land=True, refresh_windows=True)
        self.assertTrue(stale["run_windows_tests"])
        self.assertEqual(stale["windows_tests"], "focused")
        for key in ("windows_test_crates_csv", "windows_unify_crates_csv"):
            self.assertEqual(stale[key], full[key])
        self.assertTrue(stale["windows_refresh"])
        self.assertFalse(fresh["windows_refresh"])
        same = {key for key in fresh if not key.startswith(("windows_", "warm_windows_", "run_windows_"))}
        self.assertEqual({key: stale[key] for key in same}, {key: fresh[key] for key in same})
        self.assertEqual(stale["run_windows_lint"], fresh["run_windows_lint"])
        native = self.planner.plan(packages, ["third_party/gpui/gpui_windows/src/window.rs"], land=True, refresh_windows=True)
        self.assertEqual(native["windows_test_crates_csv"], full["windows_test_crates_csv"])
        for path in ("crates/app/src/view_mac.rs", "third_party/gpui/gpui_linux/src/window.rs", "rustfmt.toml"):
            self.assertFalse(self.planner.plan(packages, [path], land=True, refresh_windows=True)["run_windows_tests"], path)
        build = "crates/app/build.rs"
        for platforms, expected in (({"macos"}, False), ({"windows"}, True)):
            scope = self.planner.plan(packages, [build], changes={build: platforms}, land=True, refresh_windows=True)
            self.assertEqual((scope["windows_refresh"], scope["run_windows_tests"]), (expected, expected), platforms)

    def test_focused_lint_can_match_main_clippy_packages_on_each_target(self):
        packages = self.planner.cargo_packages()
        full = self.planner.plan(packages, [], full=True)
        for path, focused_key, main_key in (
            ("crates/app/src/view_mac.rs", "macos_lint_crates_csv", "main_macos_lint_crates_csv"),
            ("crates/app/src/lib.rs", "crates_csv", "main_lint_crates_csv"),
            ("crates/app/src/windows/view.rs", "windows_lint_crates_csv", "main_lint_crates_csv"),
        ):
            with self.subTest(path=path):
                scope = self.planner.plan(packages, [path])
                self.assertIn("app", scope[focused_key].split(","))
                self.assertNotEqual(scope[focused_key], full[focused_key])
                self.assertEqual(scope[main_key], full[focused_key])

    def test_windows_precomputed_selectors_match_inline_discovery_only_for_this_checkout_and_scope(self):
        packages = ["sync", "fs", "gpui_windows"]
        portable = ["fs"]
        expected = gpui.focused_selectors(packages, "windows", gpui.WINDOWS_ONLY_TEST_CRATES | set(portable))
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, GITHUB_SHA="revision"):
            path = Path(tmp) / "selectors.json"
            with patch.dict(os.environ, GPUI_WINDOWS_SELECTORS=str(path)):
                self.assertEqual(gpui.windows_selectors(packages, portable), expected)
                subprocess.run([
                    sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"),
                    "windows-selectors", str(path), "--crates", ",".join(packages),
                    "--portable-crates", ",".join(portable),
                ], check=True)
                with patch.object(gpui, "focused_selectors", side_effect=AssertionError):
                    self.assertEqual(gpui.windows_selectors(packages, portable), expected)
                    standard = [("fs", "fs", ("lib",), Path("fs.exe"), Path(tmp))]
                    with patch.object(gpui, "list_libtests", side_effect=lambda *a, ignored=False, **k: [] if ignored else ["a"]):
                        _, listed, _ = gpui.windows_libtest_jobs(standard, packages, focused=True, portable_packages=portable)
                    self.assertEqual(listed, {"fs/fs/a"})
                with patch.object(gpui, "focused_selectors", return_value={"sync": expected["sync"]}) as scan:
                    self.assertEqual(gpui.windows_selectors(["sync"], portable), {"sync": expected["sync"]})
                    scan.assert_called_once()
                with patch.object(gpui, "focused_selectors", return_value={}) as scan:
                    self.assertEqual(gpui.windows_selectors(packages, []), {})
                    scan.assert_called_once()
                with patch.dict(os.environ, GITHUB_SHA="other"), patch.object(gpui, "focused_selectors", return_value={}) as scan:
                    self.assertEqual(gpui.windows_selectors(packages, portable), {})
                    scan.assert_called_once()

    def test_macos_precomputed_selectors_match_inline_discovery_only_for_this_checkout_and_scope(self):
        packages = ["sync", "fs", "gpui_macos"]
        expected = gpui.focused_selectors(packages, "macos", gpui.MACOS_ONLY_TEST_CRATES)
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, GITHUB_SHA="revision"):
            path = Path(tmp) / "selectors.json"
            with patch.dict(os.environ, GPUI_MACOS_SELECTORS=str(path)):
                self.assertEqual(gpui.macos_selectors(packages), expected)
                subprocess.run([
                    sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"),
                    "macos-selectors", str(path), "--crates", ",".join(packages),
                ], check=True)
                with patch.object(gpui, "focused_selectors", side_effect=AssertionError):
                    self.assertEqual(gpui.macos_selectors(packages), expected)
                self.assertEqual(gpui.macos_selectors(["sync"]), {"sync": expected["sync"]})
                with patch.dict(os.environ, GITHUB_SHA="other"), patch.object(gpui, "focused_selectors", return_value={}) as scan:
                    self.assertEqual(gpui.macos_selectors(packages), {})
                    scan.assert_called_once()

    def test_host_stub_edit_builds_the_macos_library_without_the_fake_engine(self):
        scope = self.planner.plan(self.planner.cargo_packages(), ["crates/app-host/src/unsupported.rs"])
        packages = scope["macos_crates_csv"].split(",")
        harnesses = gpui.expected_macos_harnesses(packages)
        with patch.object(gpui, "build_all_tests", return_value=({}, [])) as build:
            gpui.build_macos_tests(packages, harnesses, scope["macos_all_tests"], None, None, None)
        build.assert_called_once()
        self.assertIn("app-host", build.call_args.args[0])
        self.assertEqual(build.call_args.kwargs["target_flags"], ["--lib"])

    def test_focused_windows_reuses_main_features_and_splits_app_work_only(self):
        packages = self.planner.cargo_packages()
        full = self.planner.plan(packages, [], full=True)
        app = "crates/app/src/app_commands/platform.rs"
        paths = [app, "third_party/gpui/gpui_macos/src/platform.rs", "crates/webkit/src/host/macos.rs"]
        mixed = self.planner.plan(packages, paths, changes={app: {"windows", "linux"}})
        self.assertEqual(mixed["windows_tests"], "focused")
        self.assertEqual(mixed["windows_test_crates_csv"], "app,app-host,gpui_windows")
        self.assertEqual(
            set(mixed["windows_unify_crates_csv"].split(",")),
            set(full["windows_test_crates_csv"].split(",")) - {"ui", "shell", "gpui_platform", "gpui", "webkit"},
        )
        self.assertNotIn("test-features", full["windows_test_crates_csv"])
        host = "crates/app-host/src/lib.rs"
        small = self.planner.plan(packages, [host], changes={host: {"windows", "linux"}})
        self.assertEqual(small["windows_tests"], "focused")

    def test_windows_only_and_mixed_scopes_stay_focused_while_keeping_native_conformance(self):
        packages = self.planner.cargo_packages()
        paths = [
            "engine/linux/src/ardia/linux/ac_linux_page_status.cc",
            "engine/core/src/ardia/core/view.cc",
            "scripts/build/windows/sign-update.mjs",
            "scripts/release/windows-feeds.sh",
        ]
        scope = self.planner.plan(packages, paths)
        self.assertTrue(scope["run_linux_portable"])
        self.assertEqual(scope["linux_crates_csv"], "app,app-host,engine,sync,ui,webkit")
        self.assertEqual(scope["windows_test_crates_csv"],
                         "app,app-host,gpui,gpui_platform,gpui_windows,shell,ui")
        self.assertEqual(scope["windows_tests"], "focused")
        self.assertEqual(scope["windows_portable_crates_csv"], "")
        windows = scope["windows_test_crates_csv"].split(",")
        self.assertEqual(gpui.windows_harnesses(scope["windows_tests"], windows), list(gpui.WINDOWS_HARNESSES))
        binaries = [(pkg, pkg.replace("-", "_"), ("lib",), Path(pkg), Path(".")) for pkg in (*windows, "platform")]
        selectors = {target: ({"native::"}, set()) for _, target, *_ in binaries}
        def listing(exe, folder, *, ignored=False):
            return ["native::ignored", "ignored"] if ignored else ["native::test", "portable", "native::ignored", "ignored"]
        with patch.object(gpui, "discover_selectors", return_value=selectors), patch.object(gpui, "list_libtests", side_effect=listing):
            jobs, expected, ignored = gpui.windows_libtest_jobs(binaries, [*windows, "platform"], focused=True)
        self.assertCountEqual([job.identity(name) for job in jobs for name in job.names], expected)
        for pkg, target, *_ in binaries:
            prefix = f"{pkg}/{target}/"
            self.assertIn(prefix + "native::test", expected)
            self.assertIn(prefix + "native::ignored", ignored)
            native_only = pkg in gpui.WINDOWS_ONLY_TEST_CRATES
            self.assertEqual(prefix + "portable" in expected, native_only)
            self.assertEqual(prefix + "ignored" in ignored, native_only)
        with patch.object(gpui, "discover_selectors", return_value=selectors), patch.object(gpui, "list_libtests", side_effect=listing):
            mixed_jobs, mixed_expected, mixed_ignored = gpui.windows_libtest_jobs(
                binaries, windows, focused=True, portable_packages=["shell", "gpui", "gpui_platform"],
            )
        self.assertCountEqual([job.identity(name) for job in mixed_jobs for name in job.names], mixed_expected)
        for pkg, target, *_ in binaries:
            if pkg not in windows:
                continue
            prefix = f"{pkg}/{target}/"
            uncovered = pkg not in ("app", "app-host", "ui")
            self.assertEqual(prefix + "portable" in mixed_expected, uncovered)
            self.assertEqual(prefix + "ignored" in mixed_ignored, uncovered)
        windows_only = self.planner.plan(packages, paths[-2:])
        self.assertEqual(windows_only["windows_tests"], "focused")
        self.assertEqual(windows_only["windows_portable_crates_csv"], "")
        gpui_win = self.planner.plan(packages, ["third_party/gpui/gpui_windows/src/window.rs"])
        self.assertEqual(gpui_win["windows_tests"], "focused")
        self.assertEqual(gpui_win["windows_portable_crates_csv"], "")
        rust = self.planner.plan(packages, ["crates/app/src/lib.rs", "crates/ui/src/platform_windows.rs"])
        self.assertEqual(rust["windows_tests"], "focused")
        self.assertEqual(rust["windows_portable_crates_csv"], "")
        app_selectors = gpui.discover_selectors("app", platform="windows")
        self.assertTrue(gpui.is_selected(
            app_selectors, "app", "host_window::conformance::native_bridge_conforms_for_absent_windows_and_current_capabilities",
        ))
        self.assertTrue(gpui.is_selected(
            app_selectors, "app", "popup_host::conformance::native_host_matches_the_current_desktop",
        ))
        fs_selectors = gpui.discover_selectors("fs", platform="windows")
        for test_name in ("atomic::tests::replaces", "beneath::tests::stays_inside", "opened_file::tests::writes", "durable::tests::replaces"):
            self.assertTrue(gpui.is_selected(fs_selectors, "fs", test_name), test_name)
        shell_selectors = gpui.discover_selectors("shell", platform="windows")
        self.assertTrue(gpui.is_selected(
            shell_selectors, "shell", "loader::tests::directory_source_reads_real_files_under_the_root",
        ))
        state_selectors = gpui.discover_selectors("state", platform="windows")
        self.assertTrue(gpui.is_selected(state_selectors, "state", "downloads::tests::tracks_entries"))
        self.assertTrue(gpui.is_selected(state_selectors, "state", "persistence::tests::flushes"))
        sync_selectors = gpui.discover_selectors("sync", platform="windows")
        self.assertTrue(gpui.is_selected(sync_selectors, "sync", "store::durable::tests::writes"))

    def test_a_ready_change_to_a_crate_with_filesystem_tests_runs_them_on_macos(self):
        self.packages["crates/import-readers"] = {"name": "import-readers", "dependencies": []}
        self.packages["crates/app"]["dependencies"].append({"path": str(self.planner.ROOT / "crates/import-readers")})
        for path in ("crates/app/src/idle_profiles.rs", "crates/app/build.rs", "crates/import-readers/src/lib.rs"):
            ready = self.planner.plan(self.packages, [path], land=True)
            self.assertTrue(ready["run_macos"] and ready["run_linux_portable"], path)
            self.assertIn("app", ready["macos_crates_csv"].split(","))
            self.assertIn("app", ready["macos_unify_crates_csv"].split(","))
            self.assertFalse(ready["run_macos_lint"] or ready["macos_attached"] or ready["macos_visual"], path)
            self.assertFalse(self.plan(path)["run_macos"], path)
        for path, changes in (
            ("crates/state/src/lib.rs", {}),
            ("crates/app/README.md", {}),
            ("crates/app/src/lib.rs", {"crates/app/src/lib.rs": {"windows"}}),
        ):
            self.assertFalse(self.planner.plan(self.packages, [path], changes=changes, land=True)["run_macos"], path)

    def test_reverse_closure_does_not_make_a_leaf_edit_a_ui_or_workspace_edit(self):
        self.packages["crates/import-readers"] = {"name": "import-readers", "dependencies": []}
        self.assertIsNone(self.planner.platform_path("crates/app/src/hidden_windows.rs"))
        scope = self.plan("crates/state/src/lib.rs", "README.md")
        self.assertEqual(scope["linux_crates_csv"], "app,state,ui")
        self.assertFalse(scope["full"] or scope["run_macos"] or scope["macos_visual"])
        self.assertFalse(scope["run_windows_tests"])
        scope = self.plan("crates/ui/src/lib.rs")
        self.assertFalse(scope["run_macos"])
        self.assertTrue(scope["macos_visual"])
        self.assertFalse(scope["run_macos_bundle"])
        self.assertFalse(scope["macos_all_tests"])
        land_ui = self.planner.plan(self.packages, ["crates/ui/src/lib.rs"], land=True)
        self.assertTrue(land_ui["run_macos"] and land_ui["macos_visual"])
        self.assertFalse(land_ui["run_macos_bundle"])
        engine_linux_only = self.planner.plan(
            self.packages,
            ["crates/engine/src/lib.rs"],
            changes={"crates/engine/src/lib.rs": {"linux"}},
            land=True,
        )
        self.assertFalse(engine_linux_only["run_macos"])
        self.assertTrue(engine_linux_only["run_linux_os"])
        engine_shared = self.plan("crates/engine/src/lib.rs")
        self.assertFalse(engine_shared["run_macos"])
        engine_shared_land = self.planner.plan(self.packages, ["crates/engine/src/lib.rs"], land=True)
        self.assertTrue(engine_shared_land["run_macos"])
        webkit_scope = self.plan("crates/webkit/src/lib.rs")
        self.assertTrue(webkit_scope["run_linux_portable"])
        self.assertFalse(webkit_scope["run_macos"] or webkit_scope["run_macos_bundle"] or webkit_scope["macos_visual"] or webkit_scope["run_windows_tests"])
        webkit_land = self.planner.plan(self.packages, ["crates/webkit/src/lib.rs"], land=True)
        self.assertTrue(webkit_land["run_linux_portable"] and webkit_land["run_macos"])
        self.assertFalse(webkit_land["run_macos_bundle"] or webkit_land["macos_visual"] or webkit_land["run_windows_tests"])
        scope = self.plan("scripts/ci/test-runner.py")
        self.assertFalse(scope["run_macos_bundle"])
        self.assertEqual(scope["windows_tests"], "focused")
        scope = self.plan("crates/state/src/lib.rs", "crates/app/src/probe_windows.rs")
        self.assertEqual(scope["windows_test_crates_csv"], "app")
        self.assertEqual(scope["windows_tests"], "focused")
        self.assertFalse(scope["run_macos_bundle"])
        self.packages["crates/fs"] = {"name": "fs", "dependencies": []}
        mixed_uncovered = self.plan("crates/app/src/lib.rs", "crates/fs/src/beneath_windows.rs")
        self.assertTrue(mixed_uncovered["run_linux_portable"])
        self.assertEqual(mixed_uncovered["windows_tests"], "focused")
        self.assertEqual(mixed_uncovered["windows_portable_crates_csv"], "")

    def test_mobile_only_crates_are_excluded_from_desktop_gpui_plans(self):
        self.packages["crates/mobile"] = {"name": "mobile", "dependencies": []}
        self.packages["crates/mobile-store"] = {"name": "mobile-store", "dependencies": []}
        self.packages["crates/uniffi-bindgen"] = {"name": "uniffi-bindgen", "dependencies": []}
        full = self.plan(full=True)
        for key in ("linux_crates_csv", "macos_crates_csv", "windows_test_crates_csv", "crates_csv"):
            for crate in ("mobile", "mobile-store", "uniffi-bindgen"):
                self.assertNotIn(crate, full[key].split(","))
        mobile_only = self.plan("crates/mobile/src/lib.rs", "crates/mobile-store/src/lib.rs")
        for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_bundle", "run_windows_lint", "run_windows_tests", "macos_all_tests"):
            self.assertFalse(mobile_only[flag], flag)
        self.assertEqual(mobile_only["windows_tests"], "none")
        self.assertEqual(mobile_only["crates"], [])

    def test_only_edited_cfg_items_on_either_side_of_the_git_diff_schedule_their_platform(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(self.planner, "ROOT", Path(directory)):
            root = Path(directory)
            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test", "-c", "commit.gpgsign=false", *args], cwd=root, check=True)
            git("init", "-q")
            windows = '#[cfg(all(test,\n windows))]\nmod native {\nfn nested() { let s = "}"; }\n' + "\n" * 40 + 'fn hit() {}\n}\n'
            cases = [
                (windows + "fn portable() {}", windows + "fn changed() {}", set()),
                (windows, windows.replace("hit", "moved"), {"windows"}),
                ('#[cfg(windows)]\nfn gone() {}', "", {"windows"}),
                ("", '#[cfg(target_os = "macos")]\nfn added() {}', {"macos"}),
                ('#![cfg(target_os = "linux")]\nfn old() {}', '#![cfg(target_os = "linux")]\nfn new() {}', {"linux"}),
                ("fn f() { let windows = 1; }", "fn f() { let windows = 2; }", set()),
                ('#[cfg(windows)]\nmod hit;\nfn old() {}', '#[cfg(windows)]\nmod hit;\nfn new() {}', set()),
                ("", 'if cfg!(windows) {}', {"windows"}),
                ("", '#[cfg_attr(windows, path = "win.rs")]', {"windows"}),
                ("", 'if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {', {"windows"}),
                ("[target.'cfg(windows)'.dependencies]\na = 1", "[target.'cfg(windows)'.dependencies]\na = 2", {"windows"}),
                ('#[cfg(not(unix))]\nfn dir_identity_match() { let a = 1; }', '#[cfg(not(unix))]\nfn dir_identity_match() { let a = 2; }', {"windows"}),
                ('#[cfg(unix)]\nfn posix() { let a = 1; }', '#[cfg(unix)]\nfn posix() { let a = 2; }', {"linux", "macos"}),
                ('#[cfg(all(unix, not(target_os = "macos")))]\nfn linux_only() { let a = 1; }', '#[cfg(all(unix, not(target_os = "macos")))]\nfn linux_only() { let a = 2; }', {"linux"}),
                ('#[cfg(not(target_os = "macos"))]\nfn non_mac() { let a = 1; }', '#[cfg(not(target_os = "macos"))]\nfn non_mac() { let a = 2; }', {"linux", "windows"}),
                ('#[cfg(all(not(unix), test))]\nfn win_test() { let a = 1; }', '#[cfg(all(not(unix), test))]\nfn win_test() { let a = 2; }', {"windows"}),
                ("", 'if cfg!(not(unix)) {}', {"windows"}),
                ("", '#[cfg_attr(not(unix), allow(dead_code))]', {"windows"}),
                ("[target.'cfg(not(unix))'.dependencies]\na = 1", "[target.'cfg(not(unix))'.dependencies]\na = 2", {"windows"}),
                ('if !cfg!(target_os = "macos") {\n    return false;\n}\n', 'if !cfg!(target_os = "macos") {\n    return true;\n}\n', {"linux", "windows"}),
                ('if !cfg!(target_os = "macos") {\n    return 1;\n} else {\n    return 2;\n}\n', 'if !cfg!(target_os = "macos") {\n    return 1;\n} else {\n    return 3;\n}\n', {"macos"}),
                ('if cfg!(target_os = "macos") {\n    1\n} else if !cfg!(windows) {\n    2\n} else {\n    3\n}\n', 'if cfg!(target_os = "macos") {\n    1\n} else if !cfg!(windows) {\n    4\n} else {\n    3\n}\n', {"linux"}),
                ('if !cfg!(test) {\n    let a = 1;\n}\n', 'if !cfg!(test) {\n    let a = 2;\n}\n', set()),
            ]
            paths = [f"crates/state/src/{index}.rs" for index in range(len(cases))]
            (root / paths[0]).parent.mkdir(parents=True)
            for side in (0, 1):
                for path, case in zip(paths, cases):
                    if case[side]:
                        (root / path).write_text(case[side])
                    elif (root / path).exists():
                        (root / path).unlink()
                git("add", "-A")
                git("commit", "-qm", str(side))
            changes = self.planner.code_changes("HEAD^", paths)
        for path, (_, _, platforms) in zip(paths, cases):
            self.assertEqual(changes.get(path, set()), platforms, path)
            scope = self.planner.plan(self.packages, [path], changes={path: platforms})
            expected_win = "focused" if "windows" in platforms else "none"
            self.assertEqual(scope["windows_tests"], expected_win)
            self.assertEqual(scope["run_macos"], "macos" in platforms)
            self.assertEqual(scope["run_linux_os"], "linux" in platforms)

    def test_completed_declarations_do_not_redirect_the_next_module(self):
        for declaration in ("mod platform; // backend", "mod platform; /* backend */", "mod platform {}"):
            with self.subTest(declaration=declaration):
                text = f'#[cfg_attr(windows, path = "win.rs")] {declaration}\nmod shared;'
                attrs = self.planner.attributes_before(text, text.index("mod shared"))
                self.assertEqual(list(self.planner.module_paths(attrs)), [(None, self.planner.ALL_OS)])

    def test_cfg_attr_paths_limit_body_only_edits_to_the_selected_backends(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(self.planner, "ROOT", Path(directory)):
            root = Path(directory)
            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test", "-c", "commit.gpgsign=false", *args], cwd=root, check=True)
            git("init", "-q")
            src = "crates/app/src"
            (root / src).mkdir(parents=True)
            (root / src / "lib.rs").write_text(
                '#[cfg_attr(target_os = "macos", path = "macos.rs")]\n'
                '#[cfg_attr(not(target_os = "macos"), path = "fallback.rs")]\n'
                'mod desktop;\n'
                '#[cfg_attr(\n'
                '    all(unix, any(target_os = "macos", target_os = "linux")),\n'
                '    allow(dead_code, unused_imports), path = "unix.rs",\n'
                ')]\n'
                '#[cfg_attr(not(unix), path = "non_unix.rs")]\n'
                'pub mod native;\n'
                '#[cfg(unix)]\n'
                '#[cfg_attr(target_os = "linux", path = "penguin.rs")]\n'
                'mod service;\n'
                '#[cfg_attr(windows, path = "win.rs")] mod shell;\n'
                '#[cfg_attr(not(windows), path = "other.rs")] mod console;\n'
                '#[cfg(unix)]\n'
                '#[cfg_attr(all(target_os = "macos", feature = "fast"), path = "fast.rs")]\n'
                'mod renderer;\n'
            )
            expected = {
                f"{src}/macos.rs": {"macos"},
                f"{src}/fallback.rs": {"linux", "windows"},
                f"{src}/unix.rs": {"macos", "linux"},
                f"{src}/non_unix.rs": {"windows"},
                f"{src}/penguin.rs": {"linux"},
                f"{src}/service/mod.rs": {"macos"},
                f"{src}/win.rs": {"windows"},
                f"{src}/shell.rs": {"macos", "linux"},
                f"{src}/other.rs": {"macos", "linux"},
                f"{src}/console.rs": {"windows"},
                f"{src}/fast.rs": {"macos"},
                f"{src}/renderer.rs": {"macos", "linux"},
            }
            (root / src / "desktop.rs").touch()
            for value in (1, 2):
                for path in expected:
                    (root / path).parent.mkdir(parents=True, exist_ok=True)
                    (root / path).write_text(f"pub fn value() -> u32 {{ {value} }}\n")
                git("add", "-A")
                git("commit", "-qm", str(value))
            tree = set(expected) | {f"{src}/lib.rs", f"{src}/desktop.rs"}
            reached = self.planner.module_allowed_os("HEAD", "crates/app", tree)
            changes = self.planner.code_changes("HEAD^", expected)
        with self.subTest("module paths"):
            self.assertEqual(reached, {f"{src}/lib.rs": self.planner.ALL_OS, **expected})
        self.assertEqual(changes, expected)
        for path, platforms in expected.items():
            scope = self.planner.plan(self.packages, [path], changes={path: changes[path]})
            self.assertEqual(scope["run_macos"], "macos" in platforms, path)
            self.assertEqual(scope["run_linux_os"], "linux" in platforms, path)
            self.assertEqual(scope["run_windows_lint"], "windows" in platforms, path)
            self.assertEqual(scope["windows_tests"], "focused" if "windows" in platforms else "none", path)

    def test_portable_tests_keep_the_production_platform_of_child_modules(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(self.planner, "ROOT", Path(directory)):
            root = Path(directory)
            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test", "-c", "commit.gpgsign=false", *args], cwd=root, check=True)
            git("init", "-q")
            src = "crates/app/src"
            (root / src).mkdir(parents=True)
            (root / src / "lib.rs").write_text(
                '#[cfg(any(test, target_os = "macos"))] mod platform;\n'
                '#[cfg(any(test, windows))] mod toast;\n'
                '#[cfg(any(test, target_os = "linux"))] mod login;\n'
                '#[cfg_attr(any(test, windows), path = "native.rs")] mod backend;\n'
                '#[cfg(all(test, windows))] mod checks;\n'
                '#[cfg(any(test, windows))] #[path = "shared.rs"] mod alias;\n'
                'mod shared;\n'
            )
            all_os = self.planner.ALL_OS
            expected = {
                f"{src}/platform.rs": (all_os, {"macos"}),
                f"{src}/toast.rs": (all_os, {"windows"}),
                f"{src}/login.rs": (all_os, {"linux"}),
                f"{src}/native.rs": (all_os, {"windows"}),
                f"{src}/backend.rs": ({"linux", "macos"}, {"linux", "macos"}),
                f"{src}/checks.rs": ({"windows"}, {"windows"}),
                f"{src}/shared.rs": (all_os, set()),
            }
            for value in (1, 2):
                for path in expected:
                    (root / path).write_text(f"pub fn value() -> u32 {{ {value} }}\n")
                git("add", "-A")
                git("commit", "-qm", str(value))
            tree = set(expected) | {f"{src}/lib.rs"}
            reached = self.planner.module_allowed_os("HEAD", "crates/app", tree)
            changes = self.planner.code_changes("HEAD^", expected)
        for path, (reachable, platforms) in expected.items():
            with self.subTest(path=path, check="reachability"):
                self.assertEqual(reached[path], reachable)
            with self.subTest(path=path, check="changes"):
                self.assertEqual(changes.get(path), platforms or None)
            with self.subTest(path=path, check="plan"):
                scope = self.planner.plan(self.packages, [path], changes={path: changes[path]} if path in changes else {})
                self.assertTrue(scope["run_linux_portable"])
                self.assertEqual(scope["run_macos"], "macos" in platforms)
                self.assertEqual(scope["run_linux_os"], "linux" in platforms)
                self.assertEqual(scope["run_windows_lint"], "windows" in platforms)
                self.assertEqual(scope["run_windows_tests"], "windows" in platforms)

    def test_body_only_edit_in_cfg_gated_child_module_schedules_parent_platform(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(self.planner, "ROOT", Path(directory)):
            root = Path(directory)
            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test", "-c", "commit.gpgsign=false", *args], cwd=root, check=True)
            git("init", "-q")
            files = {
                "crates/app/Cargo.toml": '[package]\nname = "app"\n',
                "crates/app/src/lib.rs": "pub mod notifications;\n#[cfg(windows)]\nmod nested;\n#[cfg(unix)]\nmod posix_child;\n",
                "crates/app/src/notifications.rs": '#[cfg(windows)]\n#[path = "notifications_toast.rs"]\npub mod toast;\n',
                "crates/app/src/notifications_toast.rs": "pub fn post() -> u32 { 1 }\n",
                "crates/app/src/nested/mod.rs": "pub mod leaf;\n",
                "crates/app/src/nested/leaf.rs": "pub fn hit() -> u32 { 1 }\n",
                "crates/app/src/posix_child.rs": "pub fn check() -> u32 { 1 }\n",
            }
            for rel, content in files.items():
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text(content)
            git("add", "-A")
            git("commit", "-qm", "base")
            (root / "crates/app/src/notifications_toast.rs").write_text("pub fn post() -> u32 { 2 }\n")
            (root / "crates/app/src/nested/leaf.rs").write_text("pub fn hit() -> u32 { 2 }\n")
            (root / "crates/app/src/posix_child.rs").write_text("pub fn check() -> u32 { 2 }\n")
            git("add", "-A")
            git("commit", "-qm", "edit")
            changed = [
                "crates/app/src/notifications_toast.rs",
                "crates/app/src/nested/leaf.rs",
                "crates/app/src/posix_child.rs",
            ]
            changes = self.planner.code_changes("HEAD^", changed)
            self.assertEqual(changes["crates/app/src/notifications_toast.rs"], {"windows"})
            self.assertEqual(changes["crates/app/src/nested/leaf.rs"], {"windows"})
            self.assertEqual(changes["crates/app/src/posix_child.rs"], {"linux", "macos"})
            toast_scope = self.planner.plan(self.packages, ["crates/app/src/notifications_toast.rs"], changes={"crates/app/src/notifications_toast.rs": changes["crates/app/src/notifications_toast.rs"]})
            self.assertTrue(toast_scope["run_windows_lint"] and toast_scope["run_windows_tests"])
            self.assertEqual(toast_scope["windows_tests"], "focused")
            self.assertFalse(toast_scope["run_macos"])

    def test_build_script_target_branches_and_not_unix_focused_windows_tests(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(self.planner, "ROOT", Path(directory)):
            root = Path(directory)
            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test", "-c", "commit.gpgsign=false", *args], cwd=root, check=True)
            git("init", "-q")
            files = {
                "crates/app-host/build.rs": 'fn main() {\n    let target = std::env::var("CARGO_CFG_TARGET_OS");\n    if target.as_deref() == Ok("windows") {\n        println!("arg=1");\n    }\n}\n',
                "crates/app/build.rs": 'fn main() {\n    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") { return; }\n    println!("swift=1");\n}\n',
                "crates/app/src/adopt/mod.rs": '#[test]\nfn portable_only() {}\n#[test]\nfn non_unix_branch() {\n    #[cfg(not(unix))]\n    let _ = 1;\n}\n#[test]\nfn cfg_macro_not_windows_fallback() {\n    if cfg!(not(windows)) {\n        assert_eq!(1, 1);\n    } else {\n        assert_eq!(2, 2);\n    }\n}\n#[cfg(not(windows))]\n#[test]\nfn unix_only_attr_test() {}\n#[cfg(not(target_os = "linux"))]\n#[test]\nfn not_linux_test() {}\n#[cfg(target_os = "macos")]\n#[crate::test]\nfn macos_crate_test() {}\n',
                "crates/app/src/import_run/platform.rs": 'fn msg() -> &\'static str {\n    if cfg!(target_os = "macos") {\n        "mac"\n    } else if cfg!(target_os = "linux") {\n        "linux"\n    } else {\n        "win1"\n    }\n}\n',
            }
            for rel, content in files.items():
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text(content)
            git("add", "-A")
            git("commit", "-qm", "base")
            (root / "crates/app-host/build.rs").write_text(files["crates/app-host/build.rs"].replace("arg=1", "arg=2"))
            (root / "crates/app/build.rs").write_text(files["crates/app/build.rs"].replace("swift=1", "swift=2"))
            (root / "crates/app/src/import_run/platform.rs").write_text(files["crates/app/src/import_run/platform.rs"].replace("win1", "win2"))
            git("add", "-A")
            git("commit", "-qm", "edit")
            changes = self.planner.code_changes("HEAD^", ["crates/app-host/build.rs", "crates/app/build.rs", "crates/app/src/import_run/platform.rs"])
            self.assertEqual(changes["crates/app-host/build.rs"], {"windows"})
            self.assertEqual(changes["crates/app/build.rs"], {"macos"})
            self.assertEqual(changes["crates/app/src/import_run/platform.rs"], {"windows"})
            self.assertFalse(self.plan("scripts/lib/releases.sh")["run_macos_bundle"])
            self.assertTrue(self.planner.plan(self.packages, ["scripts/lib/releases.sh"], land=True)["run_macos_bundle"])
            self.assertFalse(self.plan("third_party/gpui/gpui/src/app.rs")["run_macos_bundle"])
            self.assertFalse(self.planner.plan(self.packages, ["third_party/gpui/gpui/src/app.rs"], land=True)["run_macos_bundle"])
            self.assertFalse(self.plan("third_party/gpui/gpui/Cargo.toml")["run_macos_bundle"])
            self.assertTrue(self.planner.plan(self.packages, ["third_party/gpui/gpui/Cargo.toml"], land=True)["run_macos_bundle"])
            self.assertTrue(self.planner.package_depth("windows", ["crates/app/src/control_ops/windows.rs"])["build"])
            self.assertFalse(self.planner.package_depth("windows", ["crates/app/src/hidden_windows.rs"])["build"])
            for pkg_os in ("linux", "windows"):
                out = subprocess.check_output(
                    [sys.executable, str(gpui.REPO / "scripts/ci/plan.py"), "--package", pkg_os, "--full"],
                    text=True,
                )
                expected = {"full": True, "build": True, "arm64": True} if pkg_os == "linux" else {"full": True, "build": True}
                self.assertEqual(json.loads(out), expected)
            _, direct = gpui.scan_source_tree(root / "crates/app/src", "windows")
            self.assertIn(("adopt", "non_unix_branch"), direct)
            self.assertIn(("adopt", "cfg_macro_not_windows_fallback"), direct)
            self.assertIn(("adopt", "not_linux_test"), direct)
            self.assertNotIn(("adopt", "unix_only_attr_test"), direct)
            self.assertNotIn(("adopt", "portable_only"), direct)
            self.assertEqual(self.planner.plan(self.packages, ["crates/app/src/import_run/platform.rs"], changes=changes)["windows_tests"], "focused")
            gpui_pr = self.plan("third_party/gpui/gpui/src/lib.rs")
            self.assertTrue(gpui_pr["run_windows_lint"])
            self.assertFalse(gpui_pr["run_windows_tests"])
            self.assertEqual(gpui_pr["windows_tests"], "none")
            self.assertFalse(gpui_pr["run_macos"])
            gpui_land = self.planner.plan(self.packages, ["third_party/gpui/gpui/src/lib.rs"], land=True)
            self.assertTrue(gpui_land["run_windows_tests"])
            self.assertEqual(gpui_land["windows_tests"], "focused")
            self.assertTrue(gpui_land["run_macos"])
            gpui_plat_pr = self.plan("third_party/gpui/gpui_platform/src/lib.rs")
            self.assertTrue(gpui_plat_pr["run_windows_tests"])
            self.assertEqual(gpui_plat_pr["windows_tests"], "focused")
            self.assertFalse(gpui_plat_pr["run_macos"])
            self.assertTrue(self.planner.plan(self.packages, ["third_party/gpui/gpui_platform/src/lib.rs"], land=True)["run_macos"])
            _, mac_direct = gpui.scan_source_tree(root / "crates/app/src", "macos")
            self.assertIn(("adopt", "macos_crate_test"), mac_direct)
            self.assertIn(("adopt", "not_linux_test"), mac_direct)

    def test_package_depth_fetches_both_crate_revisions_in_one_pack(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            remote = root / "remote.git"
            clone = root / "partial"

            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test",
                                "-c", "commit.gpgsign=false", *args], cwd=root, check=True)

            git("init", "-q")
            src = root / "crates/engine/src"
            src.mkdir(parents=True)
            (src.parent / "Cargo.toml").write_text('[package]\nname = "engine"\n')
            (src / "lib.rs").write_text('#[cfg(target_os = "macos")]\nmod desktop;\n')
            for i in range(30):
                (src / f"file{i}.rs").write_text(f"fn value_{i}() {{}}\n")
            for value in (1, 2):
                (src / "desktop.rs").write_text(f"fn value() -> u32 {{ {value} }}\n")
                git("add", "crates")
                git("commit", "-qm", str(value))
            git("clone", "-q", "--bare", ".", remote)
            git("-C", remote, "config", "uploadpack.allowFilter", "true")
            git("-C", remote, "config", "uploadpack.allowAnySHA1InWant", "true")
            git("clone", "-q", "--filter=blob:none", "--no-checkout", remote.as_uri(), clone)
            wrapper = root / "upload-pack"
            wrapper.write_text('#!/bin/sh\necho fetch >> "$0.calls"\nexec git-upload-pack "$@"\n')
            wrapper.chmod(0o755)
            git("-C", clone, "config", "remote.origin.uploadpack", shlex.quote(wrapper.as_posix()))
            script = clone / "scripts/ci/plan.py"
            script.parent.mkdir(parents=True)
            script.write_bytes(Path(self.planner.__file__).read_bytes())
            result = subprocess.check_output(
                [sys.executable, "-I", script, "--package", "windows", "--base", "HEAD^"], cwd=clone,
            )
            self.assertEqual(result, b'{"full": false, "build": false}\n')
            self.assertEqual(len((root / "upload-pack.calls").read_text().splitlines()), 1)

    def test_package_depth_skips_foreign_cfg_edits_and_zero_sha_falls_back_to_full(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(self.planner, "ROOT", Path(directory)):
            root = Path(directory)
            def git(*args):
                subprocess.run(["git", "-c", "user.email=test@example.org", "-c", "user.name=test", "-c", "commit.gpgsign=false", *args], cwd=root, check=True)
            git("init", "-q")
            (root / "crates/engine/src").mkdir(parents=True)
            (root / "crates/engine/Cargo.toml").write_text('[package]\nname = "engine"\n')
            (root / "crates/engine/src/lib.rs").write_text('#[cfg(target_os = "macos")]\nfn mac_only() -> u32 { 1 }\npub fn shared() -> u32 { 1 }\n')
            git("add", "-A")
            git("commit", "-qm", "base")
            (root / "crates/engine/src/lib.rs").write_text('#[cfg(target_os = "macos")]\nfn mac_only() -> u32 { 2 }\npub fn shared() -> u32 { 1 }\n')
            git("add", "-A")
            git("commit", "-qm", "mac-cfg-edit")
            changes = self.planner.code_changes("HEAD^", ["crates/engine/src/lib.rs"])
            self.assertEqual(changes, {"crates/engine/src/lib.rs": {"macos"}})
            for platform in ("linux", "windows"):
                self.assertFalse(self.planner.package_depth(platform, ["crates/engine/src/lib.rs"], changes)["build"])
            (root / "crates/engine/src/lib.rs").write_text('#[cfg(target_os = "macos")]\nfn mac_only() -> u32 { 2 }\npub fn shared() -> u32 { 2 }\n')
            git("add", "-A")
            git("commit", "-qm", "shared-edit")
            shared_changes = self.planner.code_changes("HEAD^", ["crates/engine/src/lib.rs"])
            self.assertEqual(shared_changes, {})
            for platform in ("linux", "windows"):
                self.assertTrue(self.planner.package_depth(platform, ["crates/engine/src/lib.rs"], shared_changes)["build"])
            self.assertFalse(self.planner.base_commit_exists("0" * 40))
            self.assertTrue(self.planner.base_commit_exists("HEAD^"))

    def test_app_only_and_macos_only(self):
        scope = self.plan("crates/app/src/pane_macos.rs", "crates/app/swift/translate/Pane.swift")
        self.assertEqual(scope["crates"], ["app"])
        self.assertFalse(scope["full"])
        self.assertFalse(scope["run_linux_portable"])
        self.assertFalse(scope["macos_visual"])
        self.assertFalse(scope["macos_attached"])

    def test_a_macos_source_a_portable_test_or_build_script_reads_runs_linux_and_windows(self):
        for path in (
            "crates/engine/src/macos/bridge.mm",
            "crates/ui/tests/fixtures/WindowTreatmentView.swift",
            "engine/chromium/src/chrome/browser/ardia/ac_external_apps.mm",
            "engine/core/src/ardia/core/services/ac_probe.mm",
            "crates/app/src/webkit/page.rs",
            "crates/webkit/src/page/mod.rs",
        ):
            self.assertTrue(self.plan(path)["run_linux_portable"], path)
            self.assertTrue(self.plan(path, "crates/app/src/pane_macos.rs")["run_linux_portable"], path)
        for path in (
            "crates/engine/src/macos/pip/probe.mm",
            "crates/engine/src/macos/bridge.h.mm",
            "crates/ui/tests/fixtures/Other.swift",
            "engine/core/src/ardia/coreprobe.mm",
            "engine/chromium/src/chrome/browser/ardia/pip/Probe.swift",
            "engine/core/src/ardia/core/Probe.swift",
        ):
            self.assertFalse(self.plan(path)["run_linux_portable"], path)

    def test_every_read_on_every_platform_entry_names_macos_sources_that_still_exist(self):
        tracked = subprocess.run(
            ["git", "ls-files", "-z"], cwd=self.planner.ROOT, capture_output=True, check=True,
        ).stdout.decode().split("\0")
        for pattern in self.planner.READ_ON_EVERY_PLATFORM:
            named = [path for path in tracked if fnmatchcase(path, pattern)]
            self.assertTrue(
                any(self.planner.matches(path, self.planner.MAC_ONLY) for path in named),
                f"{pattern} still names a file MAC_ONLY would skip Linux and Windows for",
            )

    def test_no_rust_file_gpui_plan_calls_macos_only_builds_on_linux_or_windows(self):
        self.assertEqual(rust_files_built_off_macos(self.planner, gpui.REPO), [])

    def test_crate_roots_keep_only_listed_direct_and_directory_targets(self):
        with tempfile.TemporaryDirectory() as directory:
            crate = Path(directory)
            (crate / "Cargo.toml").write_text('[[test]]\npath = "custom.rs"\n')
            targets = {crate / "custom.rs"}
            for folder in ("tests", "benches", "examples", "src/bin"):
                targets.update({crate / folder / "one.rs", crate / folder / "two/main.rs"})
            helper = crate / "tests/two/helper.rs"
            for path in targets | {helper, crate / "tests/ignored.rs"}:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.touch()
            self.assertEqual(crate_roots(crate, targets | {helper}), sorted(targets))

    def test_macos_only_check_intersects_nested_conditional_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            src = root / "crates/a/src"
            src.mkdir(parents=True)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            (root / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/a"]\n')
            (src.parent / "Cargo.toml").write_text('[package]\nname = "a"\n')
            (src / "lib.rs").write_text('#[cfg_attr(unix, path = "posix.rs")] mod platform;\n')
            (src / "posix.rs").write_text(
                '#[cfg_attr(not(target_os = "linux"), path = "backend_macos.rs")] mod backend;\n'
                '#[cfg(windows)] mod impossible_macos;\n'
            )
            (src / "backend_macos.rs").touch()
            (src / "impossible_macos.rs").touch()
            self.assertEqual(rust_files_built_off_macos(self.planner, root), [
                "crates/a/src/impossible_macos.rs is reached from no crate root this check reads",
            ])

    def test_the_macos_only_check_follows_cfg_gates_paths_includes_and_platform_crates(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            files = {
                "Cargo.toml": '[workspace]\nmembers = ["crates/a", "crates/gone", "third_party/gpui/gpui_macos"]\n',
                "crates/a/Cargo.toml": '[package]\nname = "a"\n',
                "crates/a/src/lib.rs": "\n".join([
                    "#[cfg(target_os = \"macos\")]",
                    "mod gated_macos;",
                    "#[cfg(all(test, target_os = \"macos\"))]",
                    "#[path = \"probe_macos.rs\"]",
                    "mod probe;",
                    '#[cfg_attr(target_os = "macos", path = "conditional_macos.rs")]',
                    "mod conditional;",
                    "#[cfg(not (target_os = \"macos\"))]",
                    "mod leaked_macos;",
                    "#[cfg(all(target_os = \"macos\", not(feature = \"x\")))]",
                    "mod featured_macos;",
                    "#[cfg(not(not(target_os = \"macos\")))]",
                    "mod doubled_macos;",
                    "#[cfg(any(target_os = \"macos\", unix))]",
                    "mod unix_macos;",
                    "#[cfg(all(",
                    "    target_os = \"macos\",",
                    "    test,",
                    "))]",
                    "mod spread_macos;",
                    "pub mod webkit;",
                    "#[cfg(target_os = \"macos\")]",
                    "include!(\"included_macos.rs\");",
                    "#[path = \"../extra/up_macos.rs\"]",
                    "mod up;",
                    "#[cfg(target_os = \"macos\")]",
                    "mod platform {",
                    "    const BRACE: char = '}';",
                    "    mod backend_macos;",
                    "}",
                    "mod shared {",
                    "    mod open_macos;",
                    "}",
                    "mod multiline {",
                    "    const TEXT: &str = \"a\\",
                    "b\";",
                    "}",
                    "#[cfg(target_os = \"macos\")]",
                    "#[path = \"after_multiline_macos.rs\"]",
                    "mod after_multiline;",
                    "",
                ]),
                "crates/a/src/gated_macos.rs": "mod inner_macos;\n",
                "crates/a/src/gated_macos/inner_macos.rs": "",
                "crates/a/src/probe_macos.rs": "",
                "crates/a/src/conditional_macos.rs": "",
                "crates/a/src/conditional.rs": "",
                "crates/a/src/leaked_macos.rs": "",
                "crates/a/src/featured_macos.rs": "",
                "crates/a/src/doubled_macos.rs": "",
                "crates/a/src/unix_macos.rs": "",
                "crates/a/src/spread_macos.rs": "",
                "crates/a/src/included_macos.rs": "",
                "crates/a/src/platform/backend_macos.rs": "",
                "crates/a/src/shared/open_macos.rs": "",
                "crates/a/src/after_multiline_macos.rs": "",
                "crates/a/extra/up_macos.rs": "",
                "crates/a/src/webkit/mod.rs": "mod page;\n",
                "crates/a/src/webkit/page.rs": "include!(\"page_macos.rs\");\n",
                "crates/a/src/webkit/page_macos.rs": "",
                "crates/a/tests/macos_only/main.rs": "#![cfg(target_os = \"macos\")]\nmod hidden_macos;\n",
                "crates/a/tests/macos_only/hidden_macos.rs": "",
                "crates/a/src/orphan_macos.rs": "",
                "crates/gone/Cargo.toml": '[package]\nname = "gone"\n',
                "crates/gone/src/lib.rs": "mod gone_macos;\n",
                "crates/gone/src/gone_macos.rs": "",
                "crates/apart/Cargo.toml": '[package]\nname = "apart"\n',
                "crates/apart/src/lib.rs": "mod backend_macos;\n",
                "crates/apart/src/backend_macos.rs": "",
                "third_party/gpui/gpui_macos/Cargo.toml": '[package]\nname = "gpui_macos"\n\n[lib]\npath = "src/gpui_macos.rs"\n',
                "third_party/gpui/gpui_macos/src/gpui_macos.rs": "mod window_macos;\n",
                "third_party/gpui/gpui_macos/src/window_macos.rs": "",
            }
            for name, text in files.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            subprocess.run(["git", "add", "-A"], cwd=root, check=True)
            for name in ("crates/gone/Cargo.toml", "crates/gone/src/lib.rs", "crates/gone/src/gone_macos.rs"):
                (root / name).unlink()
            self.assertEqual(rust_files_built_off_macos(self.planner, root), [
                "crates/a/extra/up_macos.rs builds on Linux or Windows",
                "crates/a/src/leaked_macos.rs builds on Linux or Windows",
                "crates/a/src/orphan_macos.rs is reached from no crate root this check reads",
                "crates/a/src/shared/open_macos.rs builds on Linux or Windows",
                "crates/a/src/unix_macos.rs builds on Linux or Windows",
                "crates/a/src/webkit/page_macos.rs builds on Linux or Windows",
            ])

    def test_a_cfg_predicate_is_macos_only_when_every_way_it_holds_needs_macos(self):
        for condition, expected in (
            ('target_os = "macos"', True),
            ('all(test, target_os = "macos")', True),
            ('all(target_os = "macos", not(feature = "x"))', True),
            ('any(target_os = "macos", all(target_os = "macos", test))', True),
            ('not(not(target_os = "macos"))', True),
            ('not (target_os = "macos")', False),
            ('not(target_os = "macos")', False),
            ('any(target_os = "macos", unix)', False),
            ('all(not(target_os = "macos"), test)', False),
            ('target_os = "linux"', False),
            ('test', False),
            ('all(target_os = "macos"', False),
        ):
            self.assertEqual(self.planner.cfg_allowed_os(condition) == {"macos"}, expected, condition)

    def test_reverse_dependencies(self):
        self.assertEqual(self.plan("crates/ui/src/lib.rs")["crates"], ["app", "ui"])
        self.assertTrue(self.plan("crates/ui/src/lib.rs")["macos_visual"])
        self.assertEqual(len(self.plan("crates/state/src/lib.rs")["crates"]), 3)

    def test_refusal_dialog_body_keeps_the_attached_harness_jobs(self):
        for land in (False, True):
            entry = "crates/app/tests/refusal_dialog_attached.rs"
            body = "crates/app/tests/refusal_dialog/mod.rs"
            self.assertEqual(
                self.planner.plan(self.packages, [body], land=land),
                self.planner.plan(self.packages, [entry], land=land),
            )

    def test_nested_adapter_paths_resolve_from_the_selected_directory(self):
        sources = {
            "src/lib.rs": '#[cfg(target_os = "macos")]\n#[path = "drivers"]\nmod active { mod inner { mod probe; } }',
            "src/drivers/inner/probe.rs": 'include!("../../shared/mod.rs");',
            "src/shared/mod.rs": "mod child;",
            "src/shared/child.rs": "",
        }
        reached = self.planner.module_allowed_os("HEAD", "", list(sources), contents=sources)
        for path in list(sources)[1:]:
            self.assertEqual(reached.get(path), {"macos"}, path)

    def test_fake_engine_adapters_scope_to_their_own_platform(self):
        crate = "crates/app-host"
        harness = f"{crate}/tests/fake_engine"
        adapters = {f"{harness}/{os}.rs": {os} for os in ("linux", "windows")}
        paths = [f"{harness}/main.rs", f"{harness}/hosted.rs", f"{harness}/first_start.rs", f"{harness}/unsupported.rs", *adapters]
        sources = {path: (gpui.REPO / path).read_text() for path in paths}
        reached = self.planner.module_allowed_os("HEAD", crate, paths, contents=sources)
        for path, expected in adapters.items():
            self.assertEqual(reached.get(path), expected, path)

    def test_ardia_platform_os_modules_scope_to_their_own_platform(self):
        self.packages["crates/platform"] = {"name": "platform", "dependencies": []}
        flags = ("linux_portable", "linux_os", "macos", "macos_bundle", "windows_lint", "windows_tests")
        cases = (
            ("crates/platform/src/macos/mod.rs", {"macos"}, "none"),
            ("crates/platform/src/windows/mod.rs", {"windows_lint", "windows_tests"}, "focused"),
            ("crates/platform/src/linux/mod.rs", {"linux_portable", "linux_os"}, "none"),
            ("crates/platform/src/lib.rs", {"linux_portable"}, "none"),
        )
        for path, expected, win_tests in cases:
            with self.subTest(path=path):
                scope = self.plan(path)
                self.assertEqual(scope["crates"], ["platform"])
                self.assertFalse(scope["full"])
                self.assertEqual({flag for flag in flags if scope[f"run_{flag}"]}, expected)
                self.assertEqual(scope["windows_tests"], win_tests)

    def test_external_embeds_select_their_consumers_without_enabling_full_ci(self):
        self.packages["crates/omnibox"] = {"name": "omnibox", "dependencies": []}
        self.packages["crates/state"]["dependencies"].append(self.dependency("omnibox"))
        for path in ("spec/data/tlds.ts", "spec/data/bangList.json", "packaging/linux/rpm/ardia.repo"):
            scope = self.plan(path)
            self.assertFalse(scope["full"], path)
            self.assertIn("app", scope["crates"], path)

    def test_packaging_and_full_matrix(self):
        scope = self.plan("crates/app/resources/logo.icns")
        self.assertTrue(scope["run_linux_portable"])
        self.assertFalse(scope["run_macos_bundle"])
        self.assertTrue(self.planner.plan(self.packages, ["crates/app/resources/logo.icns"], land=True)["run_macos_bundle"])
        helper = self.plan("scripts/ci/rustup.sh")
        self.assertTrue(helper["full"])
        self.assertEqual(len(helper["crates"]), 3)
        self.assertTrue(helper["macos_attached"])
        for scope in (self.plan("Cargo.lock"), self.plan(full=True)):
            self.assertEqual(len(scope["crates"]), 3)
            self.assertTrue(scope["full"])
            self.assertTrue(scope["run_linux_portable"])
            self.assertTrue(scope["macos_attached"])

    def test_a_ready_shared_ui_change_lints_windows_without_running_windows_tests(self):
        shared = "crates/ui/src/lib.rs"
        self.assertFalse(self.plan(shared)["run_windows_lint"])
        ready = self.planner.plan(self.packages, [shared], land=True)
        self.assertTrue(ready["run_macos"] and ready["run_macos_lint"] and ready["run_windows_lint"])
        self.assertFalse(ready["run_windows_tests"])
        self.assertIn("ui", ready["windows_lint_crates_csv"].split(","))
        self.assertNotIn("ui", ready["windows_test_crates_csv"].split(","))
        self.assertFalse(self.planner.plan(self.packages, ["crates/ui/tests/shots/goldens/macos/new-tab.png"], land=True)["run_windows_lint"])

    def test_portable_macos_and_bundle_defer_on_drafts_while_mac_native_runs_immediately(self):
        for path in (
            "crates/app/src/pane_macos.rs",
            "crates/app/swift/Pane.swift",
            "third_party/gpui/gpui_macos/src/window.rs",
            "scripts/build/macos.sh",
        ):
            scope = self.plan(path)
            self.assertTrue(scope["run_macos"], path)
        for path in (
            "crates/engine/src/lib.rs",
            "crates/webkit/src/lib.rs",
            "third_party/gpui/gpui/src/app.rs",
            "third_party/gpui/gpui_platform/src/lib.rs",
        ):
            mac_cfg = self.planner.plan(self.packages, [path], changes={path: {"macos"}})
            self.assertTrue(mac_cfg["run_macos"], path)
            pr = self.plan(path)
            self.assertFalse(pr["run_macos"], path)
            land = self.planner.plan(self.packages, [path], land=True)
            self.assertTrue(land["run_macos"], path)
            full = self.planner.plan(self.packages, [path], full=True)
            self.assertTrue(full["run_macos"], path)
        for path in (
            "Cargo.lock",
            "crates/state/Cargo.toml",
            "crates/app/build.rs",
            "crates/app/swift/Pane.swift",
            "scripts/build/macos.sh",
            "scripts/lib/releases.sh",
        ):
            self.assertFalse(self.plan(path)["run_macos_bundle"], path)
            self.assertTrue(self.planner.plan(self.packages, [path], land=True)["run_macos_bundle"], path)
            self.assertTrue(self.planner.plan(self.packages, [path], full=True)["run_macos_bundle"], path)


class WindowsArchiveTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.target = self.root / "target" / "debug"
        target_env = patch.dict(os.environ, CARGO_TARGET_DIR=str(self.target.parent))
        target_env.start()
        self.addCleanup(target_env.stop)

    def put(self, relative, data=b"x"):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return path

    def message(self, reason, package_id, **fields):
        return json.dumps({"reason": reason, "package_id": package_id, **fields})

    def scratch_cargo(self, commands):
        offline = {"CARGO_TARGET_DIR": str(self.root / "target"), "CARGO_NET_OFFLINE": "true"}

        def cargo(command, show=False, *, env=None):
            if command[1] == "test":
                commands.append(command)
            if "--doc" in command:
                command = [*command, "--message-format=json-render-diagnostics"]
            output = subprocess.check_output(command, cwd=self.root, env={**(env or os.environ), **offline}, text=True)
            if show:
                print(output)
            return output

        cargo(["cargo", "generate-lockfile"])
        return cargo

    def feature_unifier(self, dependency):
        self.put("crates/test-features/Cargo.toml", (
            '[package]\nname="test-features"\nversion="0.1.0"\nedition="2021"\n'
            f'[features]\nharnesses=[]\n[dev-dependencies]\n{dependency}\n'
        ).encode())
        self.put("crates/test-features/examples/unify.rs", b'compile_error!("unused example");')

    def test_focused_macos_overrides_workspace_model_profiles_without_changing_test_inventory(self):
        models = ("state", "sync", "sync-merge")
        overrides = "".join(f"[profile.test.package.{name}]\nopt-level=2\n" for name in models)
        self.put("Cargo.toml", ('[workspace]\nresolver="2"\nmembers=["crates/*"]\n' + overrides).encode())
        for name in (*models, "gpui"):
            self.put(f"crates/{name}/Cargo.toml", (
                f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"\n'
            ).encode())
            self.put(f"crates/{name}/src/lib.rs", b"#[test] fn native() { assert!(cfg!(debug_assertions)); }")
        cargo = self.scratch_cargo([])
        with patch.dict(os.environ, CARGO_PROFILE_TEST_OPT_LEVEL="0", GPUI_TEST_EXTRA_CONFIG=""):
            for focused, level in ((False, "2"), (True, "0")):
                output = cargo(gpui.cargo_test_command(
                    ["--workspace", "--lib"], "--no-run", "--message-format=json", focused_macos=focused,
                ))
                profiles = {}
                for row in map(json.loads, output.splitlines()):
                    if row["reason"] != "compiler-artifact" or not row["profile"]["test"]:
                        continue
                    profiles[row["target"]["name"]] = row["profile"]["opt_level"]
                    self.assertTrue(row["profile"]["debug_assertions"])
                    self.assertEqual(gpui.list_libtests(Path(row["executable"]), self.root), ["native"])
                self.assertEqual(profiles, {"gpui": "1", "state": level, "sync": level, "sync_merge": level})

    def test_focused_cargo_reuses_dev_features_without_building_unselected_library_tests(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["crates/*"]\n')
        self.feature_unifier('shared = { path = "../shared", features = ["warm"] }')
        manifests = {
            "shared": '[features]\nwarm=[]',
            "gpui": '[dependencies]\nshared={path="../shared"}',
            "other": '[dev-dependencies]\nshared={path="../shared", features=["warm"]}',
            "app": '[dependencies]\ngpui={path="../gpui"}',
        }
        for name, deps in manifests.items():
            self.put(f"crates/{name}/Cargo.toml", (
                f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"\n{deps}\n'
            ).encode())
            self.put(f"crates/{name}/src/lib.rs", b"")
        cargo = self.scratch_cargo([])
        command = ["cargo", "test", "--locked", "--no-run", "--message-format=json"]
        cargo([*command, *gpui.package_flags(manifests), "--lib"])
        self.put("crates/gpui/src/lib.rs", b'#[cfg(test)] compile_error!("unused gpui test");')
        with patch.object(gpui, "capture", side_effect=cargo):
            workspace = gpui.workspace_packages()
        for platform in ("macos", "windows"):
            batches = list(gpui.focused_test_batches(
                workspace, ["app"], [], {"app": None}, platform=platform, root=self.root, unify_packages=manifests,
            ))
            self.assertEqual(len(batches), 1)
            batch, targets, _ = batches[0]
            output = cargo([*command, *gpui.package_flags(batch), *targets])
            artifacts = {r["target"]["name"]: r for r in map(json.loads, output.splitlines())
                         if r["reason"] == "compiler-artifact"}
            self.assertEqual(set(artifacts), {"app", "gpui", "shared"})
            self.assertTrue(artifacts["shared"]["fresh"])
            self.assertEqual(artifacts["shared"]["features"], ["warm"])
            self.assertEqual([name for name, row in artifacts.items() if row["profile"]["test"]], ["app"])

    def test_windows_focused_cache_seed_preserves_full_build_features_and_fresh_tests(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["crates/*"]\n')
        self.feature_unifier('shared = { path = "../shared", features = ["warm"] }')
        for name, deps in {
            "shared": '[features]\nwarm=[]',
            "gpui_windows": '[dependencies]\nshared={path="../shared"}',
            "other": '[dev-dependencies]\nshared={path="../shared", features=["warm"]}',
        }.items():
            self.put(f"crates/{name}/Cargo.toml", (
                f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"\n{deps}\n'
            ).encode())
            self.put(f"crates/{name}/src/lib.rs", b"#[test] fn runs() {}")
        cargo = self.scratch_cargo([])
        command = ["cargo", "test", "--locked", "--no-run", "--message-format=json", "--lib",
                   "-p", "gpui_windows", "-p", "other"]
        with patch.dict(os.environ, CARGO_INCREMENTAL="0", CARGO_PROFILE_TEST_DEBUG="0"), \
                patch.object(gpui, "capture", side_effect=cargo), patch.object(gpui, "pack_windows_tests", return_value=""), \
                patch.object(gpui, "windows_harnesses", return_value=[]), contextlib.redirect_stdout(io.StringIO()):
            cargo(command)
            for prune in (False, True):
                gpui.build_windows_tests(["gpui_windows"], self.root / "artifact", root=self.root,
                                         run_harnesses="focused", unify_packages=["other"], prune_stale=prune)
                artifacts = [row for row in map(json.loads, cargo(command).splitlines()) if row["reason"] == "compiler-artifact"]
                self.assertEqual({row["target"]["name"] for row in artifacts}, {"gpui_windows", "other", "shared"})
                self.assertEqual([row["target"]["name"] for row in artifacts if not row["fresh"]], [])

    def test_doctest_candidates_include_nested_docs_and_ambiguous_rust_sources(self):
        manifest = self.put("crates/demo/Cargo.toml", b'[package]\nname = "demo"\n')
        self.put("crates/demo/src/lib.rs", b"mod nested;")
        nested = self.put("crates/demo/src/nested.rs", b"/// Plain prose.\npub fn demo() {}")
        self.assertFalse(gpui.package_has_doctests("demo", self.root))
        for source in (
            "/// ```rust", "//! ```", "/**\n * ```\n */", "/*! ``` */", "//! ~~~", "///     assert!(true);",
            '#[doc = "```"]', '#![doc = include_str!("readme.md")]', '#[doc=include_bytes!("example")]',
            '#[cfg_attr(unix, doc = concat!("a", "b"))]', 'include!(concat!(env!("OUT_DIR"), "/generated.rs"));',
        ):
            with self.subTest(source=source):
                nested.write_text(source)
                self.assertTrue(gpui.package_has_doctests("demo", self.root))
        manifest.write_text('[lib]\ndoctest = false\n')
        self.assertFalse(gpui.package_has_doctests("demo", self.root))
        manifest.write_text('[lib]\npath = "custom.rs"\n')
        nested.unlink()
        self.put("crates/demo/custom.rs", b"//! ```")
        self.assertTrue(gpui.package_has_doctests("demo", self.root))
        self.assertTrue(gpui.package_has_doctests("gpui"))
        for package in ("app", "ui", "app-host", "shell", "gpui_platform", "gpui_windows"):
            self.assertFalse(gpui.package_has_doctests(package), package)

    def test_rustdoc_filter_handles_cargo_response_files_and_forwards_selected_packages(self):
        wrapper = self.root / ("filter.exe" if os.name == "nt" else "filter")
        subprocess.run(["rustc", "--edition=2021", Path(__file__).with_name("rustdoc.rs"), "-o", wrapper], check=True)
        args = self.put("args", b"--test\nmissing.rs\n")
        for package in ("gpui", "empty"):
            env = dict(os.environ, CARGO_PKG_NAME=package, GPUI_DOCTEST_PACKAGES="gpui", GPUI_RUSTDOC="rustdoc")
            for flags in (["--test", "missing.rs"], [f"@{args}"]):
                result = subprocess.run([wrapper, *flags], cwd=self.root, env=env, capture_output=True)
                self.assertEqual(result.returncode == 0, package == "empty", result.stderr)
            probe = subprocess.check_output([wrapper, "--version"], env=env)
            self.assertIn(b"rustdoc", probe)

    def test_pack_and_doctests_overlap_and_join_before_publishing_either_manifest(self):
        cases = [
            ("linux", None, failure) for failure in (None, "pack", "docs")
        ] + [
            ("linux", "/usr/bin/strip", failure) for failure in (None, "pack", "docs")
        ] + [
            ("windows", None, failure) for failure in (None, "pack", "docs")
        ]
        for platform, strip_bin, failure in cases:
            with self.subTest(platform=platform, strip_bin=strip_bin, failure=failure), contextlib.ExitStack() as stack:
                tag = "staged" if strip_bin else "plain"
                out = self.root / f"{platform}-{tag}-{failure}"
                manifest = out / "manifest.json"
                together = threading.Barrier(2, timeout=5)
                finished = []

                def meet(task):
                    together.wait()
                    self.assertFalse(manifest.exists())
                    finished.append(task)
                    if task == failure:
                        raise ValueError(task)

                def pack(*args, **kwargs):
                    if strip_bin:
                        self.assertIsNotNone(kwargs.get("stage"))
                    meet("pack")
                    return ""

                def docs(*args, **kwargs):
                    meet("docs")
                    return 89, 10

                stack.enter_context(patch.object(gpui, "build_all_tests", return_value=({}, [])))
                if platform == "linux":
                    stack.enter_context(patch.object(gpui, "strip_program", return_value=strip_bin))
                stack.enter_context(patch.object(gpui, f"pack_{platform}_tests", side_effect=pack))
                stack.enter_context(patch.object(gpui, "run_doctests", side_effect=docs))
                stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
                with self.assertRaisesRegex(ValueError, failure) if failure else contextlib.nullcontext():
                    getattr(gpui, f"build_{platform}_tests")(["gpui"], out, root=self.root)
                self.assertCountEqual(finished, ["pack", "docs"])
                self.assertEqual(manifest.exists(), failure is None)
                if not failure:
                    result = json.loads(manifest.read_text())
                    self.assertEqual((result["doctests"], result["ignored_doctests"]), (89, 10))

    def test_doctests_reuse_library_flags_and_only_run_selected_packages(self):
        self.feature_unifier('theme = { path = "../theme", features = ["test-hooks"] }')
        self.put("Cargo.toml", b'[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n')
        packages = ["gpui", "shell", "gpui_windows", "app"]
        for pkg in [*packages, "theme", "gpui_platform"]:
            manifest = f'[package]\nname = "{pkg}"\nversion = "0.1.0"\nedition = "2021"\n'
            if pkg == "gpui":
                manifest += '[dependencies]\ntheme = { path = "../theme" }\n'
            if pkg == "app":
                manifest += '[[test]]\nname = "refusal_dialog_attached"\nharness = false\n'
                self.put("crates/app/tests/refusal_dialog_attached.rs", b"fn main() {}")
                manifest += '[features]\nattached-harness = []\n'
            if pkg == "theme":
                manifest += '[features]\ntest-hooks = []\n'
            if pkg == "gpui_platform":
                manifest += '[features]\nx11 = []\n'
            self.put(f"crates/{pkg}/Cargo.toml", manifest.encode())
            self.put(f"crates/{pkg}/src/lib.rs", (
                '#[doc = "```\\nassert!(true);\\n```"]\n'
                f'pub fn {pkg.replace("-", "_")}() {{}}\n'
                '#[cfg(windows)] #[test] fn native() {}\n'
            ).encode())
        profile = {"CARGO_PROFILE_TEST_OPT_LEVEL": "0", "GPUI_TEST_EXTRA_CONFIG": "profile.test.package.theme.opt-level=1"}
        for mode, portable, expected in (
            ("focused", [], {"gpui_windows"}),
            ("mixed", ["gpui"], {"gpui", "gpui_windows"}),
            ("all", [], set(packages)),
            ("linux", [], {"gpui", "shell", "app"}),
        ):
            commands = []
            output = io.StringIO()
            out = self.root / mode
            with self.subTest(mode=mode), patch.dict(os.environ, profile), contextlib.redirect_stdout(output), \
                    patch.object(gpui, "capture", side_effect=self.scratch_cargo(commands)), \
                    patch.object(gpui, "WINDOWS_HARNESSES", (("app", "refusal_dialog_attached"),)), \
                    patch.object(gpui, "strip_program", return_value=None), \
                    patch.object(gpui, "pack_windows_tests", return_value=""), patch.object(gpui, "pack_linux_tests", return_value=""):
                if mode == "linux":
                    gpui.build_linux_tests(sorted(expected), out, root=self.root, unify_packages=["theme", "gpui_platform"])
                else:
                    gpui.build_windows_tests(packages, out, root=self.root, run_harnesses=mode,
                                             portable_packages=portable, unify_packages=["theme"])
                self.assertEqual(json.loads((out / "manifest.json").read_text())["doctests"], len(expected))
                self.assertCountEqual(re.findall(r" - (\w+) \(line ", output.getvalue()), [pkg.replace("-", "_") for pkg in expected])
                build, docs = commands
                self.assertIn("--no-run", build)
                self.assertIn("--doc", docs)
                self.assertIn("app/attached-harness", docs)
                self.assertIn("theme/test-hooks" if mode == "linux" else "test-features", docs)
                self.assertIn("profile.test.package.gpui.opt-level=1", docs)
                self.assertIn(profile["GPUI_TEST_EXTRA_CONFIG"], docs)
                if mode == "linux":
                    self.assertIn("gpui_platform/x11", docs)
                shared = build[:build.index("--lib")]
                shared.remove("--no-run")
                shared.remove("--message-format=json-render-diagnostics")
                self.assertEqual(shared, [arg for arg in docs if arg not in ("--no-fail-fast", "--doc")])
                messages = [json.loads(line) for line in output.getvalue().splitlines() if line.startswith("{")]
                self.assertEqual([msg["fresh"] for msg in messages if msg.get("target", {}).get("name") == "theme"], [True])

    def test_focused_windows_builds_the_mixed_app_scope_in_one_cargo_batch(self):
        workspace = gpui.workspace_packages()
        packages = [
            "app", "app-host", "import-readers", "sync", "ui", "webkit", "gpui_windows",
        ]
        harnesses = gpui.windows_harnesses("focused", packages)
        selectors = gpui.focused_selectors(packages, "windows", {"gpui_windows"})
        batches = list(gpui.focused_test_batches(
            workspace, packages, harnesses, selectors, platform="windows", unify_packages=set(workspace),
        ))
        self.assertEqual(batches, [(set(packages) | {"test-features"}, [
            "--lib", "--test", "fake_engine", "--test", "focused_attached_windows", "--test", "integration",
            "--test", "refusal_dialog_attached",
        ], list(gpui.WINDOWS_HARNESSES))])
        sources = [
            Path(target["src_path"]).resolve()
            for pkg, name in (gpui.WINDOWS_ATTACHED, gpui.WINDOWS_FOCUSED_ATTACHED)
            for target in workspace[pkg]["targets"] if target["name"] == name
        ]
        self.assertEqual(len(sources), 2)
        self.assertEqual(sources[0], sources[1])
        self.assertNotEqual(gpui.WINDOWS_ATTACHED[1], gpui.WINDOWS_FOCUSED_ATTACHED[1])

    def test_focused_windows_cargo_builds_only_selected_targets_and_packs_the_shard_scope(self):
        self.put("Cargo.toml", b'[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n')
        packages = ["app", "app-host", "gpui_windows", "win-bin", "portable"]
        extra = ["cache-lib", "unused"]
        self.feature_unifier('cache-lib = { path = "../cache-lib" }')
        unifier = self.root / "crates/test-features/Cargo.toml"
        unifier.write_text(unifier.read_text().replace("harnesses=[]", 'harnesses=[]\nfocused-windows=["harnesses"]') + (
            '[[test]]\nname="focused_attached_windows"\nharness=false\nrequired-features=["focused-windows"]\n'
            'path="../gpui_platform/tests/attached_windows.rs"\n'
        ))
        harnesses = gpui.windows_harnesses("focused", packages)
        selected = b'#[cfg(windows)]\n#[test]\nfn native() {}\n'
        unwanted = b'compile_error!("unselected target");\n'
        for pkg in packages + extra + ["gpui_platform"]:
            manifest = f'[package]\nname = "{pkg}"\nversion = "0.1.0"\nedition = "2021"\n'
            for owner, name in harnesses:
                if owner == pkg:
                    manifest += f'[[test]]\nname = "{name}"\nharness = false\n'
                    self.put(f"crates/{pkg}/tests/{name}.rs", b"fn main() {}\n")
            if pkg == "gpui_windows":
                manifest += '[lib]\ndoctest = false\n'
            if pkg == "app":
                manifest += '[features]\nattached-harness = []\n[[test]]\nname = "foreign"\nharness = false\n'
                self.put("crates/app/tests/foreign.rs", selected + unwanted)
                self.put("crates/app/tests/integration.rs", selected)
                self.put("crates/app/tests/portable.rs", unwanted)
            if pkg == "win-bin":
                manifest += '[[bin]]\nname = "win_bin"\npath = "src/main.rs"\n'
                self.put("crates/win-bin/src/main.rs", selected + b"fn main() {}\n")
            else:
                source = selected if pkg in ("app", "cache-lib") else b""
                if pkg == "portable":
                    source = b'#[cfg(windows)] mod platform { fn stub() {} }\n#[test] fn portable() {}\n'
                if pkg in extra or pkg == "gpui_platform":
                    source += b'#[cfg(test)] compile_error!("unused library test");'
                self.put(f"crates/{pkg}/src/lib.rs", source)
            self.put(f"crates/{pkg}/Cargo.toml", manifest.encode())
        self.put("crates/gpui_windows/tests/backend.rs", b"#[test] fn backend() {}\n")
        self.put("crates/cache-lib/tests/integration.rs", b"#[test] fn portable() {}")
        self.put("crates/unused/tests/only_unified.rs", selected + unwanted)
        commands = []
        cargo = self.scratch_cargo(commands)
        out = self.root / "artifact"
        with patch.object(gpui, "capture", side_effect=cargo), \
                patch.object(gpui, "prune_stale_artifacts") as prune, \
                patch.object(gpui, "pack_windows_tests", return_value="") as pack, \
                patch.object(gpui, "unpack_test_archive"), contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(packages, out, run_harnesses="focused", root=self.root,
                                     unify_packages=extra, prune_stale=True)
            executables, standard, _ = gpui.load_windows_tests(
                out, packages, harnesses, root=self.root, require_doctests=False,
            )
        self.assertEqual(len(commands), 1)
        command = commands[0]
        self.assertIn("--lib", command)
        self.assertIn("app/attached-harness", command)
        self.assertIn("test-features/focused-windows", command)
        self.assertEqual({command[i + 1] for i, flag in enumerate(command) if flag == "-p"}, {
            "test-features", "app", "app-host", "gpui_windows", "win-bin",
        })
        self.assertEqual(executables[("gpui_platform", "attached_windows")][1], self.root / "crates/gpui_platform")
        self.assertEqual({entry[:3] for entry in standard}, {
            ("gpui_windows", "gpui_windows", ("lib",)), ("gpui_windows", "backend", ("test",)),
            ("app", "app", ("lib",)), ("app", "integration", ("test",)),
            ("win-bin", "win_bin", ("bin",)),
        })
        self.assertTrue(gpui.gpui_windows_lib(standard)[0].is_file())
        self.assertTrue(set(harnesses) <= executables.keys())
        packed = {entry[3] for entry in standard} | {exe for exe, _ in executables.values()}
        self.assertEqual(set(pack.call_args.args[0]), packed)
        prune.assert_called_once()
        self.assertEqual(prune.call_args.kwargs["focused_packages"], set(packages + ["gpui_platform"]))
        self.assertTrue(any(path.suffix == ".rlib" for path in prune.call_args.args[0]))
        self.assertTrue(packed <= prune.call_args.args[0])

    def test_mixed_windows_build_keeps_uncovered_targets_and_doctests_and_checks_archive_scope(self):
        self.put("Cargo.toml", b'[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n')
        packages = ["covered", "uncovered"]
        for pkg in packages:
            manifest = f'[package]\nname = "{pkg}"\nversion = "0.1.0"\nedition = "2021"\n'
            source = b'#[cfg(windows)] #[test] fn native() {}'
            if pkg == "uncovered":
                source = b'#[cfg(windows)] mod platform { fn stub() {} }\n#[test] fn portable() {}'
                manifest += '[features]\npreview = []\n[[bin]]\nname = "preview"\nrequired-features = ["preview"]\n'
                self.put("crates/uncovered/src/bin/preview.rs", b'compile_error!("optional binary");')
                self.put("crates/uncovered/tests/portable.rs", b'#[test] fn portable() {}')
            else:
                self.put("crates/covered/tests/skipped.rs", b'compile_error!("already covered");')
            self.put(f"crates/{pkg}/src/lib.rs", source)
            self.put(f"crates/{pkg}/Cargo.toml", manifest.encode())
        commands = []
        out = self.root / "artifact"
        with patch.object(gpui, "capture", side_effect=self.scratch_cargo(commands)), \
                patch.object(gpui, "windows_harnesses", return_value=[]), \
                patch.object(gpui, "pack_windows_tests", return_value=""), patch.object(gpui, "unpack_test_archive"), \
                patch.object(gpui, "prune_stale_artifacts") as prune, \
                patch.object(gpui, "run_doctests", return_value=(3, 1)) as docs, contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(packages, out, run_harnesses="mixed", portable_packages=["uncovered"], root=self.root,
                                     prune_stale=True)
            self.assertEqual(prune.call_args.kwargs["focused_packages"], set(packages))
            self.assertFalse(prune.call_args.kwargs["complete_graph"])
            docs.assert_called_once_with(gpui.package_flags(packages), {"uncovered"}, root=self.root)
            _, standard, counted = gpui.load_windows_tests(out, packages, [], self.root, portable_packages=["uncovered"])
            with self.assertRaisesRegex(ValueError, "disagree on portable crates"):
                gpui.load_windows_tests(out, packages, [], self.root, portable_packages=["covered"])
            with self.assertRaisesRegex(ValueError, "nonempty subset"):
                gpui.build_windows_tests(packages, out, run_harnesses="mixed", root=self.root)
        self.assertEqual(len(commands), 1)
        self.assertEqual(counted, (3, 1))
        self.assertCountEqual([row[:2] for row in standard],
                              [("covered", "covered"), ("uncovered", "uncovered"), ("uncovered", "portable")])

    def test_focused_windows_coalesces_portable_collisions_without_packing_them(self):
        packages = ["a", "b", "c"]
        self.put("Cargo.toml", b'[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n')
        selected = b'#[cfg(windows)]\n#[test]\nfn native() {}'
        for pkg in packages:
            self.put(f"crates/{pkg}/Cargo.toml", f'[package]\nname = "{pkg}"\nversion = "0.1.0"\nedition = "2021"'.encode())
        self.put("crates/a/src/lib.rs", selected)
        self.put("crates/a/tests/integration.rs", b"#[test] fn portable() {}")
        self.put("crates/b/tests/integration.rs", selected)
        self.put("crates/c/tests/win_only.rs", selected)
        commands = []
        cargo = self.scratch_cargo(commands)
        out = self.root / "artifact"
        with patch.object(gpui, "capture", side_effect=cargo), patch.object(gpui, "windows_harnesses", return_value=[]), \
                patch.object(gpui, "pack_windows_tests", return_value="") as pack, contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(packages, out, run_harnesses="focused", root=self.root)
        self.assertEqual(len(commands), 1)
        command = commands[0]
        self.assertEqual(command[command.index("-p"):], [
            "-p", "a", "-p", "b", "-p", "c", "--lib", "--test", "integration", "--test", "win_only",
        ])
        manifest = json.loads((out / gpui.WINDOWS_TESTS_MANIFEST).read_text())
        self.assertEqual({tuple(row[:2]) for row in manifest["standard"]}, {("a", "a"), ("b", "integration"), ("c", "win_only")})
        self.assertNotIn(["a", "integration"], [row[:2] for row in manifest["executables"]])
        self.assertEqual(set(pack.call_args.args[0]), {self.root / row[3] for row in manifest["standard"]})

    def test_focused_batches_split_only_unsafe_collisions(self):
        self.put("crates/custom/Cargo.toml", b'[[test]]\nname = "integration"\nharness = false\n')
        workspace = {}
        selectors = {}
        for pkg in ("custom", "foreign", "portable", "owner"):
            src = "tests/other_macos.rs" if pkg == "foreign" else "tests/integration.rs"
            crate = self.root / "crates" / pkg
            workspace[pkg] = {
                "manifest_path": str(crate / "Cargo.toml"),
                "targets": [
                    {"name": pkg, "kind": ["lib"]},
                    {"name": "integration", "kind": ["test"], "src_path": str(crate / src)},
                ],
            }
            selectors[pkg] = {pkg: ({""}, set())}
        selectors["owner"]["integration"] = ({""}, set())
        with patch.object(gpui, "workspace_packages", return_value=workspace), \
                patch.object(gpui, "focused_selectors", return_value=selectors), \
                patch.object(gpui, "build_all_tests", return_value=({}, [])) as build:
            gpui.build_focused_windows_tests(list(workspace), [], root=self.root)
        self.assertEqual([(call.args[0], call.kwargs["target_flags"]) for call in build.call_args_list], [
            (gpui.package_flags(workspace), ["--lib"]),
            (gpui.package_flags(["owner", "portable"]), ["--test", "integration"]),
        ])

    def test_nonfocused_windows_keeps_one_full_cargo_build_and_doctests(self):
        for mode in ("all", "platform"):
            with self.subTest(mode=mode), patch.object(gpui, "workspace_manifest_names", return_value={}), \
                    patch.object(gpui, "capture", return_value="") as cargo, \
                    patch.object(gpui, "pack_windows_tests", return_value=""), \
                    patch.object(gpui, "run_doctests", return_value=(3, 0)) as docs, \
                    patch.object(gpui, "prune_stale_artifacts") as prune, \
                    patch.object(gpui, "windows_harnesses", return_value=[]), contextlib.redirect_stdout(io.StringIO()):
                gpui.build_windows_tests(["theme"], self.root / mode, root=self.root, run_harnesses=mode, prune_stale=True)
                self.assertEqual(prune.call_args.kwargs["focused_packages"], {"theme"} if mode == "all" else set())
                cargo.assert_called_once()
                self.assertEqual(cargo.call_args.args[0][-3:], ["--lib", "--bins", "--tests"])
                docs.assert_called_once_with(gpui.package_flags(["theme"]), {"theme"}, root=self.root)

    def test_the_test_build_collects_what_the_shards_run_and_nothing_built_only_for_compiling(self):
        local = f"path+file:///{self.root.as_posix()}/crates/app-host#0.3.0"
        registry = "registry+https://github.com/rust-lang/crates.io-index#serde_derive@1.0.0"
        manifest = self.root / "crates" / "app-host" / "Cargo.toml"
        app_test = self.target / "deps" / "ardia_app_host-1.exe"
        harness = self.target / "deps" / "fake_engine-2.exe"
        binary = self.target / "app-host.exe"
        library = self.target / "ardia_app_host.dll"
        out_dir = self.target / "build" / "app-host-3" / "out"
        lines = [
            self.message("build-script-executed", local, out_dir=str(out_dir)),
            self.message("build-script-executed", registry, out_dir=str(self.target / "build" / "serde-9" / "out")),
            self.message("compiler-artifact", local, manifest_path=str(manifest), executable=str(app_test),
                         profile={"test": True}, target={"name": "ardia_app_host", "kind": ["lib", "cdylib"]},
                         filenames=[str(app_test)]),
            self.message("compiler-artifact", local, manifest_path=str(manifest), executable=str(harness),
                         profile={"test": True}, target={"name": "fake_engine", "kind": ["test"]}, filenames=[str(harness)]),
            self.message("compiler-artifact", local, manifest_path=str(manifest), executable=str(binary),
                         profile={"test": False}, target={"name": "app-host", "kind": ["bin"]}, filenames=[str(binary)]),
            self.message("compiler-artifact", local, manifest_path=str(manifest), executable=None,
                         profile={"test": False}, target={"name": "ardia_app_host", "kind": ["lib", "cdylib"]},
                         filenames=[str(library), str(library) + ".lib", str(self.target / "deps" / "libardia_app_host.rlib")]),
            self.message("compiler-artifact", f"path+file:///{self.root.as_posix()}/crates/macros#0.1.0",
                         manifest_path=str(manifest), executable=None, profile={"test": False},
                         target={"name": "macros", "kind": ["proc-macro"]}, filenames=[str(self.target / "deps" / "macros-4.dll")]),
            self.message("compiler-artifact", registry, manifest_path=str(self.root / "registry" / "serde" / "Cargo.toml"),
                         executable=str(self.target / "deps" / "serde-5.exe"),
                         profile={"test": True}, target={"name": "serde", "kind": ["lib"]}, filenames=[]),
        ]
        runtime = set()
        with patch.object(gpui, "capture", return_value="\n".join(lines)), \
                patch.object(gpui, "workspace_manifest_names", return_value={manifest.resolve(): "app-host"}), \
                contextlib.redirect_stdout(io.StringIO()):
            executables, standard = gpui.build_all_tests(["-p", "app-host"], [("app-host", "fake_engine")], runtime=runtime)
        self.assertEqual(runtime, {out_dir, app_test, harness, binary, library})
        self.assertEqual(executables[("app-host", "fake_engine")][0], harness)
        self.assertEqual([entry[1] for entry in standard], ["ardia_app_host", "fake_engine"])
        with patch.object(gpui, "capture", return_value="\n".join(lines)), \
                patch.object(gpui, "workspace_manifest_names", return_value={manifest.resolve(): "app-host"}), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(gpui.build_all_tests(["-p", "app-host"])[1], standard, "macOS and Linux collect nothing extra")

    def test_runtime_files_expand_build_script_folders_and_refuse_what_the_build_never_wrote(self):
        out_dir = self.target / "build" / "gpui_windows-1" / "out"
        shader = self.put("target/debug/build/gpui_windows-1/out/rounded_clip_shaders.hlsl")
        nested = self.put("target/debug/build/gpui_windows-1/out/inner/bytes.rs")
        exe = self.put("target/debug/deps/gpui_windows-2.exe")
        self.assertEqual(gpui.runtime_files({out_dir, exe}), sorted([shader, nested, exe]))
        with self.assertRaisesRegex(ValueError, "which doesn't exist"):
            gpui.runtime_files({self.target / "deps" / "gone.exe"})
        with self.assertRaisesRegex(ValueError, "outside"):
            gpui.repo_relative(Path(tempfile.gettempdir()).resolve().parent, self.root)

    def built(self, harnesses):
        app = self.put("target/debug/deps/app-1.exe", b"app" * 1000)
        windows = self.put("target/debug/deps/gpui_windows-2.exe", b"win" * 1000)
        shader = self.put("target/debug/build/gpui_windows-3/out/rounded_clip_shaders.hlsl", b"hlsl")
        library = self.put("target/debug/ardia_app_host.dll", b"dll")
        executables = {pair: (self.put(f"target/debug/deps/{pair[1]}-9.exe"), self.root / "crates" / pair[0]) for pair in harnesses}
        standard = [
            ("app", "app", ("lib",), app, self.root / "crates" / "app"),
            ("gpui_windows", "gpui_windows", ("lib",), windows, self.root / "third_party" / "gpui" / "gpui_windows"),
        ]

        def build(flags, expected=(), *, runtime=None, **options):
            runtime.update({shader.parent, library})
            return executables, standard

        return build, [app, windows, shader, library, *(exe for exe, _ in executables.values())]

    def test_pack_windows_tests_uses_fast_zstd_level_one(self):
        with patch.object(gpui, "pipe") as piped, patch.object(gpui, "zstd_program", return_value="zstd"):
            sample = self.put("target/debug/sample.bin", b"z")
            archive = self.root / "out.tar.zst"
            archive.write_bytes(b"z")
            gpui.pack_windows_tests([sample], archive, self.root)
        self.assertIn("-1", piped.call_args.args[1])
        self.assertIn("-T0", piped.call_args.args[1])
        self.assertIn("--long=27", piped.call_args.args[1])

    def test_linux_archive_uses_fast_zstd_level_one_and_matching_window_when_packing_and_unpacking(self):
        with patch.object(gpui, "pipe") as piped, patch.object(gpui, "zstd_program", return_value="zstd"):
            sample = self.put("target/debug/sample.bin", b"z")
            archive = self.root / "linux-tests.tar.zst"
            archive.write_bytes(b"z")
            gpui.pack_linux_tests([sample], archive, self.root)
        self.assertIn("-1", piped.call_args.args[1])
        self.assertNotIn("-6", piped.call_args.args[1])
        self.assertIn("-T0", piped.call_args.args[1])
        self.assertIn("--long=27", piped.call_args.args[1])
        (self.root / gpui.LINUX_TESTS_MANIFEST).write_text(json.dumps({
            "packages": [], "harnesses": [], "executables": [], "standard": [], "doctests": 0, "ignored_doctests": 0,
        }))
        with patch.object(gpui, "pipe") as unpack, patch.object(gpui, "zstd_program", return_value="zstd"):
            gpui.load_linux_tests(self.root, [], [])
        self.assertIn("--long=27", unpack.call_args.args[0])

    def test_pack_linux_tests_strips_unneeded_elf_symbols_without_mutating_originals(self):
        elf_ok = self.put("target/debug/deps/app-1", b"\x7fELForiginal-debug-payload")
        elf_fail = self.put("target/debug/deps/broken-2", b"\x7fELFbroken-payload")
        plain = self.put("target/debug/deps/readme.txt", b"plain-text")
        elf_ok.chmod(0o755)
        elf_fail.chmod(0o755)
        archive = self.root / "out" / "linux-tests.tar.zst"
        strip_calls = []
        staged_contents = {}
        stripped = threading.Event()

        def fake_run(cmd, **kwargs):
            strip_calls.append(cmd)
            src = Path(cmd[-1])
            dest = Path(cmd[cmd.index("-o") + 1])
            if src == elf_ok:
                dest.write_bytes(b"\x7fELFstripped")
                stripped.set()
                return subprocess.CompletedProcess(cmd, 0)
            dest.write_bytes(b"partial")
            return subprocess.CompletedProcess(cmd, 1)

        def fake_pipe(producer, consumer, *, cwd):
            for rel in ("target/debug/deps/app-1", "target/debug/deps/broken-2", "target/debug/deps/readme.txt"):
                staged_contents[rel] = (Path(cwd) / rel).read_bytes()
            archive.write_bytes(b"zst")

        with patch.object(gpui.sys, "platform", "linux"), \
                patch.object(gpui.shutil, "which", return_value="/usr/bin/strip"), \
                patch.object(gpui, "zstd_program", return_value="zstd"), \
                patch.object(gpui.subprocess, "run", side_effect=fake_run), \
                patch.object(gpui, "pipe", side_effect=fake_pipe):
            archive.parent.mkdir()
            with gpui.linux_staging(archive.parent, self.root, {"app"}) as (linked, pack, _):
                linked(("app", "test"), (elf_ok, self.root), ("lib",))
                linked(("app", "test"), (elf_ok, self.root), ("lib",))
                linked(("other", "test"), (self.root / "absent", self.root), ("lib",))
                self.assertTrue(stripped.wait(5))
                pack([elf_ok, elf_fail, plain], archive, self.root)
            self.assertEqual(list(archive.parent.iterdir()), [archive])

        self.assertEqual(len(strip_calls), 2)
        self.assertTrue(all(call[1] == "--strip-unneeded" for call in strip_calls))
        self.assertEqual(staged_contents["target/debug/deps/app-1"], b"\x7fELFstripped")
        self.assertEqual(staged_contents["target/debug/deps/broken-2"], b"\x7fELFbroken-payload")
        self.assertEqual(staged_contents["target/debug/deps/readme.txt"], b"plain-text")
        self.assertEqual(elf_ok.read_bytes(), b"\x7fELForiginal-debug-payload")
        self.assertEqual(elf_fail.read_bytes(), b"\x7fELFbroken-payload")

        for non_linux in ("darwin", "win32"):
            with patch.object(gpui.sys, "platform", non_linux), \
                    patch.object(gpui.shutil, "which", return_value="/usr/bin/strip"):
                self.assertIsNone(gpui.strip_program())

    def test_linux_and_windows_builds_omit_unused_foreign_custom_harnesses_from_archives(self):
        crate_dir = self.root / "crates" / "app"
        crate_dir.mkdir(parents=True)
        (crate_dir / "Cargo.toml").write_text(
            '[package]\nname = "app"\n'
            '[[test]]\nname = "mac_only"\nharness = false\n'
            '[[test]]\nname = "refusal_dialog_attached"\nharness = false\n',
            encoding="utf-8",
        )
        lib_bin = self.put("target/debug/deps/app-1111111111111111", b"lib")
        active_bin = self.put("target/debug/deps/refusal_dialog_attached-2222222222222222", b"active")
        foreign_bin = self.put("target/debug/deps/mac_only-3333333333333333", b"foreign")
        app_bin = self.put("target/debug/ardia.exe", b"bin")

        def fake_build(flags, expected_harnesses=(), *, runtime=None, **kwargs):
            if runtime is not None:
                runtime.update({lib_bin, active_bin, foreign_bin, app_bin})
            return (
                {
                    ("app", "refusal_dialog_attached"): (active_bin, crate_dir),
                    ("app", "mac_only"): (foreign_bin, crate_dir),
                },
                [
                    ("app", "app", ("lib",), lib_bin, crate_dir),
                    ("app", "refusal_dialog_attached", ("test",), active_bin, crate_dir),
                    ("app", "mac_only", ("test",), foreign_bin, crate_dir),
                ],
            )

        linux_packed = []
        win_packed = []

        def record_pack(bucket):
            def inner(files, archive, root, **kwargs):
                bucket.extend(files)
                archive.write_bytes(b"zst")
                return ""
            return inner

        with patch.object(gpui, "build_all_tests", side_effect=fake_build), \
                patch.object(gpui, "pack_linux_tests", side_effect=record_pack(linux_packed)), \
                patch.object(gpui, "run_doctests", return_value=(91, 10)) as doctests, \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_linux_tests(["app"], self.root / "linux-out", run_harnesses=True, root=self.root)
        self.assertEqual(set(linux_packed), {lib_bin, active_bin, app_bin})
        self.assertNotIn(foreign_bin, linux_packed)
        linux_manifest = json.loads((self.root / "linux-out" / gpui.LINUX_TESTS_MANIFEST).read_text())
        self.assertEqual([entry[1] for entry in linux_manifest["standard"]], ["app"])
        doctests.assert_called_once()
        self.assertEqual(doctests.call_args.args[1], ["app"])
        self.assertEqual((linux_manifest["doctests"], linux_manifest["ignored_doctests"]), (91, 10))

        with patch.object(gpui, "build_focused_windows_tests", side_effect=lambda *a, **kw: (*fake_build(*a, **kw), [])), \
                patch.object(gpui, "pack_windows_tests", side_effect=record_pack(win_packed)), \
                patch.object(gpui, "run_doctests", return_value=(0, 0)), \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(["app"], self.root / "win-out", run_harnesses="focused", root=self.root)
        self.assertEqual(set(win_packed), {lib_bin, active_bin})
        self.assertTrue(app_bin.is_file())
        self.assertNotIn(foreign_bin, win_packed)
        win_manifest = json.loads((self.root / "win-out" / gpui.WINDOWS_TESTS_MANIFEST).read_text())
        self.assertEqual([entry[1] for entry in win_manifest["standard"]], ["app"])
        self.assertEqual([entry[1] for entry in win_manifest["executables"]], ["refusal_dialog_attached"])

    @unittest.skipUnless(gpui.shutil.which("zstd") and gpui.shutil.which("tar"), "needs tar and zstd")
    def test_a_shard_unpacks_the_one_build_where_it_was_built_and_runs_it_without_compiling(self):
        harnesses = list(gpui.WINDOWS_HARNESSES)
        build, files = self.built(harnesses)
        packed = self.root / "artifact"
        def doctests(flags, packages, *, root):
            self.assertFalse((packed / gpui.WINDOWS_TESTS_MANIFEST).exists())
            return 89, 10

        with patch.object(gpui, "build_all_tests", side_effect=build) as compiled, \
                patch.object(gpui, "run_doctests", side_effect=doctests), \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(["app", "gpui_windows"], packed, run_harnesses="all", root=self.root)
        self.assertEqual(compiled.call_count, 1)
        self.assertTrue((packed / gpui.WINDOWS_TESTS_ARCHIVE).is_file())
        self.assertIn("runtime", compiled.call_args.kwargs)
        manifest = json.loads((packed / gpui.WINDOWS_TESTS_MANIFEST).read_text())
        self.assertEqual(manifest["root"], str(self.root))
        self.assertEqual((manifest["doctests"], manifest["ignored_doctests"]), (89, 10))
        self.assertEqual(manifest["harnesses"], [f"{pkg}/{target}" for pkg, target in harnesses])
        self.assertTrue(all(not Path(entry[3]).is_absolute() for entry in manifest["standard"]))
        contents = {path: path.read_bytes() for path in files}
        gpui.shutil.rmtree(self.root / "target")
        executables, standard, doctests = gpui.load_windows_tests(packed, ["gpui_windows", "app"], harnesses, root=self.root)
        self.assertEqual({path: path.read_bytes() for path in files}, contents)
        self.assertEqual(doctests, (89, 10))
        self.assertEqual(standard[1][:3], ("gpui_windows", "gpui_windows", ("lib",)))
        self.assertEqual(standard[1][3], self.root / "target/debug/deps/gpui_windows-2.exe")
        self.assertEqual(set(executables), set(harnesses))
        with self.assertRaisesRegex(ValueError, "this shard tests"):
            gpui.load_windows_tests(packed, ["app"], harnesses, root=self.root)
        with self.assertRaisesRegex(ValueError, "this shard tests"):
            gpui.load_windows_tests(packed, ["app", "gpui_windows"], list(gpui.WINDOWS_PLATFORM_HARNESSES), root=self.root)
        with self.assertRaisesRegex(ValueError, "compiled-in paths are wrong here"):
            gpui.load_windows_tests(packed, ["app", "gpui_windows"], harnesses, root=self.root / "elsewhere")
        with tempfile.TemporaryDirectory(prefix="gpui-windows-alias-") as alias_dir:
            alias = Path(alias_dir) / "mapped-root"
            alias.symlink_to(self.root, target_is_directory=True)
            gpui.load_windows_tests(packed, ["gpui_windows", "app"], harnesses, root=alias)
        focused_dir = self.root / "focused-artifact"
        focused_harnesses = list(gpui.WINDOWS_PLATFORM_HARNESSES)
        focused_build, _ = self.built(focused_harnesses)
        with patch.object(gpui, "build_focused_windows_tests", side_effect=lambda *a, **kw: (*focused_build(*a, **kw), [])), \
                patch.object(gpui, "run_doctests") as focused_doctests, \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(["gpui_windows"], focused_dir, run_harnesses="focused", root=self.root)
        focused_doctests.assert_not_called()
        with self.assertRaisesRegex(ValueError, "skipped doctests"):
            gpui.load_windows_tests(focused_dir, ["gpui_windows"], focused_harnesses, root=self.root, require_doctests=True)
        gpui.load_windows_tests(focused_dir, ["gpui_windows"], focused_harnesses, root=self.root, require_doctests=False)

    def test_the_archive_run_reports_the_build_doctests_and_runs_the_gpui_windows_checks_where_asked(self):
        standard = [("gpui_windows", "gpui_windows", ("lib",), Path("w.exe"), self.root)]
        jobs = [gpui.LibtestJob("gpui_windows", "gpui_windows", Path("w.exe"), self.root, [f"t{i}"]) for i in range(2)]
        every_test = {job.identity(name) for job in jobs for name in job.names}
        for checks in (False, True):
            output = self.root / "windows.json"
            with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
                built = stack.enter_context(patch.object(gpui, "build_all_tests"))
                loaded = stack.enter_context(patch.object(gpui, "load_windows_tests", return_value=({}, standard, (89, 10))))
                stack.enter_context(patch.object(gpui, "windows_libtest_jobs", return_value=(jobs, every_test, set())))
                stack.enter_context(patch.object(gpui, "run_libtest_jobs", return_value=every_test))
                doctests = stack.enter_context(patch.object(gpui, "run_doctests"))
                ran = stack.enter_context(patch.object(gpui, "run_gpui_windows_checks", return_value=["window icon"]))
                gpui.run_windows(["gpui_windows"], output, archive=self.root / "artifact", gpui_windows_checks=checks)
                gpui.verify_shards("windows", [output])
            built.assert_not_called()
            doctests.assert_not_called()
            self.assertEqual(loaded.call_args.args, (self.root / "artifact", ["gpui_windows"], []))
            self.assertEqual(loaded.call_args.kwargs, {"require_doctests": True, "portable_packages": ()})
            report = json.loads(output.read_text())
            self.assertEqual(report["doctests"], 89)
            self.assertEqual(report["checks"], ["window icon"] if checks else [])
            self.assertEqual(report["listed"], sorted(every_test))
            self.assertEqual(ran.call_count, int(checks))

    def test_in_place_windows_tests_run_the_built_files_and_never_pack_them(self):
        harnesses = list(gpui.WINDOWS_PLATFORM_HARNESSES)
        build, _ = self.built(harnesses)
        for in_place in (True, False):
            out = self.root / f"artifact-{in_place}"
            with patch.object(gpui, "build_focused_windows_tests", side_effect=lambda *a, **kw: (*build(*a, **kw), [])), \
                    patch.object(gpui, "pack_windows_tests", return_value="") as pack, \
                    patch.object(gpui, "unpack_test_archive") as unpack, contextlib.redirect_stdout(io.StringIO()):
                gpui.build_windows_tests(["gpui_windows"], out, run_harnesses="focused", root=self.root, in_place=in_place)
                _, standard, _ = gpui.load_windows_tests(
                    out, ["gpui_windows"], harnesses, self.root, require_doctests=False,
                )
            self.assertTrue(standard and all(entry[3].is_file() for entry in standard))
            self.assertEqual((pack.call_count, unpack.call_count), (0, 0) if in_place else (1, 1))
        with self.assertRaisesRegex(ValueError, "only focused"):
            gpui.build_windows_tests(["gpui_windows"], out, run_harnesses="all", root=self.root, in_place=True)

    def test_the_gpui_windows_checks_run_the_built_lib_binary_and_demand_each_exact_count(self):
        exe = self.root / "gpui_windows-2.exe"
        standard = [
            ("gpui_windows", "gpui_windows", ("lib",), exe, self.root),
            ("gpui_windows", "drop_targets", ("test",), self.root / "drop_targets-3.exe", self.root),
        ]
        counts = {selector: count for _, selector, _, count in gpui.GPUI_WINDOWS_CHECKS}
        commands = []

        def run(command, **options):
            commands.append(command)
            return 0, f"test result: ok. {counts[command[1]]} passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.1s\n"

        with patch.object(gpui, "run_logged", side_effect=run), contextlib.redirect_stdout(io.StringIO()):
            ran = gpui.run_gpui_windows_checks(standard)
        self.assertEqual(ran, [name for name, _, _, _ in gpui.GPUI_WINDOWS_CHECKS])
        self.assertEqual(commands, [[str(exe), selector, *options] for _, selector, options, _ in gpui.GPUI_WINDOWS_CHECKS])
        short = lambda command, **options: (0, "test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out;\n")
        with patch.object(gpui, "run_logged", side_effect=short), contextlib.redirect_stdout(io.StringIO()), \
                self.assertRaisesRegex(ValueError, r"window icon: 6 tests passed, but GPUI_WINDOWS_CHECKS in scripts/ci/test-runner\.py expects 7\. .* under window_icon::, set its count there to 6$"):
            gpui.run_gpui_windows_checks(standard)
        none = lambda command, **options: (0, "test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out;\n")
        with patch.object(gpui, "run_logged", side_effect=none), contextlib.redirect_stdout(io.StringIO()), \
                self.assertRaisesRegex(ValueError, r"no test ran for \S+\. Check its selector and ignore options in GPUI_WINDOWS_CHECKS in scripts/ci/test-runner\.py: .* #\[ignore\]$"):
            gpui.run_gpui_windows_checks(standard)
        failed = lambda command, **options: (101, "test result: FAILED. 6 passed; 1 failed;\n")
        with patch.object(gpui, "run_logged", side_effect=failed), contextlib.redirect_stdout(io.StringIO()), \
                self.assertRaisesRegex(ValueError, "exit 101"):
            gpui.run_gpui_windows_checks(standard)
        with self.assertRaisesRegex(ValueError, "found 0"):
            gpui.run_gpui_windows_checks(standard[1:])

    def test_tomllib_workspace_packages_match_cargo_metadata_and_unify_crates_exclude_foreign_dirty_only(self):
        spec = importlib.util.spec_from_file_location("gpui_plan_verify", Path(__file__).with_name("plan.py"))
        planner = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(planner)
        discovered = planner.cargo_packages()
        self.assertIn("crates/app", discovered)
        self.assertIn("third_party/gpui/gpui", discovered)
        app_deps = {Path(d["path"]).name for d in discovered["crates/app"]["dependencies"] if d.get("path")}
        self.assertTrue({"ui", "state", "gpui"} <= app_deps)
        ws = self.root / "ws"
        (ws / "crates" / "a" / "src").mkdir(parents=True)
        (ws / "crates" / "b" / "src").mkdir(parents=True)
        (ws / "crates" / "skip" / "src").mkdir(parents=True)
        (ws / "Cargo.toml").write_text(
            '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["crates/skip"]\n'
            '[workspace.dependencies]\na = { path = "crates/a" }\n',
            encoding="utf-8",
        )
        (ws / "crates" / "a" / "Cargo.toml").write_text('[package]\nname = "a"\nversion = "0.1.0"\nedition = "2021"\n', encoding="utf-8")
        (ws / "crates" / "a" / "src" / "lib.rs").write_text("", encoding="utf-8")
        (ws / "crates" / "b" / "Cargo.toml").write_text(
            '[package]\nname = "b"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\na.workspace = true\n',
            encoding="utf-8",
        )
        (ws / "crates" / "b" / "src" / "lib.rs").write_text("", encoding="utf-8")
        (ws / "crates" / "skip" / "Cargo.toml").write_text('[package]\nname = "skip"\nversion = "0.1.0"\nedition = "2021"\n', encoding="utf-8")
        (ws / "crates" / "skip" / "src" / "lib.rs").write_text("", encoding="utf-8")
        (ws / "Cargo.lock").write_text(
            'version = 4\n\n[[package]]\nname = "a"\nversion = "0.1.0"\n\n'
            '[[package]]\nname = "b"\nversion = "0.1.0"\ndependencies = ["a"]\n',
            encoding="utf-8",
        )
        via_toml = planner.cargo_packages(ws)
        with patch.object(planner, "tomllib", None):
            via_cargo = planner.cargo_packages(ws)
        self.assertEqual(set(via_toml), set(via_cargo))
        for rel, entry in via_toml.items():
            self.assertEqual(entry["name"], via_cargo[rel]["name"])
            expected_deps = {str(Path(d["path"]).resolve()) for d in via_cargo[rel]["dependencies"] if d.get("path")}
            actual_deps = {str(Path(d["path"]).resolve()) for d in entry["dependencies"] if d.get("path")}
            self.assertEqual(actual_deps, expected_deps, rel)
        scoped = planner.plan(discovered, ["crates/state/src/lib.rs"])
        full = planner.plan(discovered, [], full=True)
        self.assertEqual(scoped["linux_unify_crates_csv"], full["linux_crates_csv"])
        mixed = planner.plan(discovered, ["crates/engine/src/windows.rs", "crates/ui/src/lib.rs"], land=True)
        self.assertIn("gpui", mixed["macos_unify_crates_csv"].split(","))
        self.assertIn("gpui_apple", mixed["macos_unify_crates_csv"].split(","))
        self.assertNotIn("engine", mixed["macos_unify_crates_csv"].split(","))

    def test_partial_save_prunes_replaced_cargo_outputs_and_keeps_both_packages_fresh(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["changed", "untouched", "common"]\n')
        self.put("common/Cargo.toml", b'[package]\nname="common"\nversion="0.1.0"\nedition="2021"\n[features]\nnew=[]\n')
        self.put("common/src/lib.rs", b"")
        manifests = {}
        for package in ("changed", "untouched"):
            manifest = self.put(f"{package}/Cargo.toml", (
                f'[package]\nname="{package}"\nversion="0.1.0"\nedition="2021"\n'
                '[dependencies]\ncommon={path="../common"}\n[features]\nnew=["common/new"]\n'
            ).encode())
            manifests[manifest] = package
            self.put(f"{package}/src/lib.rs", b"")
            self.put(f"{package}/tests/shared.rs", b"")
            self.put(f"{package}/build.rs", b'fn main() { println!("cargo:rerun-if-changed=build.rs"); }')

        with patch.dict(os.environ, CARGO_INCREMENTAL="0"):
            cargo = self.scratch_cargo([])
        messages = []

        def capture(command):
            raw = cargo(command)
            messages.extend(json.loads(line) for line in raw.splitlines())
            return raw

        def build(package, *flags):
            messages.clear()
            artifacts = set()
            gpui.build_all_tests(["-p", package, *flags], manifest_names=manifests, active_artifacts=artifacts)
            self.assertTrue(any(path.name == "out" for path in artifacts))
            self.assertTrue(any(path.suffix == ".rlib" for path in artifacts))
            return artifacts

        with patch.object(gpui, "capture", side_effect=capture), patch.object(gpui, "target_root", return_value=self.target.parent), \
                contextlib.redirect_stdout(io.StringIO()):
            old = build("changed")
            untouched = build("untouched")
            current = build("changed", "--features", "new")
            active = build("changed", "--features", "new")
            self.assertEqual(active, current)
            gpui.prune_stale_artifacts(active)
            self.assertTrue((old & untouched) - current)
            self.assertTrue(old - current - untouched)
            for path in old - current - untouched:
                self.assertFalse(path.exists(), path)
            for path in current | untouched:
                self.assertTrue(path.exists(), path)
            for package, flags in (("changed", ["--features", "new"]), ("untouched", [])):
                build(package, *flags)
                for record in messages:
                    if record["reason"] == "compiler-artifact":
                        self.assertTrue(record["fresh"], record)

    def cargo_unit(self, package, number, name="lib-core", dependencies=(), profile=1, legacy=False):
        digest = f"{number:016x}"
        unit = self.target / "build" / package / digest
        folder = self.target / ".fingerprint" / f"{package}-{digest}" if legacy else unit / "fingerprint"
        self.put(folder / name, number.to_bytes(8, "little").hex().encode())
        self.put(folder / f"{name}.json", json.dumps({
            "profile": profile, "compile_kind": 0, "deps": [[0, "core", False, dep] for dep in dependencies],
        }).encode())
        if legacy:
            return self.put(self.target / "deps" / f"lib{package}-{digest}.rlib")
        return self.put(unit / "out" / f"{package}-{digest}")

    def test_native_cache_propagates_replacement_only_through_inactive_consumers(self):
        for legacy, focused, selected in itertools.product((False, True), repeat=3):
            with self.subTest(legacy=legacy, focused=focused, selected=selected):
                self.target = self.root / str((legacy, focused, selected)) / "debug"

                def unit(package, number, target, *deps):
                    return self.cargo_unit(package, number, target, dependencies=deps, legacy=legacy)

                old = unit("ui", 1, "lib-ui")
                metadata = self.put(old.with_suffix(".rmeta"))
                new = unit("ui", 2, "lib-ui")
                bridge = unit("bridge", 3, "lib-bridge", 1)
                stale = unit("shots", 4, "test-integration-test-shots", 3, 5)
                shared = unit("shared", 5, "lib-shared")
                live = unit("other", 6, "lib-other", 2, 5)
                untouched = unit("other", 7, "test-lib-other", 6)
                active = unit("app", 8, "test-lib-app", 5)
                for stamp, path in enumerate((old, new), 1):
                    folder = self.target / ".fingerprint" / f"ui-{stamp:016x}" if legacy else path.parent.parent / "fingerprint"
                    os.utime(folder / "lib-ui.json", (stamp, stamp))
                with patch.object(gpui, "workspace_executable_targets", return_value={}):
                    gpui.prune_stale_artifacts(
                        {active, new} if selected else {active}, [self.target],
                        focused_packages=set() if focused else {"app"}, test_cache=True,
                    )
                for path in (old, metadata, bridge, stale):
                    self.assertFalse(path.exists(), path)
                for path in (active, new, shared, live, untouched):
                    self.assertTrue(path.exists(), path)

    def test_native_cache_protects_active_closure_before_propagating_deleted_and_superseded_units(self):
        for full_windows in (False, True):
            self.target = self.root / str(full_windows) / "debug"
            old = self.cargo_unit("core", 1)
            new = self.cargo_unit("core", 2)
            bridge = self.cargo_unit("bridge", 3, dependencies=[1])
            active = self.cargo_unit("app", 4, "test-lib-app", dependencies=[3])
            sibling = self.cargo_unit("other", 5, "test-lib-other", dependencies=[1])
            deleted = self.cargo_unit("gone", 6, "bin-gone")
            inactive = self.cargo_unit("test", 7, "test-integration-test-test", dependencies=[6])
            with patch.object(gpui, "workspace_executable_targets", return_value={"gone": set()}):
                gpui.prune_stale_artifacts({active, new}, [self.target], complete_graph=full_windows, test_cache=True)
            for path in (old, new, bridge, active):
                self.assertTrue(path.exists(), path)
            self.assertEqual(sibling.exists(), not full_windows)
            for path in (deleted, inactive):
                self.assertFalse(path.exists(), path)

    def test_native_cache_keeps_consumers_when_a_fingerprint_has_a_live_provider(self):
        old = self.cargo_unit("core", 1)
        new = self.cargo_unit("core", 2)
        consumer = self.cargo_unit("app", 3, "test-lib-app", dependencies=[1])
        self.put(new.parent.parent / "fingerprint/lib-core", (1).to_bytes(8, "little").hex().encode())
        with patch.object(gpui, "workspace_executable_targets", return_value={}):
            gpui.prune_stale_artifacts({new}, test_cache=True)
        for path in (old, new, consumer):
            self.assertTrue(path.exists(), path)

    def test_focused_cache_drops_only_tests_cargo_would_relink_after_in_place_library_rebuild(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["app","helper","extra","focused"]\n')
        for package in ("helper", "extra"):
            self.put(f"{package}/Cargo.toml", f'[package]\nname="{package}"\nversion="0.1.0"\nedition="2021"'.encode())
            self.put(f"{package}/src/lib.rs", b"pub fn run() {}")
        self.put("app/Cargo.toml", (
            '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n'
            '[dependencies]\nhelper={path="../helper"}\n[dev-dependencies]\nextra={path="../extra"}\n'
        ).encode())
        self.put("app/src/lib.rs", b"pub fn run() { helper::run(); }")
        self.put("app/tests/stale-test.rs", b"#[test] fn runs() { helper::run(); extra::run(); }")
        self.put("app/tests/other.rs", b"#[test] fn runs() { app::run(); }")
        self.put("focused/Cargo.toml", (
            '[package]\nname="focused"\nversion="0.1.0"\nedition="2021"\n[dependencies]\nhelper={path="../helper"}\n'
        ).encode())
        self.put("focused/src/lib.rs", b"pub fn run() { helper::run(); }")
        cargo = self.scratch_cargo([])

        def build(package="app"):
            active = set()
            rebuilt = []
            for line in cargo(["cargo", "test", "--no-run", "--message-format=json", "-p", package]).splitlines():
                message = json.loads(line)
                gpui.collect_artifacts(message, active)
                if message["reason"] == "compiler-artifact" and not message["fresh"]:
                    rebuilt.append(message["target"]["name"])
            return active, rebuilt

        with patch.object(gpui, "capture", side_effect=cargo), patch.dict(os.environ, CARGO_INCREMENTAL="0"):
            baseline, _ = build()
            stale, = [path for path in baseline if path.name.startswith("stale_test-")
                      and gpui.HASHED_EXECUTABLE.fullmatch(path.name)]
            extra, = [path for path in baseline if path.name.startswith("libextra-") and path.suffix == ".rlib"]
            active, _ = build("focused")
            self.assertNotIn(extra, active)
            for prune in (False, True):
                os.utime(stale, (1, 1))
                if prune:
                    gpui.prune_stale_artifacts(active, test_cache=True)
                    gpui.prune_compiler_outputs(self.target, test_artifacts=active, macos=sys.platform != "win32")
                    self.assertFalse(stale.exists())
                    for path in baseline - {stale}:
                        self.assertTrue(path.exists(), path)
                self.assertEqual(build(), (baseline, ["stale-test"]))

    def test_focused_cache_drops_same_package_feature_split_and_transitive_stale_tests(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["base","mid","top","untouched"]\n')
        self.put("base/Cargo.toml", (
            '[package]\nname="base"\nversion="0.1.0"\nedition="2021"\n[features]\nalt=[]\n'
        ).encode())
        self.put("base/src/lib.rs", (
            '#[cfg(feature = "alt")] mod alt_only;\n'
            'pub fn val() -> u32 { 1 }\n'
            '#[test] fn base_t() { assert_eq!(val(), 1); }\n'
        ).encode())
        self.put("base/src/alt_only.rs", b"pub fn alt_val() -> u32 { 1 }\n")
        self.put("mid/Cargo.toml", (
            '[package]\nname="mid"\nversion="0.1.0"\nedition="2021"\n'
            '[dependencies]\nbase={path="../base"}\n[dev-dependencies]\nbase={path="../base",features=["alt"]}\n'
        ).encode())
        self.put("mid/src/lib.rs", b"pub fn val() -> u32 { base::val() }\n#[test] fn mid_t() { assert_eq!(val(), 1); }\n")
        self.put("mid/tests/mid_int.rs", b"#[test] fn int_t() { assert_eq!(mid::val(), 1); }\n")
        self.put("top/Cargo.toml", (
            '[package]\nname="top"\nversion="0.1.0"\nedition="2021"\n'
            '[dependencies]\nbase={path="../base",features=["alt"]}\n'
        ).encode())
        self.put("top/src/lib.rs", b"pub fn val() -> u32 { base::val() }\n")
        self.put("untouched/Cargo.toml", b'[package]\nname="untouched"\nversion="0.1.0"\nedition="2021"\n')
        self.put("untouched/src/lib.rs", b"pub fn ok() -> u32 { 7 }\n#[test] fn untouched_t() { assert_eq!(ok(), 7); }\n")
        cargo = self.scratch_cargo([])

        def build(*packages):
            active = set()
            rebuilt = []
            cmd = ["cargo", "test", "--no-run", "--message-format=json"]
            for pkg in packages:
                cmd += ["-p", pkg]
            for line in cargo(cmd).splitlines():
                message = json.loads(line)
                gpui.collect_artifacts(message, active)
                if message["reason"] == "compiler-artifact" and not message["fresh"] and message.get("executable"):
                    rebuilt.append((message["target"]["name"], tuple(message["target"]["kind"])))
            return active, rebuilt

        def exe_for(artifacts, stem):
            found = [path for path in artifacts if path.name.startswith(f"{stem}-")
                     and gpui.HASHED_EXECUTABLE.fullmatch(path.name)]
            self.assertEqual(len(found), 1, (stem, artifacts))
            return found[0]

        with patch.object(gpui, "capture", side_effect=cargo), patch.dict(os.environ, CARGO_INCREMENTAL="0"):
            base_art, _ = build("base")
            mid_art, _ = build("mid")
            untouched_art, _ = build("untouched")
            base_exe = exe_for(base_art, "base")
            mid_exe = exe_for(mid_art, "mid")
            mid_int_exe = exe_for(mid_art, "mid_int")
            untouched_exe = exe_for(untouched_art, "untouched")

            top_art, _ = build("top")
            future = gpui.time.time() + 5
            unused_base = self.root / "base/src/unused.rs"
            unused_base.write_text("pub fn never_compiled() {}\n")
            os.utime(unused_base, (future, future))
            gpui.prune_stale_artifacts(top_art, test_cache=True)
            for path in (base_exe, mid_exe, mid_int_exe, untouched_exe):
                self.assertTrue(path.exists(), f"fresh binary pruned for uncompiled file: {path}")
            _, base_rebuilt = build("base")
            self.assertEqual(base_rebuilt, [])

            alt_only = self.root / "base/src/alt_only.rs"
            alt_only.write_text("pub fn alt_val() -> u32 { 2 }\n")
            os.utime(alt_only, (future + 2, future + 2))
            top_alt, _ = build("top")
            for path in top_alt:
                if path.suffix == ".rlib" and path.is_file():
                    os.utime(path, (future + 3, future + 3))
            gpui.prune_stale_artifacts(top_alt, test_cache=True)
            self.assertTrue(base_exe.exists(), "non-alt base test must stay cached when only alt_only.rs changes")
            _, base_rebuilt_after_alt = build("base")
            self.assertEqual(base_rebuilt_after_alt, [])
            for path in (mid_exe, mid_int_exe):
                self.assertFalse(path.exists(), f"alt-dependent stale binary survived rebuild: {path}")

            mid_art, _ = build("mid")
            mid_exe = exe_for(mid_art, "mid")
            mid_int_exe = exe_for(mid_art, "mid_int")

            changed = self.root / "base/src/lib.rs"
            changed.write_text(
                '#[cfg(feature = "alt")] mod alt_only;\n'
                'pub fn val() -> u32 { 2 }\n'
                '#[test] fn base_t() { assert_eq!(val(), 2); }\n'
            )
            os.utime(changed, (future + 6, future + 6))
            top_after, _ = build("top")
            for path in top_after:
                if path.suffix == ".rlib" and path.is_file():
                    os.utime(path, (future + 7, future + 7))
            gpui.prune_stale_artifacts(top_after, test_cache=True)
            for path in (base_exe, mid_exe, mid_int_exe):
                self.assertFalse(path.exists(), f"stale binary survived rebuild: {path}")
            self.assertTrue(untouched_exe.exists(), "untouched test binary should remain cached")
            _, untouched_rebuilt = build("untouched")
            self.assertEqual(untouched_rebuilt, [])

    def test_clippy_cache_drops_test_programs_and_keeps_what_cargo_checks(self):
        digests = [f"{number:016x}" for number in range(1, 6)]
        test, windows, platform, script, ran = digests
        dropped = [
            self.put(f"target/debug/build/app-core/{test}/out/app_core-{test}"),
            self.put(f"target/debug/build/app-core/{windows}/out/app_core-{windows}.exe"),
        ]
        kept = [
            self.put(f"target/debug/build/app-core/{test}/out/libapp_core-{test}.rmeta"),
            self.put(f"target/debug/build/app-core/{test}/fingerprint/test-lib-app_core"),
            self.put(f"target/debug/build/app-core/{test}/fingerprint/dep-test-lib-app_core"),
            self.put(f"target/debug/build/app-core/{script}/out/build_script_build"),
            self.put(f"target/debug/build/app-core/{script}/out/tool-{test}"),
            self.put(f"target/debug/build/app-core/{ran}/run/stdout"),
            self.put(f"target/debug/build/app-core/{ran}/out/generated"),
            self.put(f"target/debug/build/app-core/{ran}/out/tool-{ran}"),
            self.put(f"target/debug/build/gpui_platform/{platform}/out/attached_macos-{platform}"),
        ]
        command = [sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"), "prune-test-programs", "--keep", "gpui_platform"]
        env = {**os.environ, "CARGO_TARGET_DIR": str(self.target.parent)}
        subprocess.run(command, env=env, check=True)
        self.assertEqual([path for path in dropped if path.exists()], [])
        self.assertEqual([path for path in kept if not path.exists()], [])
        shutil.rmtree(self.target / "build")
        self.put(f"target/debug/deps/app_core-{test}")
        moved = subprocess.run(command, env=env, capture_output=True, text=True)
        self.assertNotEqual(moved.returncode, 0)
        self.assertIn("layout changed", moved.stdout + moved.stderr)

    def test_lint_cache_prunes_superseded_units_and_keeps_live_dependencies(self):
        for crate, count in (
            ("app", 3), ("ui", 2), ("integration", 3), ("macos_harnesses", 2),
            ("engine", 3), ("state", 2), ("webkit", 3), ("ardia", 1),
        ):
            for index in range(count):
                entry = self.put(f"target/debug/incremental/{crate}-{index}/session/query-cache.bin")
                os.utime(entry.parent.parent, (index + 1, index + 1))
        old, needed, current = [self.cargo_unit("demo", number) for number in range(1, 4)]
        consumer = self.cargo_unit("consumer", 4, dependencies=[2])
        for path in (old, needed):
            os.utime(path.parent.parent / "fingerprint/lib-core.json", (1, 1))
        subprocess.run(
            [sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"), "prune-lint"],
            env={**os.environ, "CARGO_TARGET_DIR": str(self.target.parent)}, check=True,
        )
        self.assertFalse(old.exists())
        for path in (needed, current, consumer):
            self.assertTrue(path.exists(), path)
        saved = self.target.parent / "clippy-incremental"
        self.assertEqual({path.name for path in saved.iterdir()}, {
            "app-1", "app-2", "ui-1", "integration-1", "integration-2", "macos_harnesses-1",
            "engine-1", "engine-2", "state-1", "webkit-1", "webkit-2",
        })
        self.assertTrue((saved / "ui-1/session/query-cache.bin").is_file())
        shutil.rmtree(self.target / "incremental", ignore_errors=True)
        stale_entry = self.put("target/clippy-incremental/stale-0/old.bin")
        fresh = self.put("target/debug/incremental/ui-1/session/new.bin")
        gpui.stage_incremental("clippy-incremental", gpui.CLIPPY_INCREMENTAL_UNITS)
        self.assertFalse(stale_entry.exists())
        self.assertEqual({path.name for path in saved.iterdir()}, {"ui-1"})
        self.assertTrue((saved / "ui-1/session/new.bin").is_file())
        self.assertFalse(fresh.exists())
        shutil.rmtree(self.target / "incremental", ignore_errors=True)
        empty = subprocess.run(
            [sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"), "prune-lint"],
            env={**os.environ, "CARGO_TARGET_DIR": str(self.target.parent)}, capture_output=True, text=True,
        )
        self.assertNotEqual(empty.returncode, 0)
        self.assertIn("CARGO_INCREMENTAL=1", empty.stdout + empty.stderr)

    def test_macos_incremental_state_keeps_the_newest_sessions_of_the_slowest_crates(self):
        command = [sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"), "stage-macos-incremental"]
        output = self.put("github-output", b"")
        env = {**os.environ, "CARGO_TARGET_DIR": str(self.target.parent), "GITHUB_OUTPUT": str(output)}
        saved = self.target.parent / "macos-incremental"
        shutil.rmtree(self.target / "incremental", ignore_errors=True)
        empty = subprocess.run(command, env=env, capture_output=True, text=True)
        self.assertNotEqual(empty.returncode, 0)
        self.assertIn("CARGO_INCREMENTAL=1", empty.stdout + empty.stderr)
        self.assertEqual(output.read_text(), "")
        self.put("target/debug/incremental/doctor-0/session/query-cache.bin")
        self.put("target/macos-incremental/app-9/session/query-cache.bin")
        doctor = subprocess.run(command, env=env, check=True, capture_output=True, text=True)
        self.assertIn("saves no Cargo cache", doctor.stdout)
        self.assertFalse(saved.exists())
        self.assertEqual(output.read_text(), "staged=false\n")
        for crate, count in (("app", 3), ("ui", 1), ("macos_harnesses", 2), ("gpui", 1)):
            for index in range(count):
                entry = self.put(f"target/debug/incremental/{crate}-{index}/session/query-cache.bin")
                os.utime(entry.parent.parent, (index + 1, index + 1))
        subprocess.run(command, env=env, check=True)
        self.assertEqual(output.read_text(), "staged=false\nstaged=true\n")
        self.assertEqual({path.name for path in saved.iterdir()}, {"app-1", "app-2", "ui-0", "macos_harnesses-1"})
        self.assertTrue((saved / "ui-0/session/query-cache.bin").is_file())

    def test_windows_incremental_state_keeps_the_newest_sessions_of_the_slowest_crates(self):
        profile, now = "x86_64-pc-windows-msvc/ci-package", time.time()
        units = (
            ("app", (3, 2, 1)), ("ui", (1, 2)), ("state", (2, 1)), ("engine", (3 * 86400,)),
            ("integration", (1,)), ("gpui", (1,)),
        )
        for crate, ages in units:
            for index, age in enumerate(ages):
                entry = self.put(f"target/{profile}/incremental/{crate}-{index}/session/query-cache.bin")
                os.utime(entry.parent.parent, (now - age, now - age))
        subprocess.run(
            [sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"), "stage-windows-incremental", profile],
            env={**os.environ, "CARGO_TARGET_DIR": str(self.target.parent)}, check=True,
        )
        saved = self.target.parent / "windows-incremental"
        self.assertEqual({path.name for path in saved.iterdir()}, {"app-2", "ui-0", "state-1"})
        self.assertTrue((saved / "ui-0/session/query-cache.bin").is_file())

    def staged_unit(self, sessions, others=()):
        unit = self.target / "incremental/ui-0"
        for name, age in sessions.items():
            self.put(f"{unit.relative_to(self.root)}/{name}/query-cache.bin")
            self.put(f"{unit.relative_to(self.root)}/{name.rpartition('-')[0]}.lock", b"")
            os.utime(unit / name, (1000 - age, 1000 - age))
        for name in others:
            self.put(f"{unit.relative_to(self.root)}/{name}")
        return unit

    def stage_unit(self, unit):
        os.utime(unit, (1000, 1000))
        self.assertTrue(gpui.stage_incremental("windows-incremental", (("ui-", 1),)))
        saved = self.target.parent / "windows-incremental/ui-0"
        self.assertEqual(saved.stat().st_mtime, 1000, "pruning must not make an old unit look fresh")
        return {path.name for path in saved.iterdir()}

    def test_staged_incremental_state_drops_crashed_sessions_and_keeps_the_newest_completed_one(self):
        unit = self.staged_unit({"s-h1-aa-working": 1, "s-h0-bb-svh0": 2})
        self.assertEqual(self.stage_unit(unit), {"s-h0-bb-svh0", "s-h0-bb.lock"})
        self.assertTrue((self.target.parent / "windows-incremental/ui-0/s-h0-bb-svh0/query-cache.bin").is_file())

    def test_staged_incremental_state_drops_superseded_sessions_and_leaves_other_files_alone(self):
        others = ("session/query-cache.bin", "s-notes/keep.bin", "s-a-b-c-d/keep.bin", "other.lock")
        unit = self.staged_unit({"s-h0-aa-svh0": 3, "s-h1-bb-svh1": 2, "s-h2-cc-svh2": 1, "s-h3-dd-svh3": 1}, others)
        self.assertEqual(self.stage_unit(unit), {
            "s-h3-dd-svh3", "s-h3-dd.lock", "session", "s-notes", "s-a-b-c-d", "other.lock",
        })

    def test_staged_incremental_state_with_only_crashed_sessions_keeps_none(self):
        self.assertEqual(self.stage_unit(self.staged_unit({"s-h0-aa-working": 2, "s-h1-bb-working": 1})), set())

    @unittest.skipIf(os.name == "nt", "creating symlinks on Windows needs a privilege")
    def test_pruning_incremental_sessions_never_follows_symlinks(self):
        outside = self.put("outside/query-cache.bin")
        lock = self.put("outside.lock")
        unit = self.staged_unit({"s-h0-aa-svh0": 2, "s-h1-bb-svh1": 1})
        (unit / "s-h0-aa-svh0/linked").symlink_to(outside.parent, target_is_directory=True)
        os.utime(unit / "s-h0-aa-svh0", (998, 998))
        links = ("s-h2-cc-working", "s-h3-dd-svh3")
        for name in links:
            (unit / name).symlink_to(outside.parent, target_is_directory=True)
        (unit / "s-h4-ee.lock").symlink_to(lock)
        self.assertEqual(self.stage_unit(unit), {"s-h1-bb-svh1", "s-h1-bb.lock", "s-h4-ee.lock", *links})
        self.assertTrue(outside.is_file())
        self.assertTrue(lock.is_file())

    def test_the_windows_test_cache_also_keeps_the_library_and_test_state_of_gpui(self):
        now = time.time()
        shutil.rmtree(self.target / "incremental", ignore_errors=True)
        units = (
            ("gpui-old", 3), ("gpui-lib", 2), ("gpui-test", 1), ("gpui_windows-0", 1),
            ("app-old", 3), ("app-lib", 2), ("app-test", 1), ("integration-old", 2), ("integration-new", 1),
        )
        for name, age in units:
            entry = self.put(f"target/debug/incremental/{name}/session/query-cache.bin")
            os.utime(entry.parent.parent, (now - age, now - age))
        subprocess.run(
            [sys.executable, "-I", str(gpui.REPO / "scripts/ci/test-runner.py"), "stage-windows-incremental", "debug"],
            env={**os.environ, "CARGO_TARGET_DIR": str(self.target.parent)}, check=True,
        )
        saved = self.target.parent / "windows-incremental"
        self.assertEqual({path.name for path in saved.iterdir()}, {
            "gpui-lib", "gpui-test", "app-lib", "app-test", "integration-new",
        })

    def test_non_gpui_and_macos_attached_targets_regression(self):
        packages = gpui.REPO / "scripts/ci/plan.py"
        spec = importlib.util.spec_from_file_location("gpui_plan_reg", packages)
        planner = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(planner)
        discovered = planner.cargo_packages()
        engine_tables = planner.plan(discovered, [
            "engine/prebuilt/prebuilt-engines-mac.tsv",
            "engine/prebuilt/linux-x64.tsv",
            "README.md",
        ])
        self.assertFalse(engine_tables["run_linux_portable"] or engine_tables["run_macos"] or engine_tables["run_windows_tests"])
        self.assertEqual(engine_tables["crates"], [])
        mac_plus_iphone = planner.plan(discovered, [
            "crates/app/src/view_mac.rs",
            "README.md",
            "apps/ios/Ardia/App.swift",
        ])
        self.assertTrue(mac_plus_iphone["run_macos"])
        self.assertFalse(mac_plus_iphone["run_linux_portable"])
        for target in (("fs", "fs"), ("platform", "platform"), ("profile", "profile")):
            self.assertIn(target, gpui.MACOS_ATTACHED_COMPATIBLE_TARGETS)
            job = gpui.LibtestJob(target[0], target[1], Path(target[1]), self.root, ["t"])
            self.assertTrue(gpui.can_overlap_attached(job, ("lib",)))

    def test_windows_zstd_stages_in_workspace_with_long_window_and_clears_ready_on_retry(self):
        zstd_wrapper = (gpui.REPO / ".github/actions/rust-env/windows/zstd").read_text(encoding="utf-8")
        cache_sh = (gpui.REPO / ".github/actions/rust-env/windows-cache.sh").read_text(encoding="utf-8")
        self.assertIn("zstd.exe --long=27 -q", zstd_wrapper)
        self.assertIn('base="$GITHUB_WORKSPACE/.cargo-cache-restore"', zstd_wrapper)
        self.assertIn('rm -rf "$ready"', zstd_wrapper)
        self.assertIn(".cargo-cache-restore/ready", cache_sh)
        if not shutil.which("zstd") or not shutil.which("tar"):
            return
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            workspace = root / "ws"
            workspace.mkdir()
            sys32 = root / "System32"
            sys32.mkdir()
            bin_dir = root / "bin"
            bin_dir.mkdir()
            tar_bin = shutil.which("bsdtar") or shutil.which("tar")
            (sys32 / "tar.exe").symlink_to(tar_bin)
            (bin_dir / "zstd.exe").symlink_to(shutil.which("zstd"))
            cygpath = bin_dir / "cygpath"
            cygpath.write_text(f"#!/usr/bin/env bash\necho '{root}'\n")
            cygpath.chmod(0o755)
            payload = root / "payload"
            (payload / "target").mkdir(parents=True)
            (payload / "target/marker.txt").write_text("ok")
            outer = root / "outer"
            (outer / "target").mkdir(parents=True)
            subprocess.run(
                f'"{tar_bin}" -cf - -C "{payload}" target | zstd --long=27 -q > "{outer}/target/cargo-cache.tar.zst"',
                shell=True, check=True,
            )
            archive = root / "outer.tar.zst"
            subprocess.run(
                f'"{tar_bin}" -cf - -C "{outer}" target/cargo-cache.tar.zst | zstd -q > "{archive}"',
                shell=True, check=True,
            )
            env = {
                **os.environ,
                "PATH": f"{bin_dir}:{os.environ['PATH']}",
                "GITHUB_WORKSPACE": str(workspace),
                "RUNNER_TEMP": str(root / "temp"),
                "SYSTEMROOT": str(root),
                "ARDIA_WINDOWS_CACHE_RESTORE": "true",
                "ARDIA_PACKED_CACHE": "true",
            }
            script = str(gpui.REPO / ".github/actions/rust-env/windows/zstd")
            for attempt in range(2):
                with archive.open("rb") as stream:
                    proc = subprocess.run(["bash", script, "-d"], stdin=stream, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env)
                self.assertEqual(proc.returncode, 0, proc.stderr.decode("utf-8", "replace"))
                if b"Streaming outer Cargo cache" in proc.stderr:
                    ready = workspace / ".cargo-cache-restore/ready"
                    self.assertTrue((ready / "target/marker.txt").is_file(), f"attempt {attempt}")
                    self.assertEqual([p.name for p in ready.iterdir()], ["target"], f"attempt {attempt}")

    def test_sticky_retention_covers_host_cross_and_verifier_targets_without_following_links(self):
        protected = self.put("cargo/registry/keep")
        stamp = self.put("target/gpui-lock-hash")
        for profile in ("target/debug", "target/x86_64-pc-windows-msvc/debug",
                        "target/mobile-ci", "target/aarch64-linux-android/mobile-ci",
                        "target/aarch64-unknown-linux-gnu/ci-package", "core-rs-target/aarch64-unknown-linux-musl/release"):
            directory = self.root / profile
            old = self.put(directory / "incremental/old/session")
            fresh = self.put(directory / "incremental/fresh/session")
            os.utime(old.parent, (1, 1))
            os.utime(fresh.parent, (2, 2))
            (directory / "incremental/link").symlink_to(protected.parent)
            doc = self.put(directory.parent / "doc/index.html")
            with patch.object(gpui.time, "time", return_value=gpui.STICKY_PRUNE_CUTOFF_SECONDS + 2), patch.object(gpui.subprocess, "run"):
                gpui.prune_sticky(self.root)
            self.assertFalse(old.exists())
            self.assertFalse(doc.exists())
            for path in (fresh, protected, stamp):
                self.assertTrue(path.exists(), path)

    def test_sticky_removes_only_orphans_across_both_build_script_layouts(self):
        build = self.target / "build"
        fingerprints = self.target / ".fingerprint"
        compiled = self.put(build / "core-0000000000000001/build-script-build")
        generated = self.put(build / "core-0000000000000002/out/generated")
        self.put(fingerprints / compiled.parent.name / "build-script-build-script-build")
        self.put(fingerprints / generated.parent.parent.name / "run-build-script-build-script-build")
        orphan = self.put(build / "core-0000000000000003/out/generated")
        fresh_orphan = self.put(build / "core-000000000000000a/out/generated")
        modern = self.cargo_unit("core-0000000000000004", 5)
        stale = self.put(build / "core/0000000000000006/out/generated")
        recent = self.put(build / "core/0000000000000007/out/generated")
        unknown = self.put(build / "other/out/data")
        outside = self.put("outside/out/data")
        link = build / "core-0000000000000008"
        link.symlink_to(outside.parent.parent, target_is_directory=True)
        dangling = self.put(build / "core-0000000000000009/out/generated")
        (fingerprints / dangling.parent.parent.name).symlink_to(self.root / "missing")
        for path in (compiled.parent, generated.parent.parent, orphan.parent.parent, modern.parent.parent, stale.parent.parent):
            os.utime(path, (1, 1))
        with patch.object(gpui.time, "time", return_value=gpui.STICKY_PRUNE_CUTOFF_SECONDS + 2), patch.object(gpui.subprocess, "run"):
            gpui.prune_sticky(self.root)
        for path in (orphan, stale):
            self.assertFalse(path.parent.parent.exists(), path)
        for path in (compiled, generated, fresh_orphan, modern, recent, unknown, outside, link, dangling):
            self.assertTrue(path.exists(), path)

    def test_sticky_prunes_only_modern_orphans_without_legacy_fingerprint_tree(self):
        orphan = self.put(self.target / "build/core-0000000000000003/out/generated")
        modern = self.put(self.target / "build/core/0000000000000004/out/generated")
        os.utime(modern.parent.parent, (1, 1))
        os.utime(orphan.parent.parent, (1, 1))
        with patch.object(gpui.time, "time", return_value=gpui.STICKY_PRUNE_CUTOFF_SECONDS + 2), patch.object(gpui.subprocess, "run"):
            gpui.prune_sticky(self.root)
        self.assertTrue(orphan.exists())
        self.assertFalse(modern.exists())

    def test_sticky_build_sizes_report_only_five_largest_directories(self):
        build = self.root / "target/x86_64-unknown-linux-gnu/ci-package/build"
        for index in range(1, 7):
            self.put(build / f"crate {index}/data", b"x" * (index * 65536))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            gpui.prune_sticky(self.root)
        self.assertEqual(re.findall(r"crate (\d)", output.getvalue()), list("65432"))

    def test_sticky_retires_old_versions_but_retains_dependencies_and_recent_variants(self):
        for legacy in (True, False):
            self.target = self.root / ("target" if legacy else "core-rs-target") / "debug"
            old, needed, newest, recent = [self.cargo_unit("demo", n, legacy=legacy) for n in range(1, 5)]
            self.cargo_unit("consumer", 5, dependencies=[2], legacy=legacy)
            for path in self.target.rglob("lib-core.json"):
                os.utime(path, (1, 1))
            for number, mtime in ((3, 200000), (4, 199999)):
                folder = next(self.target.rglob(f"*{number:016x}"))
                fingerprint = next(folder.rglob("lib-core.json"))
                os.utime(fingerprint, (mtime, mtime))
            with patch.object(gpui.time, "time", return_value=200001), patch.object(gpui.subprocess, "run"):
                gpui.prune_sticky(self.root)
            self.assertFalse(old.exists())
            for path in (needed, newest, recent):
                self.assertTrue(path.exists(), path)
            with patch.object(gpui.time, "time", return_value=300000), patch.object(gpui.subprocess, "run"):
                gpui.prune_sticky(self.root)
            self.assertFalse(recent.exists())
            self.assertTrue(newest.exists())
            self.assertTrue(needed.exists())

    def test_sticky_budget_evicts_incremental_first_then_whole_units_until_disk_fits(self):
        old = self.cargo_unit("one", 1, legacy=True)
        sidecar = self.put(old.with_suffix(".rmeta"))
        script = self.put(self.target / "build/one-0000000000000001/output")
        fingerprint = self.target / ".fingerprint/one-0000000000000001"
        fresh = self.cargo_unit("two", 2)
        incremental = self.put(self.target / "incremental/new/session")
        for path in (old, sidecar, script.parent, fingerprint):
            os.utime(path, (1, 1))

        def usage(root):
            return SimpleNamespace(used=sum(path.exists() for path in (old, fresh, incremental)))

        with patch.object(Path, "is_mount", return_value=True), patch.object(gpui.subprocess, "run"), \
                patch.object(gpui.shutil, "disk_usage", side_effect=usage):
            gpui.prune_sticky(self.root, budget=2)
            self.assertFalse(incremental.exists())
            self.assertTrue(old.exists())
            gpui.prune_sticky(self.root, budget=1)
            self.assertTrue(fresh.exists())
            for path in (old, sidecar, script, fingerprint):
                self.assertFalse(path.exists(), path)
            gpui.prune_sticky(self.root, budget=0)
            self.assertFalse(fresh.exists())

    def test_sticky_budget_evicts_least_recently_read_downloads_before_build_outputs(self):
        built = self.cargo_unit("one", 1)
        outside = self.put("outside/data", b"x" * 1000)
        downloads = [self.put(path, b"x" * 1000) for path in (
            "cargo/registry/cache/index/old-1.crate", "cargo/registry/src/index/old-1/lib.rs",
            "cargo-registry/cache/index/older-1.crate", "cargo/git/checkouts/repo/revision/lib.rs",
            "gradle/caches/modules-2/files-2.1/group/name/1/hash/name.jar",
            "gradle/caches/modules-2/files-2.1/group/name/2/hash/name.jar",
        )]
        for index, path in enumerate(downloads, 1):
            os.utime(path, (index, 100 - index))
        link = self.root / "cargo/registry/src/index/link"
        link.symlink_to(outside.parent, target_is_directory=True)

        def usage(root):
            return SimpleNamespace(used=sum(path.lstat().st_size for path in root.rglob("*") if path.is_file() and not path.is_symlink()))

        with patch.object(Path, "is_mount", return_value=True), patch.object(gpui.subprocess, "run"):
            with patch.object(gpui.shutil, "disk_usage", side_effect=usage):
                gpui.prune_sticky(self.root, budget=5500)
            self.assertEqual([path.exists() for path in downloads], [False, False, True, True, True, True])
            self.assertTrue(built.exists())
            with patch.object(gpui.shutil, "disk_usage", return_value=SimpleNamespace(used=5000)):
                gpui.prune_sticky(self.root, budget=4000)
            self.assertEqual([path.exists() for path in downloads], [False] * 5 + [True])
            self.assertFalse(built.exists())
        self.assertTrue(link.is_symlink())
        self.assertTrue(outside.exists())

    def test_save_preserves_transitive_dependencies_clippy_profiles_and_all_active_batches(self):
        old_script = self.cargo_unit("core", 1, "build-script-build")
        old_lib = self.cargo_unit("core", 2, dependencies=[1])
        consumer = self.cargo_unit("untouched", 3, dependencies=[2])
        clippy = self.cargo_unit("core", 4, profile=2)
        script = self.cargo_unit("core", 5, "build-script-build")
        first = self.cargo_unit("core", 6, dependencies=[5])
        second = self.cargo_unit("core", 7, dependencies=[5])
        stale = self.cargo_unit("core", 8)
        other_test = self.cargo_unit("core", 9, "test-integration-test-other")
        stale_test = self.cargo_unit("core", 10, "test-lib-core")
        test = self.cargo_unit("core", 11, "test-lib-core")
        active = {first, second, script, test}
        with patch.object(gpui, "target_root", return_value=self.target.parent):
            gpui.prune_stale_artifacts(active)
        for path in active | {old_lib, old_script, consumer, clippy, other_test}:
            self.assertTrue(path.is_file(), path)
        for path in (stale, stale_test):
            self.assertFalse(path.parent.parent.exists(), path)

    def test_legacy_save_removes_only_superseded_dependency_hash_and_sidecars(self):
        current = self.cargo_unit("core", 1, legacy=True)
        old = self.cargo_unit("core", 2, legacy=True)
        other = self.cargo_unit("untouched", 3, legacy=True)
        self.cargo_unit("core", 4, "build-script-build", legacy=True)
        current_script = self.put(self.target / "build/core-0000000000000004/build-script-build")
        self.cargo_unit("core", 5, "build-script-build", legacy=True)
        old_script = self.put(self.target / "build/core-0000000000000005/build-script-build")
        sidecars = [self.put(old.parent / name) for name in (
            "libcore-0000000000000002.rmeta", "core-0000000000000002.d", "core-0000000000000002.0.rcgu.o",
        )]
        with patch.object(gpui, "target_root", return_value=self.target.parent):
            gpui.prune_stale_artifacts({current, current_script})
        for path in [
            old,
            *sidecars,
            old_script.parent,
            self.target / ".fingerprint/core-0000000000000002",
            self.target / ".fingerprint/core-0000000000000005",
        ]:
            self.assertFalse(path.exists(), path)
        for path in [
            current,
            current_script,
            other,
            self.target / ".fingerprint/core-0000000000000001",
            self.target / ".fingerprint/core-0000000000000004",
        ]:
            self.assertTrue(path.exists(), path)

    def test_bundle_cache_removes_native_tests_and_keeps_the_app_build_fresh(self):
        self.put("Cargo.toml", (
            '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n'
            '[[bin]]\nname="ardia"\npath="src/main.rs"\n'
            '[dependencies]\nhelper={path="helper"}\n[dev-dependencies]\nfixture={path="fixture"}\n'
        ).encode())
        for name in ("helper", "fixture"):
            self.put(f"{name}/Cargo.toml", f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"\n'.encode())
            self.put(f"{name}/src/lib.rs", b'pub fn answer() -> u32 { 42 }')
        self.put("build.rs", b'fn main() { println!("cargo:rerun-if-changed=build.rs"); }')
        self.put("src/lib.rs", b'pub fn answer() -> u32 { helper::answer() }')
        self.put("src/main.rs", b'fn main() { println!("{}", app::answer()); }')
        self.put("tests/native.rs", b'#[test] fn check() { assert_eq!(app::answer(), fixture::answer()); }')
        cargo = self.scratch_cargo([])
        flags = ["--locked", "-p", "app", "--message-format=json-render-diagnostics"]
        with patch.dict(os.environ, CARGO_INCREMENTAL="0", CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_DEV_CODEGEN_UNITS="128"):
            native = cargo(["cargo", "test", "--no-run", *flags])
            stale = {Path(path) for row in map(json.loads, native.splitlines())
                     if row.get("profile", {}).get("test") or row.get("target", {}).get("name") == "fixture"
                     for path in row["filenames"]}
            self.assertTrue(stale and all(path.exists() for path in stale))
            build = ["cargo", "build", *flags]
            messages = cargo(build)
            for incomplete in ("\n".join(messages.splitlines()[:-1]), '{"reason":"build-finished","success":true}'):
                with self.assertRaises(ValueError):
                    gpui.prune_bundle(self.put("bundle.jsonl", incomplete.encode()))
                self.assertTrue(all(path.exists() for path in stale))
            native_state = self.put("target/macos-incremental/app-1/session/query-cache.bin")
            gpui.prune_bundle(self.put("bundle.jsonl", messages.encode()))
            self.assertFalse(native_state.exists())
            self.assertFalse([path for path in stale if path.exists()])
            records = [row for row in map(json.loads, cargo(build).splitlines()) if row["reason"] == "compiler-artifact"]
            self.assertEqual([row["target"]["name"] for row in records if not row["fresh"]], [])
            app, = [row["executable"] for row in records if row["target"]["name"] == "ardia"]
            self.assertEqual(subprocess.check_output([app]), b"42\n")

    def test_prune_release_drops_stale_units_and_keeps_dsym_and_fresh_rebuild(self):
        self.put("Cargo.toml", b"""
[package]
name = "app"
version = "0.1.0"
edition = "2021"
[dependencies]
helper = { path = "helper" }
[dev-dependencies]
fixture = { path = "fixture" }
[[bin]]
name = "ardia"
path = "src/main.rs"
""")
        for name in ("helper", "fixture"):
            self.put(f"{name}/Cargo.toml", f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"\n'.encode())
            self.put(f"{name}/src/lib.rs", b'pub fn answer() -> u32 { 42 }')
        self.put("build.rs", b'fn main() { println!("cargo:rerun-if-changed=build.rs"); }')
        self.put("src/lib.rs", b'pub fn answer() -> u32 { helper::answer() }')
        self.put("src/main.rs", b'fn main() { println!("{}", app::answer()); }')
        self.put("tests/native.rs", b'#[test] fn check() { assert_eq!(app::answer(), fixture::answer()); }')
        cargo = self.scratch_cargo([])
        flags = ["--locked", "--release", "-p", "app", "--message-format=json-render-diagnostics"]
        with patch.dict(os.environ, CARGO_INCREMENTAL="0"):
            stale_out = cargo(["cargo", "test", "--no-run", *flags])
            stale = {Path(path) for row in map(json.loads, stale_out.splitlines())
                     if row.get("profile", {}).get("test") or row.get("target", {}).get("name") == "fixture"
                     for path in row["filenames"]}
            self.assertTrue(stale and all(path.exists() for path in stale))
            build = ["cargo", "build", *flags]
            messages = cargo(build)
            target_dir = self.root / "target"
            dsym = target_dir / "release" / "ardia.dSYM" / "Contents" / "Info.plist"
            dsym.parent.mkdir(parents=True, exist_ok=True)
            dsym.write_bytes(b"plist")
            for incomplete in ("\n".join(messages.splitlines()[:-1]), '{"reason":"build-finished","success":true}'):
                with self.assertRaises(ValueError):
                    gpui.prune_release(self.put("release.jsonl", incomplete.encode()), target_dir, "release")
                self.assertTrue(all(path.exists() for path in stale))
            gpui.prune_release(self.put("release.jsonl", messages.encode()), target_dir, "release")
            self.assertFalse([path for path in stale if path.exists()])
            self.assertTrue(dsym.is_file())
            records = [row for row in map(json.loads, cargo(build).splitlines()) if row["reason"] == "compiler-artifact"]
            self.assertEqual([row["target"]["name"] for row in records if not row["fresh"]], [])
            app, = [row["executable"] for row in records if row["target"]["name"] == "ardia"]
            self.assertEqual(subprocess.check_output([app]), b"42\n")

    def test_legacy_fingerprint_layout_preserves_promoted_library_units(self):
        profile = self.root / "target" / "x86_64-unknown-linux-gnu" / "release"
        lib_digest = "1111111111111111"
        dep_digest = "2222222222222222"
        stale_digest = "3333333333333333"
        dep_fp = 0x0102030405060708
        lib_fp = 0x1112131415161718
        stale_fp = 0x2122232425262728
        for pkg, digest, stem, fp, deps in (
            ("base", dep_digest, "lib-base", dep_fp, []),
            ("app-host", lib_digest, "lib-ardia_app_host", lib_fp, [[0, "base", 0, dep_fp]]),
            ("unused", stale_digest, "lib-unused", stale_fp, []),
        ):
            fp_dir = profile / ".fingerprint" / f"{pkg}-{digest}"
            fp_dir.mkdir(parents=True, exist_ok=True)
            (fp_dir / f"{stem}.json").write_text(
                json.dumps({"profile": 1, "compile_kind": 0, "deps": deps}), encoding="utf-8",
            )
            (fp_dir / stem).write_text(fp.to_bytes(8, "little").hex(), encoding="utf-8")
        (profile / "deps").mkdir(parents=True, exist_ok=True)
        promoted_so = profile / "libardia_app_host.so"
        promoted_so.write_bytes(b"elf-host")
        (profile / "deps" / f"libardia_app_host-{lib_digest}.so").write_bytes(b"elf-host")
        (profile / "deps" / f"libbase-{dep_digest}.rlib").write_bytes(b"rlib-base")
        (profile / "deps" / f"libunused-{stale_digest}.rlib").write_bytes(b"rlib-unused")
        gpui.prune_stale_artifacts({promoted_so}, [profile], complete_graph=True)
        self.assertTrue((profile / ".fingerprint" / f"app-host-{lib_digest}").is_dir())
        self.assertTrue((profile / ".fingerprint" / f"base-{dep_digest}").is_dir())
        self.assertTrue((profile / "deps" / f"libardia_app_host-{lib_digest}.so").is_file())
        self.assertTrue((profile / "deps" / f"libbase-{dep_digest}.rlib").is_file())
        self.assertFalse((profile / ".fingerprint" / f"unused-{stale_digest}").exists())
        self.assertFalse((profile / "deps" / f"libunused-{stale_digest}.rlib").exists())

    def test_sticky_package_graphs_stay_fresh_after_forced_eviction(self):
        self.put("Cargo.toml", b"""
[package]
name = "app-host"
version = "0.1.0"
edition = "2021"
[lib]
name = "ardia_app_host"
crate-type = ["cdylib", "rlib"]
[[bin]]
name = "ardia-update-verify"
path = "src/main.rs"
[profile.ci-package]
inherits = "release"
[dependencies]
base = { path = "base" }
unused = { path = "unused", optional = true }
""")
        for name in ("base", "unused"):
            self.put(f"{name}/Cargo.toml", f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"'.encode())
            self.put(f"{name}/src/lib.rs", b"pub fn check() {}")
        self.put("src/lib.rs", b"pub fn check() { base::check() }")
        self.put("src/main.rs", b"fn main() { base::check() }")
        self.put("build.rs", b'fn main() { println!("cargo:rerun-if-changed=build.rs"); }')
        cargo = self.scratch_cargo([])
        target = cargo(["rustc", "-vV"]).split("host: ")[1].splitlines()[0]
        flags = ["cargo", "build", "--locked", "--target", target, "--message-format=json-render-diagnostics"]
        verify = [*flags, "--release", "--quiet", "--bin", "ardia-update-verify", "--target-dir", "core-rs-target"]
        for target_dir, profile, incremental in (
            ("target", "ci-package", "1"),
            ("target-zigbuild", "ci-package", "1"),
            ("target-zigbuild", "release", "0"),
        ):
            with self.subTest(target_dir=target_dir, profile=profile), patch.dict(os.environ, CARGO_INCREMENTAL=incremental):
                other_dir = "target-zigbuild" if target_dir == "target" else "target"
                other_unit = self.put(f"{other_dir}/x86_64-unknown-linux-gnu/ci-package/deps/libother-0000000000000001.rlib")
                app = [*flags, "--profile", profile, "--lib", "--target-dir", target_dir]
                obsolete = [Path(path) for row in map(json.loads, cargo([*app, "--features", "unused"]).splitlines())
                            if row.get("target", {}).get("name") == "unused" for path in row["filenames"]]
                self.assertTrue(obsolete and all(path.exists() for path in obsolete))
                messages = [self.put(f"{name}.jsonl", cargo(command).encode()) for name, command in (("app", app), ("verify", verify))]
                cold = self.put(f"{target_dir}/debug/build/other/aaaaaaaaaaaaaaaa/out/old")
                with patch.object(Path, "is_mount", return_value=True), patch.object(gpui.subprocess, "run"), \
                        patch.object(gpui.shutil, "disk_usage", return_value=SimpleNamespace(used=1)):
                    gpui.prune_sticky(self.root, budget=0, package_messages=messages)
                self.assertFalse(cold.exists())
                self.assertFalse(any(path.exists() for path in obsolete))
                self.assertFalse(other_unit.exists())
                for command in (app, verify):
                    rows = [row for row in map(json.loads, cargo(command).splitlines()) if row["reason"] == "compiler-artifact"]
                    self.assertTrue(rows)
                    self.assertEqual([row["target"]["name"] for row in rows if not row["fresh"]], [])
                other_keep = self.put(f"{other_dir}/x86_64-unknown-linux-gnu/ci-package/deps/libkeep-0000000000000002.rlib")
                with patch.object(Path, "is_mount", return_value=False), patch.object(gpui.subprocess, "run"):
                    gpui.prune_sticky(self.root, package_messages=messages)
                self.assertTrue(other_keep.exists())

    def test_package_pruning_tracks_the_promoted_library_and_keeps_the_next_build_fresh(self):
        self.put("Cargo.toml", (
            '[package]\nname="app-host"\nversion="0.1.0"\nedition="2021"\n'
            '[lib]\nname="ardia_app_host"\ncrate-type=["cdylib","rlib"]\n[profile.ci-package]\ninherits="release"\n'
            '[dependencies]\ncommon={path="common"}\n[features]\nnew=["common/new"]\n'
        ).encode())
        self.put("common/Cargo.toml", b'[package]\nname="common"\nversion="0.1.0"\nedition="2021"\n[features]\nnew=[]\n')
        self.put("common/src/lib.rs", b"pub fn test() {}")
        self.put("src/lib.rs", b"pub fn test() { common::test() }")
        self.put("build.rs", b'fn main() { println!("cargo:rerun-if-changed=build.rs"); }')
        cargo = self.scratch_cargo([])
        target = cargo(["rustc", "-vV"]).split("host: ")[1].splitlines()[0]
        command = ["cargo", "build", "--locked", "--target", target, "--profile", "ci-package", "--message-format=json-render-diagnostics"]
        old = cargo(command)
        command.extend(["--features", "new"])
        current = cargo(command)
        with patch.object(gpui, "target_root", return_value=self.target.parent):
            gpui.prune_package(self.put("app.jsonl", current.encode()), target, "ci-package")

        def outputs(log):
            return {Path(name) for line in log.splitlines() for name in json.loads(line).get("filenames", ())}

        promoted = {
            path for path in outputs(current)
            if path.parent == self.target.parent / target / "ci-package" and path.suffix in {".dll", ".rlib", ".dylib", ".so"}
        }
        self.assertTrue(promoted)
        for path in promoted:
            self.assertFalse(path.exists(), path)
        obsolete = outputs(old) - outputs(current)
        self.assertTrue(obsolete)
        for path in obsolete:
            self.assertFalse(path.exists(), path)
        for message in map(json.loads, cargo(command).splitlines()):
            if message["reason"] == "compiler-artifact":
                self.assertTrue(message["fresh"], message)
        for path in promoted:
            self.assertTrue(path.is_file(), path)

    def test_package_pruning_drops_previous_profile_units_and_keeps_next_build_fresh(self):
        self.put("Cargo.toml", (
            '[package]\nname="app-host"\nversion="0.1.0"\nedition="2021"\n'
            '[lib]\nname="ardia_app_host"\ncrate-type=["cdylib","rlib"]\n[profile.ci-package]\ninherits="release"\n'
            '[dependencies]\ncommon={path="common"}\n'
        ).encode())
        self.put("common/Cargo.toml", b'[package]\nname="common"\nversion="0.1.0"\nedition="2021"\n')
        self.put("common/src/lib.rs", b"pub fn test() {}")
        self.put("src/lib.rs", b"pub fn test() { common::test() }")
        cargo = self.scratch_cargo([])
        target = cargo(["rustc", "-vV"]).split("host: ")[1].splitlines()[0]
        command = ["cargo", "build", "--locked", "--target", target, "--profile", "ci-package", "--message-format=json-render-diagnostics"]
        with patch.dict(os.environ, {"CARGO_PROFILE_CI_PACKAGE_OPT_LEVEL": "1"}):
            old = cargo(command)
        with patch.dict(os.environ, {"CARGO_PROFILE_CI_PACKAGE_OPT_LEVEL": "0"}):
            current = cargo(command)
        with patch.object(gpui, "target_root", return_value=self.target.parent):
            gpui.prune_package(self.put("app.jsonl", current.encode()), target, "ci-package")

        def outputs(log):
            return {Path(name) for line in log.splitlines() for name in json.loads(line).get("filenames", ())}

        obsolete = outputs(old) - outputs(current)
        self.assertTrue(obsolete)
        for path in obsolete:
            self.assertFalse(path.exists(), path)
        with patch.dict(os.environ, {"CARGO_PROFILE_CI_PACKAGE_OPT_LEVEL": "0"}):
            for message in map(json.loads, cargo(command).splitlines()):
                if message["reason"] == "compiler-artifact":
                    self.assertTrue(message["fresh"], message)

    def test_package_pruning_removes_unselected_units_and_windows_msvc_sidecars(self):
        root = self.target.parent
        for target, profile in (("aarch64-pc-windows-msvc", "ci-package"), ("x86_64-pc-windows-msvc", "release")):
            self.target = root / profile
            orphaned_host = self.cargo_unit("macro", 1)
            obsolete = self.cargo_unit("macro", 2)
            host = self.cargo_unit("macro", 3)
            active_host_dep = self.cargo_unit("shared_macro", 9)
            self.target = root / target / profile
            untouched = self.cargo_unit("untouched", 4, dependencies=[1])
            stale = self.cargo_unit("core", 5, legacy=True)
            stale_hash = f"{5:016x}"
            stale_sidecars = [
                self.put(self.target / f"deps/core-{stale_hash}{ext}")
                for ext in (".pdb", ".exp", ".ilk", ".01.rcgu.obj")
            ]
            current = self.cargo_unit("core", 6, dependencies=[9], legacy=True)
            current_hash = f"{6:016x}"
            current_pdb = self.put(self.target / f"deps/core-{current_hash}.pdb")
            script = self.cargo_unit("core", 7, "run-build-script-build")
            old_script = self.cargo_unit("core", 8, "run-build-script-build")
            disposable = [self.put(tree / name) for tree in (root / profile, self.target) for name in (
                "ardia_app_host.d", "deps/foo.d", "deps/foo.rcgu.obj",
            )]
            generated = self.put(self.target / "build/native/1234/out/generated.d")
            dll = self.put(self.target / "deps/ardia_app_host.dll")
            promoted = self.target / dll.name
            os.link(dll, promoted)
            library = self.put(self.target / "ardia_app_host.dll.lib")
            app_pdb = self.put(self.target / "ardia_app_host.pdb")
            log = self.put("app.jsonl", ("\n".join([
                self.message("compiler-artifact", "host", filenames=[str(promoted), str(library)]),
                self.message("compiler-artifact", "macro", filenames=[str(host)], fresh=True),
                self.message("compiler-artifact", "core", filenames=[str(current)]),
                self.message("build-script-executed", "core", out_dir=str(script.parent)),
            ]) + "\n").encode())
            with patch.object(gpui, "target_root", return_value=root):
                with self.assertRaisesRegex(ValueError, "missing successful"):
                    gpui.prune_package(log, target, profile)
                self.assertTrue(stale.exists())
                with log.open("a") as stream:
                    print(json.dumps({"reason": "build-finished", "success": True}), file=stream)
                gpui.prune_package(log, target, profile)
            for path in (host, active_host_dep, current, current_pdb, script, generated, library, dll, app_pdb):
                self.assertTrue(path.is_file(), path)
            for path in (orphaned_host, obsolete, untouched, stale, *stale_sidecars, old_script, promoted, *disposable):
                self.assertFalse(path.exists(), path)

    def test_windows_saves_prune_only_replaced_units_across_both_cargo_layouts(self):
        for legacy in (False, True):
            active, removed, retained = set(), [], []
            for index, suffix in enumerate(("exe", "dll", "lib", "rlib", "rmeta"), 1):
                package = f"win{index}_{legacy}"
                for offset, paths in enumerate((removed, retained)):
                    number = 10 * index + offset
                    artifact = self.cargo_unit(package, number, legacy=legacy)
                    binary = artifact.with_suffix(f".{suffix}")
                    artifact.rename(binary)
                    paths.append(binary)
                    if suffix == "dll":
                        paths.append(self.put(str(binary) + ".lib"))
                    if offset:
                        active.add(binary)
            untouched = self.cargo_unit("other", 99, legacy=legacy)
            with self.subTest(legacy=legacy), patch.object(gpui, "target_root", return_value=self.target.parent):
                gpui.prune_stale_artifacts(active)
                for path in removed:
                    self.assertFalse(path.exists(), path)
                for path in retained + [untouched]:
                    self.assertTrue(path.exists(), path)

    def test_full_windows_cache_keeps_promoted_binaries_and_transitive_inputs_only(self):
        script = self.cargo_unit("helper", 1, "build-script-build")
        lib = self.cargo_unit("core", 2, dependencies=[1])
        live = self.cargo_unit("app", 3, "bin-ardia", dependencies=[2]).parent / "ardia.exe"
        old = self.cargo_unit("app", 4, "bin-ardia", profile=2).parent / "ardia.exe"
        inactive = self.cargo_unit("portable", 5, "lib-portable")
        test = self.cargo_unit("demo", 6, "test-lib-demo")
        self.put(live, b"active")
        self.put(old, b"unused")
        promoted = self.put(self.target / "ardia.exe", b"active")
        with patch.object(gpui, "workspace_executable_targets", return_value={}):
            active = {promoted, test}
            gpui.prune_stale_artifacts(active, test_cache=True)
            self.assertIn(live, active)
            self.assertFalse(old.exists())
            self.assertTrue(inactive.exists())
            self.put(promoted, b"active")
            gpui.prune_stale_artifacts({promoted, test}, complete_graph=True)
        for path in (test, live, script, lib):
            self.assertTrue(path.exists(), path)
        for path in (inactive, old, promoted):
            self.assertFalse(path.exists(), path)

    def test_windows_cache_retires_portable_tests_only_after_packing_and_reuses_focused_targets(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["crates/*"]\n')
        packages = ["covered", "portable", "gpui_windows"]
        for pkg in packages:
            self.put(f"crates/{pkg}/Cargo.toml", f'[package]\nname="{pkg}"\nversion="0.1.0"\nedition="2021"'.encode())
            self.put(f"crates/{pkg}/src/lib.rs", b"#[cfg(windows)]\n#[test]\nfn native() {}")
        self.put("crates/portable/tests/shared.rs", b"#[test] fn portable() {}")
        self.put("crates/gpui_windows/tests/backend.rs", b"#[test] fn backend() {}")
        commands = []
        cargo = self.scratch_cargo(commands)
        for mode in ("all", "mixed"):
            portable = ["portable"] if mode == "mixed" else []
            packed = set()

            def pack(files, archive, root):
                for path in files:
                    self.assertTrue(path.exists())
                    packed.add(path)
                return ""

            with self.subTest(mode=mode), patch.object(gpui, "capture", side_effect=cargo), \
                    patch.object(gpui, "windows_harnesses", return_value=[]), \
                    patch.object(gpui, "pack_windows_tests", side_effect=pack), \
                    patch.object(gpui, "run_doctests", return_value=(2, 0)), contextlib.redirect_stdout(io.StringIO()):
                gpui.build_windows_tests(packages, self.root / mode, run_harnesses=mode, portable_packages=portable,
                                         root=self.root, prune_stale=True)
                manifest = json.loads((self.root / mode / "manifest.json").read_text())
                self.assertEqual(manifest["doctests"], 2)
                paths = {row[1]: self.root / row[3] for row in manifest["standard"]}
                self.assertIn("shared", paths)
                self.assertIn("backend", paths)
                self.assertTrue(set(paths.values()) <= packed)
                self.assertFalse(paths.pop("shared").exists())
                self.assertTrue(all(path.exists() for path in paths.values()))
                gpui.build_windows_tests(packages, self.root / "focused", run_harnesses="focused",
                                         root=self.root, prune_stale=True, full_windows=True)
                warm = [json.loads(line) for line in cargo(commands[-1]).splitlines()]
                self.assertTrue(all(msg["fresh"] for msg in warm if msg["reason"] == "compiler-artifact"))

    def test_retiring_unselected_windows_tests_keeps_the_focused_build_fresh(self):
        self.put("Cargo.toml", b'[package]\nname="demo"\nversion="0.1.0"\nedition="2021"\n')
        self.put("src/lib.rs", b"#[test] fn portable() {}")
        self.put("src/main.rs", b"fn main() {}")
        self.put("tests/portable.rs", b"#[test] fn portable() {}")
        self.put("tests/attached.rs", b"#[test] fn attached() {}")
        cargo = self.scratch_cargo([])
        command = ["cargo", "test", "--no-run", "--message-format=json", "--test", "attached"]
        with patch.object(gpui, "target_root", return_value=self.target.parent):
            full = [json.loads(line) for line in cargo([*command[:-2], "--lib", "--bins", "--tests"]).splitlines()]
            retired = [Path(item["executable"]) for item in full if item.get("executable")
                       and item["profile"]["test"] and item["target"]["name"] != "attached"]
            self.assertEqual(len(retired), 3)
            active = set()
            for line in cargo(command).splitlines():
                gpui.collect_artifacts(json.loads(line), active)
            gpui.prune_stale_artifacts(active, focused_packages={"demo"})
            for path in retired:
                self.assertFalse(path.exists(), path)
            self.assertTrue(active and all(path.exists() for path in active))
            for line in cargo(command).splitlines():
                record = json.loads(line)
                if record["reason"] == "compiler-artifact":
                    self.assertTrue(record["fresh"], record)

    def test_focused_pruning_respects_retained_dependencies_and_non_test_units(self):
        for legacy in (False, True):
            package = f"demo-{legacy}"
            kept = [self.cargo_unit(package, number, name, legacy=legacy) for number, name in enumerate((
                "test-lib-demo", "test-bin-demo", "bin-demo", "lib-demo", "build-script-build", "run-build-script-build",
            ), 1)]
            kept.append(self.cargo_unit("consumer", 7, dependencies=[2], legacy=legacy))
            kept.append(self.cargo_unit("unrelated", 8, "test-bin-other", legacy=legacy))
            unused = self.cargo_unit(package, 9, "test-integration-test-old", legacy=legacy)
            gpui.prune_stale_artifacts({kept[0]}, [self.target], focused_packages={package})
            self.assertFalse(unused.exists())
            for path in kept:
                self.assertTrue(path.exists(), path)

    def test_nested_windows_orphans_require_a_matching_hash_and_no_owner(self):
        def binary(number):
            return self.put(self.target / f"build/demo/{number:016x}/out/demo-{number:016x}.exe")

        active, orphan, empty, generated, legacy, unknown, protected = map(binary, range(1, 8))
        (empty.parent.parent / "fingerprint").mkdir()
        self.put(generated.parent.parent / "run/stdout")
        self.put(self.target / ".fingerprint/demo-0000000000000005/test-bin-demo")
        self.put(unknown.parent.parent / "fingerprint/unrecognized")
        helper = self.put(orphan.parent / "build_script_build.exe")
        mismatch = self.put(orphan.parent / "demo-000000000000000a.exe")
        library = self.put(orphan.with_suffix(".rlib"))
        link = orphan.parent / "linked-0000000000000002.exe"
        link.symlink_to(active)
        gpui.prune_compiler_outputs(self.target)
        self.assertTrue(orphan.exists())
        gpui.prune_compiler_outputs(self.target, test_artifacts={active, protected.parent})
        for path in (orphan, empty):
            self.assertFalse(path.exists(), path)
        for path in (active, generated, legacy, unknown, protected, helper, mismatch, library, link):
            self.assertTrue(path.exists(), path)

    def test_windows_reports_other_extensions_and_only_strips_matching_test_sidecars(self):
        exe = self.cargo_unit("demo", 1, "test-bin-demo").with_suffix(".exe")
        self.put(exe)
        sidecars = [self.put(exe.with_suffix(ext)) for ext in (".pdb", ".exp", ".ilk")]
        kept = [self.put(exe.with_suffix(ext)) for ext in (".rlib", ".rmeta", ".dll")]
        kept.append(self.put(exe.parent / "helper.pdb"))
        kept.append(self.put(exe.with_suffix(".lib"), b"x" * 2**20))
        for incremental, debug in (("1", "0"), ("0", "1"), ("0", "0")):
            output = io.StringIO()
            with patch.dict(os.environ, CARGO_INCREMENTAL=incremental, CARGO_PROFILE_TEST_DEBUG=debug), \
                    contextlib.redirect_stdout(output):
                gpui.prune_compiler_outputs(self.target, test_artifacts={exe, *sidecars})
            self.assertIn("retained other: .lib 1.0 MiB", output.getvalue())
            for path in sidecars:
                self.assertEqual(path.exists(), incremental != "0" or debug != "0")
            for path in [exe, *kept]:
                self.assertTrue(path.exists(), path)
        self.assertIn("removed test sidecars:", output.getvalue())

    def test_windows_orphan_exes_require_no_fingerprint_or_active_artifact(self):
        deps = self.target / "deps"
        active, untouched, orphan, linked = [
            self.put(deps / f"test_name-{index:016x}.exe") for index in range(1, 5)
        ]
        self.put(self.target / ".fingerprint/other-package-0000000000000002/test-integration-test-test_name")
        symlink = deps / "link-0000000000000005.exe"
        symlink.symlink_to(linked)
        untracked = self.put(deps / "helper.exe")
        nested = self.cargo_unit("demo", 6).with_suffix(".exe")
        self.put(nested)
        alias = self.put(deps / "demo-0000000000000006.exe")
        self.put(self.target / "build/demo/0000000000000003/out/leftover.d")
        active.write_bytes(b"x" * 2**20)
        orphan.write_bytes(b"x" * 2**19)
        gpui.prune_compiler_outputs(self.target)
        self.assertTrue(orphan.exists())
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            gpui.prune_compiler_outputs(self.target, test_artifacts={active, linked})
        self.assertIn("1.0 MiB active, 0.5 MiB orphaned and removed", output.getvalue())
        self.assertIn("retained inactive .exe", output.getvalue())
        self.assertFalse(orphan.exists())
        for path in (active, untouched, linked, symlink, untracked, nested, alias):
            self.assertTrue(path.exists(), path)

    def test_macos_prunes_only_inactive_matching_promoted_bin_copies(self):
        active = {self.target / "active"}
        keep = []
        for i, name in enumerate(("active", "different", "generated", "linked", "copy", "hard-link"), 1):
            stem = "run-build-script-build" if name == "generated" else f"bin-{name}"
            hashed = self.cargo_unit("demo", i, stem)
            original = self.put(hashed.parent / name.replace("-", "_"), b"app")
            original.chmod(0o755)
            promoted = self.target / name
            if name == "linked":
                promoted.symlink_to(original)
            elif name == "hard-link":
                os.link(original, promoted)
            else:
                self.put(promoted, b"alt" if name == "different" else b"app").chmod(0o755)
            keep.extend([hashed, original])
            if name not in ("copy", "hard-link"):
                keep.append(promoted)
        gpui.prune_compiler_outputs(self.target, test_artifacts=active, macos=True)
        for path in keep:
            self.assertTrue(path.exists(), path)
        for name in ("copy", "hard-link"):
            self.assertFalse((self.target / name).exists())

    @unittest.skipIf(sys.platform == "win32", "extensionless Cargo executables")
    def test_cargo_repromotes_copied_inactive_bin_twice_without_recompiling(self):
        self.put("Cargo.toml", (
            '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n'
            '[[bin]]\nname="ardia"\npath="src/main.rs"\ntest=false\n'
        ).encode())
        self.put("src/main.rs", b'fn main() { println!("ok"); }')
        self.put("tests/integration.rs", (
            b'#[test] fn runs() { let output = std::process::Command::new(env!("CARGO_BIN_EXE_ardia")).output().unwrap();'
            b'assert!(output.status.success()); assert_eq!(output.stdout, b"ok\\n"); }'
        ))
        cargo = self.scratch_cargo([])
        command = ["cargo", "test", "--no-run", "--message-format=json"]
        cargo(command)
        app = self.target / "ardia"
        original, = self.target.glob("build/app/*/out/ardia")
        test, = (path for path in self.target.glob("build/app/*/out/integration-*") if not path.suffix)
        for _ in range(2):
            app.unlink()
            shutil.copy2(original, app)
            self.assertFalse(original.samefile(app))
            gpui.prune_compiler_outputs(self.target, test_artifacts={test}, macos=True)
            self.assertFalse(app.exists())
            self.assertTrue(original.is_file())
            records = [json.loads(line) for line in cargo(command).splitlines()]
            self.assertTrue(any(record.get("executable") == str(app) for record in records))
            for record in records:
                if record["reason"] == "compiler-artifact":
                    self.assertTrue(record["fresh"], record)
            subprocess.run([test], cwd=self.root, check=True)

    def test_macos_prunes_only_unowned_executables_and_compiler_scratch(self):
        deps = self.target / "deps"
        active, other, orphan, data = [self.put(deps / f"demo-{i:016x}") for i in range(1, 5)]
        fingerprint = self.put(self.target / f".fingerprint/other-{2:016x}/test-lib-other")
        nested = self.put(self.target / f"build/demo/{5:016x}/out/demo-{5:016x}")
        generated = self.put(self.target / f"build/demo/{6:016x}/out/demo-{6:016x}")
        self.put(generated.parent.parent / "run/stdout")
        live = self.cargo_unit("demo", 7, "test-lib-demo")
        helper = self.put(nested.parent / "helper")
        script = self.cargo_unit("demo", 9, "run-build-script-build")
        link = deps / f"demo-{8:016x}"
        link.symlink_to(active)
        for path in (active, other, orphan, nested, generated, live, helper):
            path.chmod(0o755)
        keep = [active, other, data, fingerprint, generated, live, helper, link, self.put(generated.with_suffix(".d"))]
        keep.append(self.put(script.with_suffix(".d")))
        keep.extend(self.put(live.with_suffix(ext)) for ext in (".rlib", ".rmeta", ".dylib"))
        drop = [orphan, nested, self.put(self.target / "demo.d"), self.put(active.with_suffix(".d")),
                self.put(live.with_suffix(".rcgu.o"))]
        with contextlib.redirect_stdout(io.StringIO()) as output:
            gpui.prune_compiler_outputs(self.target, test_artifacts={active}, macos=True)
        for path in keep + drop:
            self.assertEqual(path.exists(), path in keep, path)
        self.assertIn("macOS compiler outputs", output.getvalue())
        self.assertIn("macOS retained inactive executables", output.getvalue())
        self.assertIn("orphaned and removed", output.getvalue())

    def test_native_test_cache_prunes_old_profiles_and_repromotes_the_live_app_without_compiling(self):
        self.put("Cargo.toml", (
            '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n'
            '[[bin]]\nname="ardia"\npath="src/main.rs"\ntest=false\n'
            '[dependencies]\nhelper={path="helper"}\n'
        ).encode())
        self.put("helper/Cargo.toml", b'[package]\nname="helper"\nversion="0.1.0"\nedition="2021"\n')
        self.put("helper/src/lib.rs", b'pub fn answer() -> u32 { 42 }')
        self.put("src/main.rs", b'fn main() { println!("{}", helper::answer()); }')
        self.put("tests/other.rs", b'#[test] fn other() { assert_eq!(helper::answer(), 42); }')
        self.put("tests/run.rs", (
            b'#[test] fn runs() { let output = std::process::Command::new(env!("CARGO_BIN_EXE_ardia")).output().unwrap();'
            b'assert!(output.status.success()); assert_eq!(output.stdout, b"42\\n"); }'
        ))
        cargo = self.scratch_cargo([])
        app = self.target / ("ardia.exe" if sys.platform == "win32" else "ardia")
        originals = f"build/app/*/out/{app.name}"

        def artifacts(*args):
            env = {key: value for key, value in os.environ.items()
                   if not key.startswith(("CARGO_PROFILE_DEV_", "CARGO_PROFILE_TEST_"))}
            output = cargo(["cargo", *args, "--message-format=json"], env=env)
            records = [json.loads(line) for line in output.splitlines() if line.startswith("{")]
            return [record for record in records if record["reason"] == "compiler-artifact"]

        profiles = {f"CARGO_PROFILE_{name}_{key}": value for name in ("DEV", "TEST")
                    for key, value in (("DEBUG", "0"), ("CODEGEN_UNITS", "128"))}
        with patch.object(gpui, "capture", side_effect=cargo), patch.dict(os.environ, profiles, CARGO_INCREMENTAL="0"):
            dev = artifacts("build", "--config", "profile.dev.opt-level=0")
            helper = next(Path(r["filenames"][0]) for r in dev if r["target"]["name"] == "helper")
            first = artifacts("test", "--no-run", "--config", "profile.test.opt-level=0")
            self.assertTrue(any(r["fresh"] and str(helper) in r["filenames"] for r in first))
            old, = self.target.glob(originals)
            self.assertGreater(old.stat().st_size, 0)
            command = ["test", "--test", "run", "--config", "profile.test.opt-level=2"]
            active = set()
            for record in artifacts(*command, "--no-run"):
                gpui.collect_artifacts(record, active)
            self.assertIn(app, active)
            live, = set(self.target.glob(originals)) - {old}
            self.assertNotIn(live, active)
            self.assertNotIn(helper, active)
            gpui.prune_stale_artifacts(active, test_cache=True)
            gpui.prune_compiler_outputs(self.target, test_artifacts=active, macos=sys.platform != "win32")
            self.assertFalse(old.parent.parent.exists())
            self.assertFalse(app.exists())
            self.assertIn(live, active)
            self.assertTrue(live.is_file())
            self.assertTrue(helper.is_file())
            for flags in (["--no-run"], []):
                warm = artifacts(*command, *flags)
                self.assertTrue(any(r.get("executable") == str(app) for r in warm))
                for record in warm:
                    self.assertTrue(record["fresh"], record)
                self.assertTrue(app.is_file())

    def test_native_test_cache_keeps_newest_unselected_and_all_reachable_profiles(self):
        for legacy in (False, True):
            package = f"other-{legacy}"
            paths = [self.cargo_unit(package, i, "test-lib-other", profile=i, legacy=legacy) for i in range(1, 4)]
            for i, path in enumerate(paths, 1):
                folder = self.target / ".fingerprint" / f"{package}-{i:016x}" if legacy else path.parent.parent / "fingerprint"
                os.utime(folder / "test-lib-other.json", (i, i))
            active = self.cargo_unit("current", 4, dependencies=[1], legacy=legacy)
            with patch.object(gpui, "workspace_executable_targets", return_value={}):
                gpui.prune_stale_artifacts({active}, test_cache=True)
            self.assertEqual([path.exists() for path in paths], [True, False, True])

    def test_native_cache_retires_deleted_targets_and_keeps_focused_and_full_builds_fresh(self):
        self.put("Cargo.toml", b'[workspace]\nresolver="2"\nmembers=["app","other"]\n')
        for package in ("app", "other"):
            self.put(f"{package}/Cargo.toml", (
                f'[package]\nname="{package}"\nversion="0.1.0"\nedition="2021"\n'
                '[lib]\ncrate-type=["rlib","cdylib"]\n[features]\nnew=[]\n'
            ).encode())
            self.put(f"{package}/src/lib.rs", b"")
            self.put(f"{package}/tests/keep-me.rs", b"")
            self.put(f"{package}/build.rs", (
                'fn main() { let dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());'
                'std::fs::write(dir.join("generated.d"), "required").unwrap(); }'
            ).encode())
        with (self.root / "app/Cargo.toml").open("a") as manifest:
            manifest.write('[[test]]\nname="gated"\nrequired-features=["new"]\n')
        self.put("app/tests/gated.rs", b"")
        self.put("app/src/bin/live-bin.rs", b'fn main() { println!("{}", cfg!(feature="new")); }')
        deleted = [self.put("app/tests/old.rs", b""), self.put("app/src/bin/old-bin.rs", b"fn main() {}")]
        cargo = self.scratch_cargo([])

        def build(*flags, warm=False):
            active = set()
            for line in cargo(["cargo", "test", "--no-run", "--message-format=json", *flags]).splitlines():
                message = json.loads(line)
                gpui.collect_artifacts(message, active)
                if warm and message["reason"] == "compiler-artifact":
                    self.assertTrue(message["fresh"], message)
            self.assertTrue(active)
            return active

        with patch.object(gpui, "capture", side_effect=cargo), patch.object(gpui, "target_root", return_value=self.target.parent), \
                patch.dict(os.environ, CARGO_INCREMENTAL="0"), contextlib.redirect_stdout(io.StringIO()) as log:
            build("-p", "app", "--features", "new")
            build("--workspace")
            retired = [path.parent.parent for path in self.target.glob("build/app/*/fingerprint/*-old*.json")]
            self.assertEqual(len(retired), 6)
            gated = next(self.target.glob("build/app/*/fingerprint/test-integration-test-gated.json"))
            for path in deleted:
                path.unlink()
            baseline = build("--workspace")
            for focused in (True, False):
                flags = ["-p", "app", "--test", "keep-me"] if focused else ["--workspace"]
                active = build(*flags)
                exe = next(path for path in active if gpui.HASHED_EXECUTABLE.fullmatch(path.name)
                           and path.name.startswith("keep_me-"))
                copy = exe.with_name("keep_me" + exe.suffix)
                os.link(exe, copy)
                untouched = list(self.target.glob("build/other/*/fingerprint/*.json"))
                self.assertTrue(untouched)
                gpui.prune_stale_artifacts(active, focused_packages=set() if focused else {"app", "other"}, test_cache=True)
                gpui.prune_compiler_outputs(self.target, test_artifacts=active, macos=sys.platform != "win32")
                self.assertFalse(copy.exists())
                self.assertEqual(gated.exists(), focused)
                self.assertFalse(any(path.exists() for path in retired))
                self.assertTrue(all(path.exists() for path in [*baseline, *active, *untouched]))
                for path in baseline:
                    if path.name == "out":
                        self.assertEqual((path / "generated.d").read_text(), "required")
                self.assertEqual(build(*flags, warm=True), active)
                self.assertEqual(build("--workspace", warm=True), baseline)
            self.assertEqual(len(list(self.target.glob("build/app/*/fingerprint/bin-live-bin.json"))), 1)
            for category in ("deleted targets", "superseded", "unselected"):
                sizes = re.findall(category + r" ([0-9.]+) MiB", log.getvalue())
                self.assertTrue(any(float(size) > 0 for size in sizes), log.getvalue())
            self.assertIn("duplicate test copies removed", log.getvalue())

    def test_windows_prunes_only_matching_duplicate_test_executables(self):
        live = self.cargo_unit("demo", 1, "test-lib-demo").with_suffix(".exe")
        self.put(live, b"x" * 2**20)
        duplicate = self.put(live.parent / "demo.exe", live.read_bytes())
        other = self.cargo_unit("other", 2, "test-lib-other").with_suffix(".exe")
        self.put(other)
        different = self.put(other.parent / "other.exe", b"keep")
        script = self.cargo_unit("generated", 3, "run-build-script-build").with_suffix(".exe")
        self.put(script)
        generated = self.put(script.parent / "generated.exe")
        with contextlib.redirect_stdout(io.StringIO()) as log:
            gpui.prune_compiler_outputs(self.target, test_artifacts={live})
        self.assertIn("1.0 MiB duplicate test copies removed", log.getvalue())
        self.assertFalse(duplicate.exists())
        for path in (live, other, different, script, generated):
            self.assertTrue(path.exists(), path)

    def test_windows_compiler_pruning_keeps_host_library_tests_and_build_script_outputs_fresh(self):
        self.check_compiler_cache(macos=False)

    def test_macos_compiler_pruning_keeps_host_library_tests_and_build_script_outputs_fresh(self):
        self.check_compiler_cache(macos=True)

    def check_compiler_cache(self, *, macos):
        manifest = self.put("Cargo.toml", (
            '[package]\nname="app-host"\nversion="0.1.0"\nedition="2021"\n'
            '[lib]\nname="ardia_app_host"\ncrate-type=["cdylib","rlib"]\n'
            '[[test]]\nname="fake_engine"\nharness=false\n'
        ).encode())
        self.put("src/lib.rs", b"#[test] fn launch() {}")
        self.put("tests/fake_engine.rs", b"fn main() {}")
        self.put("build.rs", (
            'fn main() { let dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());'
            'std::fs::write(dir.join("generated.d"), "required").unwrap(); }'
        ).encode())
        cargo = self.scratch_cargo([])
        active = set()
        pair = ("app-host", "fake_engine")
        with patch.dict(os.environ, CARGO_INCREMENTAL="0"), patch.object(gpui, "capture", side_effect=cargo) as capture:
            harnesses, tests = gpui.build_all_tests(
                [], [pair], manifest_names={manifest: pair[0]}, active_artifacts=active,
            )
            self.assertIn(pair, harnesses)
            self.assertIn("ardia_app_host", {entry[1] for entry in tests})
            self.assertTrue(any(path.suffix in {".dylib", ".so", ".dll"} for path in active))
            generated = next(self.target.rglob("generated.d"))
            disposable = [path for path in self.target.rglob("*.d") if path != generated]
            disposable.append(self.put("target/debug/deps/demo.rcgu.o"))
            disposable.append(self.put("target/debug/deps/demo.rcgu.obj"))
            self.assertGreater(len(disposable), 1)
            gpui.prune_orphaned_build_units(self.target, float("inf"))
            gpui.prune_compiler_outputs(self.target, test_artifacts=active, macos=macos)
            self.assertTrue(generated.exists())
            self.assertFalse(any(path.exists() for path in disposable))
            for path in active:
                self.assertTrue(path.exists(), path)
            warm = [json.loads(line) for line in cargo(capture.call_args.args[0]).splitlines()]
            for record in warm:
                if record["reason"] == "compiler-artifact":
                    self.assertTrue(record["fresh"], record)

    def test_focused_batches_skip_disabled_binaries_and_libraries(self):
        workspace = {
            "app": {"targets": [
                {"name": "ardia", "kind": ["bin"], "test": False},
                {"name": "integration", "kind": ["test"], "test": True},
            ]},
            "dev-dylib": {"targets": [{"name": "ardia_dev_dylib", "kind": ["dylib"], "test": False}]},
            "other": {"targets": [{"name": "other", "kind": ["lib"]}]},
        }
        for platform in ("macos", "windows"):
            batches = list(gpui.focused_test_batches(
                workspace, list(workspace), [], dict.fromkeys(workspace), platform=platform, root=self.root,
            ))
            self.assertEqual(batches, [({"app", "other"}, ["--lib", "--test", "integration"], [])])

    def test_focused_batches_isolate_opt_outs_from_shared_target_flags(self):
        workspace = {
            "ui": {"targets": [
                {"name": "ui", "kind": ["lib"]},
                {"name": "preview", "kind": ["bin"], "required-features": ["preview"]},
            ]},
            "app": {"targets": [
                {"name": "app", "kind": ["lib"]},
                {"name": "app", "kind": ["bin"], "test": False},
                {"name": "cli", "kind": ["bin"]},
            ]},
            "mixed": {"targets": [
                {"name": "optional", "kind": ["bin"], "required-features": ["extra"]},
                {"name": "skip", "kind": ["bin"], "test": False},
            ]},
            "host": {"targets": [
                {"name": "host", "kind": ["cdylib", "rlib"], "test": False},
                {"name": "integration", "kind": ["test"]},
            ]},
        }
        for platform in ("macos", "windows"):
            batches = list(gpui.focused_test_batches(
                workspace, list(workspace), [], dict.fromkeys(workspace), platform=platform, root=self.root,
            ))
            self.assertEqual(batches, [
                ({"mixed"}, [], []),
                ({"ui", "app"}, ["--lib"], []),
                ({"ui", "app", "host"}, ["--bin", "cli", "--test", "integration"], []),
                ({"ui", "host"}, ["--bins"], []),
            ])

    def test_cargo_recreates_standalone_app_without_relinking_on_warm_test_build(self):
        manifest = self.put("Cargo.toml", (
            '[package]\nname="app"\nversion="0.1.0"\nedition="2021"\n'
            '[[bin]]\nname="ardia"\npath="src/main.rs"\ntest=false\n'
        ).encode())
        self.put("src/main.rs", b"fn main() {}")
        self.put("src/lib.rs", b"")
        self.put("tests/integration.rs", b'#[test] fn runs() { assert!(!env!("CARGO_BIN_EXE_ardia").is_empty()); }')
        cargo = self.scratch_cargo([])
        active = set()
        with patch.object(gpui, "capture", side_effect=cargo) as capture, \
                patch.object(gpui, "target_root", return_value=self.target.parent):
            gpui.build_all_tests([], manifest_names={manifest: "app"}, target_flags=["--test", "integration"])
            app = self.target / ("ardia.exe" if sys.platform == "win32" else "ardia")
            self.assertTrue(app.is_file())
            gpui.build_all_tests([], manifest_names={manifest: "app"}, active_artifacts=active)
            self.assertIn(app, active)
            self.assertTrue(app.is_file())
            gpui.prune_stale_artifacts(active)
            self.assertFalse(app.exists())
            warm = [json.loads(line) for line in cargo(capture.call_args.args[0]).splitlines()]
            self.assertTrue(app.is_file())
            self.assertTrue(any(record.get("executable") == str(app) for record in warm))
            for record in warm:
                if record["reason"] == "compiler-artifact":
                    self.assertTrue(record["fresh"], record)

    def test_incomplete_fingerprint_skips_pruning_before_deleting_anything(self):
        current = self.cargo_unit("core", 1)
        old = self.cargo_unit("core", 2)
        self.put("target/debug/build/consumer/0000000000000003/fingerprint/lib-consumer.json", b"{")
        with patch.object(gpui, "target_root", return_value=self.target.parent):
            gpui.prune_stale_artifacts({current})
        self.assertTrue(old.exists())

    def test_prune_stale_executables_removes_only_superseded_same_stem_binaries(self):
        deps = self.root / "target" / "debug" / "deps"
        deps.mkdir(parents=True)
        active = deps / "app-0123456789abcdef"
        stale = deps / "app-fedcba9876543210"
        active_win = deps / "ui-1111111111111111.exe"
        stale_win = deps / "ui-2222222222222222.exe"
        rlib = deps / "libapp-fedcba9876543210.rlib"
        rmeta = deps / "libapp-fedcba9876543210.rmeta"
        unrelated = deps / "other_bin-3333333333333333"
        for item, size in ((active, 100), (stale, 2048), (active_win, 100), (stale_win, 4096), (rlib, 512), (rmeta, 256), (unrelated, 512)):
            item.write_bytes(b"x" * size)
        with contextlib.redirect_stdout(io.StringIO()):
            count, reclaimed = gpui.prune_stale_executables([active, active_win])
        self.assertEqual(count, 2)
        self.assertEqual(reclaimed, 2048 + 4096)
        self.assertTrue(active.exists())
        self.assertTrue(active_win.exists())
        self.assertFalse(stale.exists())
        self.assertFalse(stale_win.exists())
        self.assertTrue(rlib.exists())
        self.assertTrue(rmeta.exists())
        self.assertTrue(unrelated.exists())

    def test_unify_crates_builds_full_feature_set_while_running_only_selected_packages(self):
        built_flags = []
        listed_calls = []

        def fake_build(flags, expected_harnesses=(), **kwargs):
            built_flags.append((flags, list(expected_harnesses)))
            return {("gpui_linux", "shadow_knockout"): (self.target / "shadow", self.root)}, []

        def fake_list(flags, allowed_packages=None, custom_harnesses=(), filter_expr=None, partition=None):
            listed_calls.append((flags, allowed_packages, filter_expr))
            return {"rust-suites": {}}, {"state/state/t1"}, set(), {("state::state", "t1"): "state/state/t1"}, ["state::state"]

        output = self.root / "linux-unify.json"
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(gpui, "build_all_tests", side_effect=fake_build))
            stack.enter_context(patch.object(gpui, "list_nextest", side_effect=fake_list))
            stack.enter_context(patch.object(gpui, "run_nextest", return_value={"state/state/t1"}))
            docs = stack.enter_context(patch.object(gpui, "run_doctests", return_value=(1, 0)))
            gpui.run_linux(
                ["state"],
                output,
                run_harnesses=False,
                unify_packages=["state", "app", "gpui", "gpui_linux", "gpui_platform"],
            )
        self.assertIn("gpui", built_flags[0][0])
        self.assertIn("app/attached-harness", built_flags[0][0])
        self.assertIn("gpui_platform/x11", built_flags[0][0])
        self.assertEqual(built_flags[0][1], [])
        self.assertEqual(listed_calls[0][1], {"state"})
        self.assertEqual(listed_calls[0][2], "package(=state)")
        docs.assert_called_once_with(built_flags[0][0], ["state"])
        self.assertNotIn("shadow_knockout_exe", json.loads(output.read_text()))

    def test_unify_crates_works_for_macos_windows_build_and_linux_shadow_knockout(self):
        macos_built = []
        mac_out = self.root / "macos-unify.json"
        standard = [
            ("ui", "ui", ("lib",), Path("ui"), self.root),
            ("gpui_apple", "gpui_apple", ("lib",), Path("unified"), self.root),
        ]
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(
                gpui, "build_all_tests",
                side_effect=lambda flags, expected_harnesses=(), **k: (macos_built.append((flags, list(expected_harnesses))) or ({}, standard)),
            ))
            listing = stack.enter_context(patch.object(gpui, "list_libtests", side_effect=[[], ["t_mac"]]))
            stack.enter_context(patch.object(gpui, "discover_selectors", return_value={"ui": ({""}, set())}))
            stack.enter_context(patch.object(gpui, "run_libtest_jobs", return_value={"ui/ui/t_mac"}))
            gpui.run_macos(
                ["ui"],
                mac_out,
                unify_packages=["ui", "gpui", "gpui_apple", "gpui_macos", "gpui_platform"],
            )
        self.assertEqual(macos_built[0][0], gpui.package_flags(["ui", "test-features"]))
        self.assertEqual(macos_built[0][1], [])
        self.assertEqual([call.args[0] for call in listing.call_args_list], [Path("ui"), Path("ui")])
        self.assertEqual(json.loads(mac_out.read_text())["passed"], ["ui/ui/t_mac"])

        win_dir = self.root / "win-unify-artifact"
        kept_exe = self.root / "target" / "debug" / "deps" / "gpui_windows-1111111111111111.exe"
        extra_exe = self.root / "target" / "debug" / "deps" / "state-2222222222222222.exe"
        harness_exe = self.root / "target" / "debug" / "deps" / "attached_windows-3333333333333333.exe"
        kept_exe.parent.mkdir(parents=True, exist_ok=True)
        for p in (kept_exe, extra_exe, harness_exe):
            p.write_bytes(b"exe")

        def fake_win_build(flags, expected_harnesses=(), **kwargs):
            self.assertIn("test-features", flags)
            self.assertNotIn("state", flags)
            if expected_harnesses:
                self.assertEqual(kwargs["target_flags"], ["--test", "attached_windows"])
                self.assertEqual(flags, gpui.package_flags(["test-features", "gpui_platform"]))
                return {("gpui_platform", "attached_windows"): (harness_exe, self.root)}, []
            self.assertEqual(flags, gpui.package_flags(["gpui_windows", "test-features"]))
            return (
                {
                    ("app-host", "fake_engine"): (extra_exe, self.root),
                },
                [
                    ("gpui_windows", "gpui_windows", ("lib",), kept_exe, self.root),
                    ("state", "state", ("lib",), extra_exe, self.root),
                ],
            )

        packed_files = []

        def fake_pack(files, archive, root):
            packed_files.extend(files)
            archive.write_bytes(b"zst")
            return ""

        with patch.object(gpui, "build_all_tests", side_effect=fake_win_build), \
                patch.object(gpui, "pack_windows_tests", side_effect=fake_pack), \
                patch.object(gpui, "run_doctests", return_value=(2, 0)) as win_doctests, \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(
                ["gpui_windows"],
                win_dir,
                run_harnesses="platform",
                root=self.root,
                unify_packages=["gpui_windows", "state", "app", "app-host", "gpui_platform"],
            )
        win_doctests.assert_called_once()
        self.assertIn(kept_exe, packed_files)
        self.assertIn(harness_exe, packed_files)
        self.assertNotIn(extra_exe, packed_files)
        manifest = json.loads((win_dir / gpui.WINDOWS_TESTS_MANIFEST).read_text())
        self.assertEqual(manifest["packages"], ["gpui_windows"])
        self.assertEqual(manifest["harnesses"], ["gpui_platform/attached_windows"])
        self.assertEqual([entry[0] for entry in manifest["standard"]], ["gpui_windows"])
        with patch.object(gpui, "unpack_test_archive"):
            gpui.load_windows_tests(win_dir, ["gpui_windows"], list(gpui.WINDOWS_PLATFORM_HARNESSES), root=self.root)

        sk_exe = self.root / "target" / "debug" / "deps" / "shadow_knockout-4444444444444444"
        sk_out = self.root / "linux-sk.json"
        with contextlib.ExitStack() as stack, contextlib.redirect_stdout(io.StringIO()):
            stack.enter_context(patch.object(
                gpui, "build_all_tests",
                return_value=({("gpui_linux", "shadow_knockout"): (sk_exe, self.root)}, []),
            ))
            stack.enter_context(patch.object(
                gpui, "list_nextest",
                return_value=({"rust-suites": {}}, {"gpui_linux/shadow_knockout/t1"}, set(), {("gpui_linux::shadow_knockout", "t1"): "gpui_linux/shadow_knockout/t1"}, ["gpui_linux::shadow_knockout"]),
            ))
            stack.enter_context(patch.object(gpui, "run_nextest", return_value={"gpui_linux/shadow_knockout/t1"}))
            stack.enter_context(patch.object(gpui, "run_doctests", return_value=(0, 0)))
            gpui.run_linux(["gpui_linux"], sk_out)
        self.assertEqual(json.loads(sk_out.read_text())["shadow_knockout_exe"], str(sk_exe))

    def test_windows_full_unification_keeps_test_feature_crate_when_unify_equals_packages(self):
        packages = ["app", "gpui_windows"]
        kept_exe = self.put("target/debug/deps/gpui_windows-1111111111111111.exe", b"kept")
        extra_exe = self.put("target/debug/deps/test_features-2222222222222222.exe", b"extra")
        seen_unify = []

        def fake_focused(pkgs, harnesses, *, unify_packages=(), **options):
            seen_unify.append((set(unify_packages), options["runtime_packages"]))
            return (
                {},
                [
                    ("gpui_windows", "gpui_windows", ("lib",), kept_exe, self.root),
                    ("test-features", "test_features", ("lib",), extra_exe, self.root),
                ],
                [],
            )

        packed_files = []

        def fake_pack(files, archive, root):
            packed_files.extend(files)
            archive.write_bytes(b"zst")
            return ""

        out = self.root / "win-full"
        with patch.object(gpui, "build_focused_windows_tests", side_effect=fake_focused), \
                patch.object(gpui, "windows_harnesses", return_value=[]), \
                patch.object(gpui, "pack_windows_tests", side_effect=fake_pack), \
                patch.object(gpui, "run_doctests", return_value=(1, 0)), \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_windows_tests(
                packages, out, run_harnesses="focused", root=self.root, unify_packages=packages, full_windows=True,
            )
        self.assertEqual(seen_unify, [(set(packages), set(packages))])
        self.assertEqual(gpui.test_feature_packages(seen_unify[0][0]), {"test-features"})
        self.assertIn(kept_exe, packed_files)
        self.assertNotIn(extra_exe, packed_files)
        manifest = json.loads((out / gpui.WINDOWS_TESTS_MANIFEST).read_text())
        self.assertEqual([entry[0] for entry in manifest["standard"]], ["gpui_windows"])

    def test_linux_target_flags_omit_unused_harnesses_and_match_workspace_integration_tests(self):
        self.assertEqual(gpui.STICKY_PRUNE_CUTOFF_SECONDS, 43200)
        crates = ["app", "app-host", "ui", "engine", "gpui_platform", "gpui_linux"]
        no_os = gpui.linux_target_flags(crates, gpui.linux_harnesses(crates, run_harnesses=False, run_visual=False))
        self.assertEqual(no_os[:2], ["--lib", "--bins"])
        for omitted in (
            "macos_harnesses", "refusal_dialog_attached", "fake_engine", "attached_linux",
            "attached_macos", "attached_windows", "shots", "scale", "appkit_main_thread", "framework_load",
        ):
            self.assertNotIn(omitted, no_os)
        self.assertIn("integration", no_os)
        self.assertIn("shadow_knockout", no_os)

        with_os = gpui.linux_target_flags(crates, gpui.linux_harnesses(crates, run_harnesses=True, run_visual=False))
        for needed in ("refusal_dialog_attached", "fake_engine", "attached_linux"):
            self.assertIn(needed, with_os)
        for still_omitted in ("macos_harnesses", "shots", "scale", "attached_macos", "attached_windows"):
            self.assertNotIn(still_omitted, with_os)

        with_visual = gpui.linux_target_flags(crates, gpui.linux_harnesses(crates, run_harnesses=False, run_visual=True))
        self.assertIn("shots", with_visual)
        self.assertNotIn("scale", with_visual)
        self.assertNotIn("refusal_dialog_attached", with_visual)

    def test_linux_unification_keeps_main_features_even_when_no_packages_are_added(self):
        packages = ["app", "gpui_platform"]
        with patch.object(gpui, "build_all_tests", return_value=({}, [])) as build, \
                patch.object(gpui, "pack_linux_tests", return_value=""), \
                patch.object(gpui, "run_doctests", return_value=(0, 0)) as docs, contextlib.redirect_stdout(io.StringIO()):
            gpui.build_linux_tests(packages, self.root / "artifact", root=self.root, unify_packages=packages)
        flags, harnesses = build.call_args.args
        self.assertIn("app/attached-harness", flags)
        self.assertIn("gpui_platform/x11", flags)
        self.assertEqual(harnesses, [])
        docs.assert_called_once_with(flags, packages, root=self.root)

    def test_linux_unification_only_expands_the_compile_scope(self):
        packages = ["app-host"]
        unified = [*packages, "gpui_platform", "gpui_linux"]
        manifests, messages = {}, []

        def artifact(pkg, name, kind, filename):
            manifest = self.root / "crates" / pkg / "Cargo.toml"
            manifests[manifest] = pkg
            path = self.put(self.target / filename)
            test = kind != "cdylib"
            messages.append(self.message(
                "compiler-artifact", f"path+{manifest.parent.as_uri()}#0.1.0", manifest_path=str(manifest),
                target={"name": name, "kind": [kind]}, profile={"test": test},
                executable=str(path) if test else None, filenames=[str(path)],
            ))
            return path

        self.put("crates/app-host/Cargo.toml", b'[[test]]\nname = "fake_engine"\nharness = false\n')
        lib = artifact("app-host", "ardia_app_host", "lib", "deps/host-test")
        harness = artifact("app-host", "fake_engine", "test", "deps/fake-engine")
        shared = artifact("app-host", "ardia_app_host", "cdylib", "libardia_app_host.so")
        helper = self.put(self.target / "ardia-helper")
        messages.append(self.message(
            "compiler-artifact", f"path+{(self.root / 'crates/app-host').as_uri()}#0.1.0",
            manifest_path=str(self.root / "crates/app-host/Cargo.toml"), target={"name": "ardia-helper", "kind": ["bin"]},
            profile={"test": False}, executable=str(helper), filenames=[str(helper)],
        ))
        artifact("gpui_platform", "gpui_platform", "lib", "deps/platform-test")
        artifact("gpui_platform", "attached_linux", "test", "deps/attached")
        artifact("gpui_platform", "platform", "cdylib", "libextra.so")
        artifact("gpui_linux", "shadow_knockout", "test", "deps/shadow")
        out = self.root / "artifact"
        with patch.object(gpui, "capture", return_value="\n".join(messages)) as cargo, \
                patch.object(gpui, "workspace_manifest_names", return_value=manifests), \
                patch.object(gpui, "strip_program", return_value=None), \
                patch.object(gpui, "pack_linux_tests", return_value="") as pack, \
                patch.object(gpui, "run_doctests", return_value=(2, 1)) as docs, contextlib.redirect_stdout(io.StringIO()):
            with patch.object(gpui, "prune_stale_artifacts") as prune:
                gpui.build_linux_tests(packages, out, run_harnesses=True, root=self.root, unify_packages=unified, prune_stale=True)
            self.assertTrue({lib, harness, shared, self.target / "libextra.so"} <= prune.call_args.args[0])
        self.assertIn("gpui_platform/x11", cargo.call_args.args[0])
        self.assertIn("gpui_linux", cargo.call_args.args[0])
        self.assertEqual(pack.call_args.args[0], sorted([lib, harness, shared, helper]))
        docs.assert_called_once_with(gpui.package_flags(unified, [pair for pair in gpui.LINUX_HARNESSES if pair[0] in unified]), packages, root=self.root)
        manifest = json.loads((out / gpui.LINUX_TESTS_MANIFEST).read_text())
        self.assertEqual(manifest["packages"], packages)
        self.assertEqual(manifest["harnesses"], ["app-host/fake_engine"])
        self.assertEqual(manifest["executables"], [["app-host", "fake_engine", "debug/deps/fake-engine", "crates/app-host"]])
        self.assertEqual(manifest["standard"], [["app-host", "ardia_app_host", ["lib"], "debug/deps/host-test", "crates/app-host"]])
        self.assertEqual((manifest["doctests"], manifest["ignored_doctests"]), (2, 1))

    @unittest.skipUnless(gpui.shutil.which("zstd") and gpui.shutil.which("tar"), "needs tar and zstd")
    def test_linux_build_packs_libtest_and_harnesses_and_shards_run_from_archive(self):
        target_dir = self.root / "sticky" / "target"
        harness_exe = target_dir / "debug" / "deps" / "fake_engine-1111111111111111"
        sk_exe = target_dir / "debug" / "deps" / "shadow_knockout-2222222222222222"
        host_lib = target_dir / "debug" / "deps" / "ardia_app_host-3333333333333333"
        app_so = target_dir / "debug" / "libardia_app_host.so"
        for path, payload in ((harness_exe, b"fe"), (sk_exe, b"sk"), (host_lib, b"hl"), (app_so, b"so")):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(payload)
        manifest_host = self.root / "crates" / "app-host"
        manifest_linux = self.root / "third_party" / "gpui" / "gpui_linux"
        manifest_host.mkdir(parents=True)
        manifest_linux.mkdir(parents=True)
        packed = self.root / "linux-artifact"

        def fake_build(flags, expected_harnesses=(), *, runtime=None, **kwargs):
            runtime.add(app_so)
            kwargs["on_executable"](("app-host", "fake_engine"), (harness_exe, manifest_host), ("test",))
            kwargs["on_executable"](("app-host", "ardia_app_host"), (host_lib, manifest_host), ("lib",))
            return (
                {
                    ("app-host", "fake_engine"): (harness_exe, manifest_host),
                    ("gpui_linux", "shadow_knockout"): (sk_exe, manifest_linux),
                },
                [
                    ("app-host", "ardia_app_host", ("lib",), host_lib, manifest_host),
                    ("gpui_linux", "shadow_knockout", ("test",), sk_exe, manifest_linux),
                ],
            )

        with patch.dict(gpui.os.environ, {"CARGO_TARGET_DIR": str(target_dir)}, clear=False), \
                patch.object(gpui, "build_all_tests", side_effect=fake_build), \
                patch.object(gpui, "strip_program", return_value="strip"), \
                patch.object(gpui, "run_doctests", return_value=(89, 1)) as docs, \
                contextlib.redirect_stdout(io.StringIO()):
            gpui.build_linux_tests(["app-host", "gpui_linux"], packed, run_harnesses=True, root=self.root)
        docs.assert_called_once()
        self.assertTrue((packed / gpui.LINUX_TESTS_ARCHIVE).is_file())
        manifest = json.loads((packed / gpui.LINUX_TESTS_MANIFEST).read_text())
        self.assertEqual(manifest["harnesses"], ["app-host/fake_engine"])
        self.assertEqual(len(manifest["standard"]), 2)
        gpui.shutil.rmtree(target_dir)

        ran_harnesses = []
        race_flags = {}

        def fake_list(exe, manifest_dir, *, ignored=False):
            if ignored:
                return []
            if exe.name.startswith("ardia_app_host-"):
                return ["secret_service::roundtrip"]
            return ["t1"]

        def fake_run_jobs(jobs, *, workers, race_limit, race_first, waiting_lanes):
            self.assertFalse(race_first)
            self.assertEqual(waiting_lanes, gpui.LIBTEST_WAITING_LANES)
            self.assertEqual(race_limit, 1)
            passed = set()
            for job in jobs:
                for name in job.names:
                    race_flags[job.identity(name)] = job.race
                    passed.add(job.identity(name))
            return passed

        for shard in ((1, 2), (2, 2)):
            out = self.root / f"linux-arch-{shard[0]}.json"
            with patch.object(gpui, "REPO", self.root), \
                    patch.object(gpui, "build_all_tests") as compiled, \
                    patch.object(gpui, "list_libtests", side_effect=fake_list), \
                    patch.object(gpui, "run_libtest_jobs", side_effect=fake_run_jobs), \
                    patch.object(gpui, "run_harness_binary", side_effect=lambda exe, mdir, **k: (ran_harnesses.append((shard, exe.name)) or "")), \
                    contextlib.redirect_stdout(io.StringIO()):
                gpui.run_linux(["app-host", "gpui_linux"], out, run_harnesses=True, shard=shard, archive=packed)
            compiled.assert_not_called()
            report = json.loads(out.read_text())
            self.assertEqual((report["doctests"], report["ignored_doctests"]), (89, 1) if shard[0] == 1 else (0, 0))
        self.assertEqual(ran_harnesses, [((2, 2), "fake_engine-1111111111111111")])
        self.assertTrue((packed / "bin" / "debug" / "libardia_app_host.so").is_file())
        self.assertTrue(race_flags["app-host/ardia_app_host/secret_service::roundtrip"])
        self.assertFalse(race_flags["gpui_linux/shadow_knockout/t1"])
        shard2 = json.loads((self.root / "linux-arch-2.json").read_text())
        self.assertTrue(Path(shard2["shadow_knockout_exe"]).is_file())
        with contextlib.redirect_stdout(io.StringIO()) as out:
            gpui.verify_shards("linux", [self.root / "linux-arch-1.json", self.root / "linux-arch-2.json"])
        self.assertIn("all 2 listed tests passed exactly once across 2 shards", out.getvalue())


    def check_interrupts(self, cases):
        running = {
            (case, mode): subprocess.Popen(
                [sys.executable, "-IBc", MISSED_INTERRUPT, gpui.__file__, case, mode],
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
            )
            for case, mode in cases
        }
        try:
            for (case, mode), process in running.items():
                with self.subTest(case=case, mode=mode):
                    output, _ = process.communicate(timeout=60)
                    error = "ValueError" if case.startswith("failed") else "KeyboardInterrupt"
                    self.assertEqual(output.splitlines()[-1:], [f"{error} children stopped"], output)
        finally:
            for process in running.values():
                process.kill()
                process.communicate()

    def test_an_interrupt_that_does_not_wake_the_main_thread_still_stops_every_wait(self):
        self.check_interrupts((case, "running") for case in (
            "lanes", "beside", "libtests", "heartbeat", "pack", "failed doctests", "stage", "listing", "macos listed",
            "macos attached", "strips", "failed build", "cargo", "captured", "captured beside", "windows", "windows in place",
        ))

    def test_an_interrupt_while_a_worker_starts_stops_every_child_and_waits_for_every_worker(self):
        self.check_interrupts((case, "starting") for case in (
            "lanes", "two lanes", "beside", "libtests", "heartbeat", "pack", "stage", "strips", "listing", "macos listed",
            "macos attached", "windows", "windows in place",
        ))

    def test_a_child_that_starts_just_after_an_interrupt_is_stopped_too(self):
        self.check_interrupts((case, "late") for case in (
            "lanes", "two lanes", "beside", "libtests", "pack", "stage", "listing", "macos listed", "macos attached", "windows",
            "windows in place",
        ))

    def test_an_interrupt_while_a_child_starts_stops_that_child(self):
        self.check_interrupts((case, "child") for case in ("captured", "cargo"))

    def test_every_worker_starts_through_the_pool_that_holds_interrupts_back(self):
        source = Path(gpui.__file__).read_text(encoding="utf-8")
        self.assertEqual(re.findall(r".*ThreadPoolExecutor.*", source), [
            "from concurrent.futures import CancelledError, ThreadPoolExecutor", "class WorkerPool(ThreadPoolExecutor):",
        ])

    def test_an_interrupt_is_held_only_for_the_block_and_only_on_the_main_thread(self):
        seen = []
        with patch.object(gpui.signal, "signal") as install, \
                patch.object(gpui.signal, "getsignal", return_value=lambda *interrupt: seen.append(interrupt)) as found:
            with gpui.interrupts_held():
                install.call_args.args[1](2, None)
                self.assertEqual(seen, [])
            self.assertEqual(seen, [(2, None)])
            self.assertIs(install.call_args.args[1], found.return_value)
            install.reset_mock()
            for handler in (gpui.signal.SIG_IGN, gpui.signal.SIG_DFL, None):
                found.return_value = handler
                with gpui.interrupts_held():
                    pass
            with gpui.ThreadPoolExecutor(max_workers=1) as pool:
                found.return_value = print
                pool.submit(lambda: gpui.interrupts_held().__enter__()).result(20)
            install.assert_not_called()

    def test_only_threads_that_never_print_run_outside_a_pool(self):
        source = Path(gpui.__file__).read_text(encoding="utf-8")
        self.assertEqual(re.findall(r"\bThread\(\s*(?:target=)?(\w+)", source), ["read_lines", "kill_test_tree"])
        self.assertEqual(re.findall(r"(?<!def )\bjoin_thread\((\w+)\)", source), ["timer"])
        self.assertEqual(re.findall(r"(\w+)\.join\((?:timeout=[^)]*)?\)", source), ["thread"])

    def test_a_timeout_raised_by_a_lane_is_its_failure_and_not_a_reason_to_keep_waiting(self):
        polled = threading.Event()
        wait = gpui.concurrent.futures.wait

        def poll(futures, timeout):
            done = wait(futures, timeout=timeout)
            polled.set()
            return done

        def late():
            self.assertTrue(polled.wait(20))
            raise TimeoutError("the lane timed out")

        def beside():
            raise TimeoutError("the job beside it timed out")

        with patch.object(gpui.concurrent.futures, "wait", poll), \
                self.assertRaisesRegex(ValueError, "^the lane timed out\nthe job beside it timed out$"):
            gpui.run_lanes([[late]], beside=beside)

    def test_interrupt_stops_active_libtest_processes_and_clears_queue(self):
        started = threading.Event()
        stopped = threading.Event()
        ran = []

        class FakeProcess:
            pid = 99999

        def fake_kill(process):
            stopped.set()

        def fake_run(job):
            ran.append(job.names[0])
            if job.names[0] == "first":
                proc = FakeProcess()
                with gpui.ACTIVE_PROCESSES_LOCK:
                    gpui.ACTIVE_PROCESSES.add(proc)
                started.set()
                try:
                    stopped.wait(timeout=5)
                finally:
                    with gpui.ACTIVE_PROCESSES_LOCK:
                        gpui.ACTIVE_PROCESSES.discard(proc)
                raise ValueError("stopped")
            return set(job.names)

        jobs = [
            gpui.LibtestJob("a", "b", Path("b"), Path("."), ("first",), 2.0, False),
            gpui.LibtestJob("a", "b", Path("b"), Path("."), ("second",), 1.0, False),
        ]
        wait = gpui.concurrent.futures.wait
        interrupted = [False]

        def interrupting_wait(futures, timeout):
            if not interrupted[0]:
                interrupted[0] = True
                self.assertTrue(started.wait(timeout=5))
                raise KeyboardInterrupt
            return wait(futures, timeout=timeout)

        with patch.object(gpui, "kill_test_tree", side_effect=fake_kill), \
                patch.object(gpui.concurrent.futures, "wait", interrupting_wait), \
                self.assertRaises(KeyboardInterrupt):
            gpui.run_libtest_jobs(jobs, workers=1, race_limit=1, run_job=fake_run)
        self.assertTrue(stopped.is_set())
        self.assertEqual(ran, ["first"])

    def test_scan_source_tree_keeps_windows_inline_mod_with_preceding_macro_attr(self):
        src = self.root / "src"
        src.mkdir(parents=True, exist_ok=True)
        (src / "lib.rs").write_text(
            "#[custom_test_gen]\n#[cfg(windows)]\nmod generated {\n    fn helper() {}\n}\n",
            encoding="utf-8",
        )
        prefixes, direct = gpui.scan_source_tree(src, "windows")
        self.assertEqual(prefixes, {"generated::"})
        self.assertEqual(direct, set())

    def test_scan_source_tree_treats_macos_swift_shims_as_macos_only_cfgs(self):
        src = self.root / "src"
        src.mkdir(parents=True, exist_ok=True)
        (src / "lib.rs").write_text(
            "#[cfg(popover_shim)]\nmod swift {\n    #[test]\n    fn shim_test() {}\n}\n"
            "#[cfg(test)]\nmod tests {\n    #[cfg(translate_shim)]\n    #[test]\n    fn loads_translate() {}\n}\n",
            encoding="utf-8",
        )
        prefixes, direct = gpui.scan_source_tree(src, "macos")
        self.assertEqual(prefixes, {"swift::"})
        self.assertEqual(direct, {("tests", "loads_translate")})
        planner = gpui.planner_cfg_helpers()
        self.assertEqual(planner.cfg_platforms("popover_shim"), {"macos"})
        self.assertEqual(planner.cfg_platforms("translate_shim"), {"macos"})
        self.assertEqual(planner.cfg_platforms("not(popover_shim)"), {"linux", "windows"})
        self.assertFalse(gpui.selects_platform(planner.cfg_platforms("not(popover_shim)"), "macos"))

    def test_ardia_app_bin_is_gated_out_of_default_test_builds(self):
        workspace = gpui.workspace_packages()
        app = workspace["app"]
        bins = [target for target in app["targets"] if "bin" in target["kind"] and target["name"] == "ardia"]
        self.assertEqual(len(bins), 1)
        required = bins[0].get("required-features") or []
        self.assertTrue(required, "bin ardia must set required-features so cargo test never links it")
        defaults = set(app.get("features", {}).get("default", []))
        self.assertTrue(set(required).isdisjoint(defaults), "bin ardia required-features must stay off default")
        self.assertNotIn("app", gpui.workspace_bins(workspace))
        declared = gpui.workspace_executable_targets()
        self.assertNotIn("bin-ardia", declared["app"])
        self.assertNotIn("test-bin-ardia", declared["app"])
        self.assertIn("ardia", gpui.gated_workspace_bins(declared))
        offenders = [
            path.relative_to(gpui.REPO).as_posix()
            for path in (gpui.REPO / "crates/app").rglob("*.rs")
            if "CARGO_BIN_EXE_ardia" in path.read_text(encoding="utf-8", errors="replace")
        ]
        self.assertEqual(offenders, [])

    def test_workspace_executable_targets_skips_feature_gated_bins_and_prunes_promoted_copies(self):
        fake_workspace = {
            "app": {
                "features": {"default": ["gui"], "gui": ["extra"], "extra": [], "bin": []},
                "targets": [
                    {"name": "app", "kind": ["lib"], "test": True},
                    {"name": "ardia", "kind": ["bin"], "test": False, "required-features": ["bin"]},
                    {"name": "helper", "kind": ["bin"], "test": False},
                    {"name": "default_gated", "kind": ["bin"], "test": True, "required-features": ["default", "extra"]},
                    {"name": "integration", "kind": ["test"], "test": True},
                ],
            },
        }
        with patch.object(gpui, "workspace_packages", return_value=fake_workspace):
            declared = gpui.workspace_executable_targets()
            self.assertEqual(
                declared["app"],
                {"test-lib-app", "bin-helper", "bin-default_gated", "test-bin-default_gated", "test-integration-test-integration"},
            )
            self.assertEqual(gpui.gated_workspace_bins(declared), {"ardia"})
            live = self.cargo_unit("app", 1, "test-lib-app")
            gated = self.cargo_unit("app", 2, "bin-ardia")
            promoted = self.put(self.target / "ardia", b"x" * 2**20)
            kept_helper = self.cargo_unit("app", 3, "bin-helper")
            kept_promoted = self.put(self.target / "helper", b"keep")
            with contextlib.redirect_stdout(io.StringIO()) as log:
                gpui.prune_stale_artifacts({live}, [self.target], test_cache=True)
            self.assertTrue(live.exists())
            self.assertTrue(kept_helper.exists())
            self.assertTrue(kept_promoted.exists())
            self.assertFalse(gated.exists())
            self.assertFalse(promoted.exists())
            self.assertIn("deleted targets 1.0 MiB", log.getvalue())
            orphan_promoted = self.put(self.target / "ardia", b"y" * 2**20)
            with contextlib.redirect_stdout(io.StringIO()) as log:
                gpui.prune_stale_artifacts({live}, [self.target], test_cache=True)
            self.assertFalse(orphan_promoted.exists())
            self.assertIn("deleted targets 1.0 MiB", log.getvalue())
            active_promoted = self.put(self.target / "ardia", b"z" * 16)
            gpui.prune_stale_artifacts({live, active_promoted}, [self.target], test_cache=True)
            self.assertTrue(active_promoted.exists())

    def test_scratch_workers_keep_the_repository_toolchain_even_outside_the_checkout(self):
        fake_list = SimpleNamespace(returncode=0, stdout="stable-x86_64-unknown-linux-gnu (default)\n")
        ok_probe = SimpleNamespace(returncode=0, stdout="", stderr="")
        fail_probe = SimpleNamespace(returncode=1, stdout="", stderr="")
        with patch.dict(os.environ, {}, clear=False), \
                patch.object(shutil, "which", return_value="/usr/bin/rustup"):
            os.environ.pop("RUSTUP_TOOLCHAIN", None)
            os.environ.pop("CI", None)
            with patch.object(sys.modules[__name__], "run_tool", side_effect=[fake_list, ok_probe]) as run:
                ensure_rust_toolchain()
            self.assertEqual(os.environ.get("RUSTUP_TOOLCHAIN"), "stable-x86_64-unknown-linux-gnu")
            self.assertEqual(run.call_count, 2)
            self.assertFalse(Path(run.call_args_list[0].kwargs["cwd"]).resolve().is_relative_to(gpui.REPO), "rustup downloads the pinned toolchain when it lists inside the checkout")
            os.environ.pop("RUSTUP_TOOLCHAIN", None)
            several = SimpleNamespace(returncode=0, stdout="nightly-x86_64-unknown-linux-gnu\nstable-x86_64-unknown-linux-gnu (active, default)\n")
            with patch.object(sys.modules[__name__], "run_tool", side_effect=[several, ok_probe]):
                ensure_rust_toolchain()
            self.assertEqual(os.environ.pop("RUSTUP_TOOLCHAIN"), "stable-x86_64-unknown-linux-gnu")
            with patch.object(sys.modules[__name__], "run_tool", side_effect=[fake_list, fail_probe, ok_probe]) as run:
                ensure_rust_toolchain()
            self.assertEqual(run.call_args_list[2].args[0], ["rustc", "--version"])
            channel = re.search(r'^channel\s*=\s*"([^"]+)"', (gpui.REPO / "rust-toolchain.toml").read_text(), re.MULTILINE)[1]
            self.assertEqual(os.environ.pop("RUSTUP_TOOLCHAIN"), channel)
            pinned = SimpleNamespace(returncode=0, stdout=fake_list.stdout + f"{channel}-x86_64-unknown-linux-gnu\n")
            with patch.object(sys.modules[__name__], "run_tool", return_value=pinned) as run:
                ensure_rust_toolchain()
            self.assertEqual(os.environ.pop("RUSTUP_TOOLCHAIN"), channel)
            self.assertEqual(run.call_count, 1)
            with patch.dict(os.environ, CI="true"), patch.object(sys.modules[__name__], "run_tool", side_effect=[fake_list, ok_probe]) as run:
                ensure_rust_toolchain()
                self.assertEqual(os.environ["RUSTUP_TOOLCHAIN"], channel)
                self.assertEqual(run.call_args.args[0], ["rustc", "--version"])

    def lifeline(self):
        reader, writer = os.pipe()
        ends = os.fdopen(reader, "rb"), os.fdopen(writer, "wb", buffering=0)
        for end in ends:
            self.addCleanup(end.close)
        return ends

    def test_a_stuck_tool_at_startup_is_stopped_with_its_children_and_named(self):
        script = self.root / "stuck.py"
        script.write_text(
            "import os, subprocess, sys, time\n"
            "held = int(sys.argv[1])\n"
            f"subprocess.Popen([sys.executable, '-c', {OUTLIVES_ITS_PARENT!r}, sys.argv[1]], pass_fds=[held])\n"
            "os.write(held, b'started')\n"
            "time.sleep(60)\n",
        )
        alive, held = self.lifeline()
        wait = subprocess.Popen.wait

        def time_out_once_started(process, timeout=None):
            if timeout != 5:
                return wait(process, timeout)
            held.close()
            self.assertEqual(alive.read(7), b"started")
            return wait(process, 0)

        with patch.object(subprocess.Popen, "wait", time_out_once_started), self.assertRaises(SystemExit) as stopped:
            run_tool([sys.executable, str(script), str(held.fileno())], 5, pass_fds=[held.fileno()])
        self.assertRegex(str(stopped.exception), r"stuck\.py.*took over 5s, so no test ran")
        self.assertEqual(alive.read(), b"", "a child of the stuck tool ran to its end")

    def test_every_tool_called_before_the_tests_has_a_time_limit(self):
        source = Path(__file__).read_text(encoding="utf-8")
        body = source[source.index("\ndef ensure_rust_toolchain("):source.index("\ndef iter_test_ids(")]
        self.assertNotIn("subprocess", body)
        self.assertEqual(len(re.findall(r"run_tool\(", body)), 3)

    def test_a_test_that_hangs_names_the_line_and_ends_its_worker_and_its_children(self):
        alive, held = self.lifeline()
        worker = subprocess.run(
            [sys.executable, "-IB", __file__, "--worker"], input="StuckTest.test_waits\n", capture_output=True, text=True,
            env={**os.environ, "GPUI_TESTS_STUCK_SECONDS": "5", "GPUI_TESTS_STUCK_PIPE": str(held.fileno())}, timeout=60,
            pass_fds=[held.fileno()],
        )
        held.close()
        self.assertEqual(worker.returncode, 1)
        self.assertEqual(worker.stdout, "")
        self.assertIn("in test_waits", worker.stderr)
        self.assertEqual(alive.read(), b"started", "a child of the stuck test ran to its end")


OUTLIVES_ITS_PARENT = "import os, sys, time; time.sleep(60); os.write(int(sys.argv[1]), b' and ended by itself')"


class StuckTest(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("GPUI_TESTS_STUCK_PIPE"), "only for the test of the time limit")
    def test_waits(self):
        held = int(os.environ["GPUI_TESTS_STUCK_PIPE"])
        child = subprocess.Popen(
            [sys.executable, "-c", OUTLIVES_ITS_PARENT, str(held)], start_new_session=True, pass_fds=[held],
        )
        os.write(held, b"started")
        child.wait()


def run_tool(command, limit, **options):
    with tempfile.TemporaryFile() as output, gpui.tracked_child(
        command, command[0], stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.DEVNULL, **options,
    ) as process:
        try:
            code = process.wait(timeout=limit)
        except subprocess.TimeoutExpired:
            raise SystemExit(f"test-runner.test.py: `{shlex.join(command)}` took over {limit}s, so no test ran") from None
        return SimpleNamespace(returncode=code, stdout=gpui.read_log(output))


def ensure_rust_toolchain():
    if os.environ.get("RUSTUP_TOOLCHAIN"):
        return
    rustup = shutil.which("rustup")
    if not rustup:
        return
    listed = run_tool([rustup, "toolchain", "list"], 60, cwd=tempfile.gettempdir())
    if listed.returncode != 0:
        return
    toolchains = [line.strip() for line in listed.stdout.splitlines() if line.strip()]
    channel = ""
    manifest = gpui.REPO / "rust-toolchain.toml"
    if manifest.is_file():
        found = re.search(r'^channel\s*=\s*"([^"]+)"', manifest.read_text(encoding="utf-8"), re.MULTILINE)
        if found:
            channel = found.group(1)
    if channel and any(tc.split()[0] == channel or tc.split()[0].startswith(f"{channel}-") for tc in toolchains):
        os.environ["RUSTUP_TOOLCHAIN"] = channel
        return
    candidate = next((tc.split()[0] for tc in toolchains if re.search(r"\(.*\bdefault\)", tc)), "")
    if not candidate and toolchains:
        candidate = toolchains[0].split()[0]
    if candidate and not (channel and os.environ.get("CI")):
        probe = run_tool(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], 60,
            cwd=gpui.REPO, env={**os.environ, "RUSTUP_TOOLCHAIN": candidate},
        )
        if probe.returncode == 0:
            os.environ["RUSTUP_TOOLCHAIN"] = candidate
            return
    if shutil.which("rustc"):
        ready = run_tool(["rustc", "--version"], 300, cwd=gpui.REPO)
        if channel and ready.returncode == 0:
            os.environ["RUSTUP_TOOLCHAIN"] = channel


def iter_test_ids(suite):
    for item in suite:
        if isinstance(item, unittest.TestSuite):
            yield from iter_test_ids(item)
        else:
            yield f"{item.__class__.__name__}.{item._testMethodName}"


def end_stuck_worker(traces):
    faulthandler.dump_traceback(file=traces)
    traces.flush()
    with contextlib.suppress(OSError, subprocess.SubprocessError):
        children = {}
        for pid, parent, _ in gpui.process_table():
            children.setdefault(parent, set()).add(pid)
        left, stopped = [os.getpid()], set()
        while left:
            started = children.get(left.pop(), set()) - stopped
            stopped |= started
            left.extend(started)
        for pid in stopped - {os.getpid()}:
            with contextlib.suppress(OSError):
                os.kill(pid, 9)
    os._exit(1)


def run_worker():
    protocol = os.fdopen(os.dup(1), "w", buffering=1, encoding="utf-8")
    stderr_capture = tempfile.TemporaryFile(mode="w+b")
    traces = os.fdopen(os.dup(2), "w")
    limit = gpui.timeout_seconds("GPUI_TESTS_STUCK_SECONDS", 600)
    with open(os.devnull, "wb") as sink:
        os.dup2(sink.fileno(), 1)
    os.dup2(stderr_capture.fileno(), 2)
    module = sys.modules[__name__]
    for raw in sys.stdin:
        test_id = raw.strip()
        if not test_id:
            continue
        sys.stderr.flush()
        stderr_capture.seek(0)
        stderr_capture.truncate(0)
        suite = unittest.defaultTestLoader.loadTestsFromName(test_id, module)
        result = unittest.TestResult()
        stuck = threading.Timer(limit, end_stuck_worker, [traces])
        stuck.daemon = True
        stuck.start()
        faulthandler.dump_traceback_later(limit + 60, exit=True, file=traces)
        suite.run(result)
        faulthandler.cancel_dump_traceback_later()
        stuck.cancel()
        sys.stderr.flush()
        if result.errors or result.failures:
            status = "error" if result.errors else "fail"
            detail = "\n".join(trace for _, trace in (*result.errors, *result.failures))
            stderr_capture.seek(0)
            captured = stderr_capture.read().decode("utf-8", "replace").strip()
            if captured:
                detail = f"{detail}\nstderr:\n{captured[-4000:]}"
        elif result.skipped:
            status, detail = "skipped", result.skipped[0][1]
        else:
            status, detail = "ok", ""
        protocol.write(json.dumps({"id": test_id, "status": status, "detail": detail}) + "\n")
        protocol.flush()


LONGEST_SCANS = (
    "DiscoveryTest.test_filesystem_sensitive_tests_run_on_macos_without_another_test_binary",
    "DiscoveryTest.test_tests_that_read_all_sources_run_on_every_system",
)


def run_parallel(selected_ids=None):
    from collections import deque
    from concurrent.futures import ThreadPoolExecutor
    import time

    started = time.monotonic()
    suite = unittest.defaultTestLoader.loadTestsFromModule(sys.modules[__name__])
    class_rank = {"WindowsArchiveTest": 0, "RunnerTest": 1, "DiscoveryTest": 2, "ScopeTest": 3}
    all_ids = iter_test_ids(suite) if selected_ids is None else selected_ids
    test_ids = sorted(all_ids, key=lambda name: (name in LONGEST_SCANS, class_rank.get(name.split(".", 1)[0], 4), name))
    workers = min(os.cpu_count() or 1, 8, len(test_ids))
    if workers <= 1:
        if selected_ids is None:
            unittest.main()
        else:
            result = unittest.TextTestRunner(verbosity=1).run(
                unittest.defaultTestLoader.loadTestsFromNames(test_ids, sys.modules[__name__])
            )
            sys.exit(0 if result.wasSuccessful() else 1)
        return
    work = deque(test_ids)
    results = {}
    lock = threading.Lock()

    def run_pool_worker(take):
        proc = subprocess.Popen(
            [sys.executable, "-IB", __file__, "--worker"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            bufsize=1,
        )
        try:
            while True:
                try:
                    test_id = take()
                except IndexError:
                    break
                proc.stdin.write(test_id + "\n")
                proc.stdin.flush()
                line = proc.stdout.readline()
                if not line:
                    with lock:
                        results[test_id] = ("error", f"worker exited unexpectedly while running {test_id}")
                    break
                payload = json.loads(line)
                with lock:
                    results[payload["id"]] = (payload["status"], payload["detail"])
        finally:
            try:
                proc.stdin.close()
            except OSError:
                pass
            proc.stdout.close()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()

    with ThreadPoolExecutor(max_workers=workers) as pool:
        futures = [pool.submit(run_pool_worker, work.pop if index % 2 else work.popleft) for index in range(workers)]
        for future in futures:
            future.result()

    elapsed = time.monotonic() - started
    failures = []
    errors = []
    skipped = 0
    for test_id in test_ids:
        status, detail = results.get(test_id, ("error", f"missing result for {test_id}"))
        if status == "fail":
            failures.append((test_id, detail))
        elif status == "error":
            errors.append((test_id, detail))
        elif status == "skipped":
            skipped += 1
    for label, items in (("ERROR", errors), ("FAIL", failures)):
        for test_id, detail in items:
            sys.stderr.write(f"\n{'=' * 70}\n{label}: {test_id}\n{'-' * 70}\n{detail}\n")
    sys.stderr.write(f"\n{'-' * 70}\nRan {len(test_ids)} tests in {elapsed:.3f}s ({workers} workers)\n\n")
    if failures or errors:
        parts = []
        if failures:
            parts.append(f"failures={len(failures)}")
        if errors:
            parts.append(f"errors={len(errors)}")
        if skipped:
            parts.append(f"skipped={skipped}")
        sys.stderr.write(f"FAILED ({', '.join(parts)})\n")
        sys.exit(1)
    suffix = f" (skipped={skipped})" if skipped else ""
    sys.stderr.write(f"OK{suffix}\n")


REPO_INVARIANT_TESTS = (
    "test_darwin_filesystem_and_vault_calls_keep_native_coverage",
    "test_filesystem_sensitive_tests_run_on_macos_without_another_test_binary",
    "test_case_alias_symlink_identity_test_is_selected_for_macos",
    "test_linux_adapters_keep_their_focused_tests",
    "test_focused_windows_includes_tests_that_read_windows_release_inputs",
    "test_discovers_macos_modules_and_direct_tests",
    "test_primary_shortcuts_keep_their_focused_macos_coverage",
    "test_discovers_native_platform_and_windows_engine_tests",
    "test_discovers_engine_and_app_macos_targets",
    "test_discovers_import_readers_macos_adapter_tests",
    "test_discovers_webkit_macos_adapter_tests",
    "test_expected_macos_harnesses_cover_every_workspace_custom_harness",
    "test_every_linux_waiting_prefix_is_weighted_and_names_a_real_test",
    "test_every_quit_that_waits_out_its_deadline_runs_in_a_waiting_lane",
    "test_every_known_issue_names_a_test_or_message_that_still_exists",
    "test_windows_message_pump_rechecks_time_even_with_a_continuous_backlog",
    "test_macos_harnesses_have_distinct_objc_classes_and_relaunch_with_a_selector",
    "test_macos_app_builds_one_target_and_dispatches_each_case_in_its_own_process",
    "test_every_bin_an_integration_test_runs_is_one_the_stream_waits_for",
    "test_macos_scale_parts_match_the_parts_the_harness_knows",
    "test_windows_precomputed_selectors_match_inline_discovery_only_for_this_checkout_and_scope",
    "test_macos_precomputed_selectors_match_inline_discovery_only_for_this_checkout_and_scope",
    "test_every_read_on_every_platform_entry_names_macos_sources_that_still_exist",
    "test_no_rust_file_gpui_plan_calls_macos_only_builds_on_linux_or_windows",
    "test_fake_engine_adapters_scope_to_their_own_platform",
    "test_ardia_app_bin_is_gated_out_of_default_test_builds",
)


def run_repo_invariants():
    loader = unittest.defaultTestLoader
    module = sys.modules[__name__]
    wanted = set(REPO_INVARIANT_TESTS)
    selected = []
    for test_id in iter_test_ids(loader.loadTestsFromModule(module)):
        if test_id.rsplit(".", 1)[-1] in wanted:
            selected.append(test_id)
    found = {test_id.rsplit(".", 1)[-1] for test_id in selected}
    missing = sorted(wanted - found)
    if missing:
        raise SystemExit(f"missing repo-invariant tests: {missing}")
    if os.environ.get("GPUI_TESTS_SERIAL") == "1":
        suite = loader.loadTestsFromNames(selected, module)
        result = unittest.TextTestRunner(verbosity=1).run(suite)
        sys.exit(0 if result.wasSuccessful() else 1)
    run_parallel(selected)


if __name__ == "__main__":
    if sys.argv[1:] == ["--worker"]:
        run_worker()
    elif sys.argv[1:] == ["--repo-invariants"]:
        ensure_rust_toolchain()
        run_repo_invariants()
    else:
        ensure_rust_toolchain()
        if len(sys.argv) == 1 and os.environ.get("GPUI_TESTS_SERIAL") != "1":
            run_parallel()
        else:
            unittest.main()
