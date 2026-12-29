import functools
import importlib.util
from pathlib import Path
import json
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lib"))
import scratch_git  # noqa: E402, F401

spec = importlib.util.spec_from_file_location("gpui_plan", Path(__file__).with_name("plan.py"))
planner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(planner)
workspace_packages = functools.cache(planner.cargo_packages)
head_tree = functools.cache(functools.partial(planner.git_tree, "HEAD"))


@functools.cache
def head_modules(crate_dir):
    return planner.module_allowed_os("HEAD", crate_dir, head_tree())


class MacosLintTest(unittest.TestCase):
    def setUp(self):
        self.packages = {
            f"crates/{name}": {"name": name, "dependencies": []}
            for name in ("app", "engine", "hotpatch", "webkit", "ui")
        }
        self.packages["crates/app"]["dependencies"].append({"path": str(planner.ROOT / "crates/ui")})

    def test_only_warm_app_scopes_use_the_clippy_feature_unifier(self):
        packages = workspace_packages()
        full = planner.plan(packages, [], full=True)
        for platform, path, scoped, uses_unifier in (
            ("macos", "crates/webkit/src/lib.rs", "macos_lint_crates_csv", False),
            ("linux", "crates/app/src/lib.rs", "crates_csv", True),
            ("windows", "crates/app/src/windows/view.rs", "windows_lint_crates_csv", True),
        ):
            warm = f"warm_{platform}_lint_crates_csv"
            partial = planner.plan(packages, [path], land=True)
            self.assertIn("app", partial[scoped].split(","))
            expected_warm = partial[scoped] + ",test-features" if uses_unifier else partial["main_macos_lint_crates_csv"]
            self.assertEqual(partial[warm], expected_warm)
            self.assertEqual(full[warm], full[scoped])
            self.assertEqual(planner.plan(packages, [])[warm], "none")
        self.assertEqual(planner.warm_lint_crates_csv({"hotpatch"}, "all"), "all")
        self.assertEqual(planner.warm_lint_crates_csv({"app"}, "app,webkit", unify_with_test_features=False), "app,webkit")

    def test_planner_changes_run_only_the_planner_and_preserve_mixed_scopes(self):
        paths = ["scripts/ci/plan.py", "scripts/ci/plan.test.py", "scripts/ci/test-runner.test.py", "scripts/ci/known-issues.json"]
        for other in ([], ["crates/app/src/view_mac.rs"]):
            self.assertEqual(planner.plan(self.packages, paths + other), planner.plan(self.packages, other))
        for runtime in ("test-runner.py", "cache-times.py"):
            self.assertTrue(planner.plan(self.packages, [f"scripts/ci/{runtime}"])["full"])
        for extra in ([], ["crates/app/src/lib.rs"]):
            rustdoc = planner.plan(self.packages, ["scripts/ci/rustdoc.rs", *extra])
            self.assertFalse(rustdoc["full"])
            self.assertTrue(rustdoc["run_linux_portable"] and rustdoc["run_windows_tests"])
            self.assertFalse(rustdoc["run_macos"] or rustdoc["run_macos_lint"] or rustdoc["run_macos_bundle"])
            self.assertFalse(rustdoc["run_windows_lint"] or rustdoc["run_linux_os"])
            self.assertEqual(rustdoc["linux_crates_csv"].split(","), sorted(p["name"] for p in self.packages.values()))
            self.assertEqual(rustdoc["windows_test_crates_csv"].split(","), sorted(p["name"] for p in self.packages.values()))

    def test_proofs_and_markdown_do_not_trigger_macos_builds_or_visual_tests(self):
        for path in (
            "crates/ui/proofs/src/lib.rs",
            "crates/ui/proofs/Cargo.toml",
            "crates/ui/README.md",
            "crates/engine/proofs/Cargo.toml",
            "crates/engine/src/macos/README.md",
            "third_party/gpui/gpui/README.md",
        ):
            for land in (False, True):
                scope = planner.plan(self.packages, [path], land=land)
                self.assertFalse(scope["run_macos"], (path, land))
                self.assertFalse(scope["run_macos_lint"], (path, land))
                self.assertFalse(scope["macos_visual"], (path, land))
        mixed = planner.plan(self.packages, ["crates/app/src/view_mac.rs", "crates/ui/proofs/src/lib.rs"], land=True)
        self.assertTrue(mixed["run_macos"])
        self.assertFalse(mixed["macos_visual"])

    def test_every_rust_file_runs_the_lint_job_that_checks_its_format(self):
        for path in ("third_party/gpui/gpui_macos/proofs/first_responder.rs", "third_party/gpui/gpui_wgpu/src/wgpu_atlas.rs",
                     "crates/web-demo/src/lib.rs", "crates/ui/proofs/lib.rs", "scripts/ci/rustdoc.rs",
                     "scripts/format_probe.rs", "apps/site/probe.rs", "plugins/probe/src/lib.rs", "probe.rs"):
            for land in (False, True):
                self.assertTrue(planner.plan(self.packages, [path], land=land)["run_lint"], (path, land))
        for path in ("third_party/gpui/gpui_macos/proofs/first_responder.rs", "scripts/format_probe.rs", "apps/site/probe.rs"):
            scope = planner.plan(self.packages, [path], land=True)
            for flag in ("full", "run_linux_clippy", "run_linux_portable", "run_linux_os", "run_macos", "run_macos_lint",
                         "run_macos_bundle", "run_windows_lint", "run_windows_tests"):
                self.assertFalse(scope[flag], (path, flag))
        self.assertTrue(planner.plan(self.packages, ["crates/engine-ffi/src/lib.rs"], land=True)["run_lint"])
        for path in ("crates/mobile/src/lib.rs",
                     "plugins/pdf-viewer/engine/daemon/src/main.rs"):
            self.assertFalse(planner.plan(self.packages, [path], land=True)["run_lint"], path)

    def test_linux_draws_the_reference_images_for_every_shared_ui_change(self):
        for path in ("crates/ui/src/sidebar/mod.rs", "crates/theme/src/lib.rs", "crates/ui/tests/shots/golden.rs"):
            self.assertTrue(planner.plan(self.packages, [path])["linux_visual"], path)
        self.assertFalse(planner.plan(self.packages, ["crates/app/src/view_mac.rs"])["linux_visual"])

    def test_only_desktop_assets_select_macos_or_bundle(self):
        for path in ("apps/ios/View.swift", "apps/phone/View.mm", "apps/ios/App.xcassets/icon.png",
                     "mobile/shared/resources/file", "apps/site/icons/test.svg", "apps/ios/app.icns"):
            scope = planner.plan(self.packages, [path], land=True)
            self.assertFalse(scope["run_macos"] or scope["run_macos_bundle"], path)
        for path in ("engine/chromium/app.icns", "third_party/gpui/resources/file", "crates/app/icons/file",
                     "engine/chromium/src/components/resources/product_logo.png", "crates/app/swift/View.swift"):
            self.assertTrue(planner.plan(self.packages, [path], land=True)["run_macos_bundle"], path)

    def test_package_builds_ignore_test_and_mac_inputs_but_keep_production_sources(self):
        for platform in ("windows", "linux"):
            paths = ["crates/app-host/tests/fake_engine/main.rs", "crates/engine/src/tests.rs",
                     f"crates/engine/src/{platform}_tests.rs", "engine/linux/tests/test.py",
                     "crates/engine/src/macos/bridge.mm", "engine/Panel.swift", "engine/View.mm"]
            self.assertEqual(planner.package_cfg_candidates(platform, paths), [])
            self.assertFalse(planner.package_depth(platform, paths)["build"])
            self.assertTrue(planner.package_depth(platform, paths + ["crates/engine/src/lib.rs"])["build"])
            linux = ["engine/linux/src/view.cc"]
            self.assertFalse(planner.package_depth(platform, linux)["full"], platform)
            self.assertFalse(planner.package_depth(platform, linux)["build"], platform)

    def test_every_scripts_lib_helper_a_package_workflow_triggers_on_is_a_package_build_input(self):
        for platform in ("linux", "windows"):
            workflow = f".github/workflows/_os-{platform}.yml"
            _, build = planner.package_rules(platform)
            helpers = [path for path in build if path.startswith("scripts/lib/")]
            self.assertIn("scripts/lib/instance.mjs", helpers, platform)
            helpers.extend(re.findall(r"scripts/lib/[\w.-]+", (planner.ROOT / workflow).read_text()))
            classify = """import { plan } from './scripts/ci/plan.mjs';
console.log(JSON.stringify(process.argv.slice(2).map(path => plan([path])[process.argv[1]])));"""
            result = subprocess.check_output(["node", "--input-type=module", "-e", classify, platform, workflow, *helpers], cwd=planner.ROOT)
            self.assertEqual(json.loads(result), [True] * (len(helpers) + 1))
            for helper in helpers:
                self.assertTrue(planner.package_depth(platform, [helper])["build"], f"{platform}: {helper}")
        self.assertTrue(planner.package_depth("linux", ["scripts/lib/cargo-path.sh"])["build"])

    def test_engine_service_registration_is_a_shared_build_input(self):
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory) / "scripts/ci/plan.py"
            script.parent.mkdir(parents=True)
            script.write_bytes(Path(planner.__file__).read_bytes())
            subprocess.run(["git", "init", "-q"], cwd=directory, check=True)
            for path, macro in (
                ("engine/chromium/src/chrome/browser/ardia/service.mm", "AC_ENGINE_CALL(ac_service)"),
                ("engine/chromium/src/chrome/browser/ardia/service.cc", "AC_PROFILE_CALL(ac_profile_service)"),
                ("engine/core/src/ardia/core/args.cc", "AC_ARGS_CALL(ac_args_service)"),
            ):
                source = Path(directory) / path
                source.parent.mkdir(parents=True, exist_ok=True)
                for line in ("one", "two", macro):
                    source.write_text(line + "\n")
                    subprocess.run(["git", "add", "."], cwd=directory, check=True)
                    subprocess.run(["git", "-c", "user.name=test", "-c", "user.email=t@example.com",
                                    "commit", "--no-gpg-sign", "-qm", f"{path}:{line}"], cwd=directory, check=True)
                    if line != "one":
                        for platform in ("windows", "linux"):
                            depth = subprocess.check_output([sys.executable, "-IB", script, "--package", platform, "--base", "HEAD^"])
                            self.assertEqual(json.loads(depth)["full"], line.startswith("AC_"), (platform, path, line))
                            self.assertEqual(json.loads(depth)["build"], line.startswith("AC_"), (platform, path, line))

    def test_every_tracked_windows_suffix_rust_file_matches_its_crate_cfg_graph(self):
        tree = head_tree()
        tracked_windows_rs = sorted(
            path for path in tree
            if path.startswith(("crates/", "third_party/")) and path.endswith("_windows.rs")
        )
        self.assertIn("crates/engine/src/desktop/hidden_windows.rs", tracked_windows_rs)
        self.assertIn("crates/app/src/held_windows.rs", tracked_windows_rs)
        self.assertIn("crates/app/src/extension_windows.rs", tracked_windows_rs)
        self.assertIn("crates/fs/src/beneath_windows.rs", tracked_windows_rs)
        self.assertIn("crates/app/src/plugins/v3/host/process_windows.rs", tracked_windows_rs)
        allowed_by_crate = {}
        for path in tracked_windows_rs:
            crate_dir = planner.crate_dir_for(path, tree)
            if crate_dir not in allowed_by_crate:
                allowed_by_crate[crate_dir] = head_modules(crate_dir)
            allowed = allowed_by_crate[crate_dir].get(path, planner.ALL_OS)
            classified = planner.platform_path(path)
            if classified == "windows":
                self.assertEqual(allowed, frozenset({"windows"}), path)
            elif classified is None:
                self.assertNotEqual(allowed, frozenset({"windows"}), path)
        desktop_hidden = "crates/engine/src/desktop/hidden_windows.rs"
        self.assertIsNone(planner.platform_path(desktop_hidden))
        self.assertEqual(allowed_by_crate["crates/engine"][desktop_hidden], frozenset({"linux", "macos"}))
        changes = {desktop_hidden: {"linux", "macos"}}
        self.assertTrue(planner.package_depth("linux", [desktop_hidden], changes)["build"])
        self.assertFalse(planner.package_depth("windows", [desktop_hidden], changes)["build"])
        scope = planner.plan(workspace_packages(), [desktop_hidden], changes=changes)
        self.assertTrue(scope["run_linux_portable"] and scope["run_linux_os"])
        self.assertFalse(scope["run_windows_tests"] or scope["run_windows_lint"])

    def test_narrowed_package_triggers_drop_sole_cause_false_positives(self):
        for path in (
            ".github/actions/rust-env/action.yml",
            ".github/actions/rust-cache-save/action.yml",
            ".github/actions/rust-env/install-nextest/action.yml",
            "engine/chromium/src/chrome/browser/ardia/ac_downloads.cc",
            "engine/core/src/ardia/core/ac_tab.cc",
            "engine/patches/mac.patch",
        ):
            depth = planner.package_depth("linux", [path], push=False)
            self.assertFalse(depth["build"], f"linux: {path}")
            self.assertFalse(depth["full"], f"linux: {path}")
        self.assertFalse(planner.package_depth("linux", ["scripts/ci/test-runner.py"], push=False)["build"])
        self.assertTrue(planner.package_depth("linux", ["scripts/ci/test-runner.py"], push=True)["build"])
        for path in (
            ".github/actions/rust-env/install-nextest/action.yml",
            "engine/chromium/src/chrome/browser/ardia/ac_downloads.cc",
            "engine/core/src/ardia/core/ac_tab.cc",
            "engine/patches/mac.patch",
            "engine/windows/05-build.sh",
            "engine/windows/patches/sample.patch",
            "scripts/dev/film-windows.ps1",
            "scripts/build/windows/keep-in-front.ps1",
            "scripts/build/windows/second-display.ps1",
        ):
            depth = planner.package_depth("windows", [path], push=False)
            self.assertFalse(depth["build"], f"windows: {path}")
            self.assertFalse(depth["full"], f"windows: {path}")
        for path in (
            ".github/actions/rust-env/action.yml",
            ".github/actions/rust-env/windows-cache.sh",
            ".github/actions/rust-cache-save/action.yml",
            "engine/desktop/src/ardia/desktop/renderer/favicon_links.js",
        ):
            self.assertTrue(planner.package_depth("windows", [path], push=False)["build"], path)
        self.assertTrue(planner.package_depth("linux", ["engine/desktop/src/ardia/desktop/renderer/favicon_links.js"], push=False)["build"])
        for path in ("packaging/linux/arch/PKGBUILD", "packaging/linux/deb/postinst", "packaging/linux/rpm/post", "packaging/linux/flathub/zypak-bus-wait.patch"):
            depth = planner.package_depth("linux", [path], push=False)
            self.assertTrue(depth["full"] and depth["build"], path)
        linux_icon = planner.package_depth("linux", ["engine/chromium/src/chrome/app/theme/chromium/product_logo_256.png"], push=False)
        self.assertTrue(linux_icon["full"] and linux_icon["build"])
        self.assertFalse(planner.package_depth("windows", ["engine/chromium/src/chrome/app/theme/chromium/product_logo_256.png"], push=False)["build"])
        for path in (
            "engine/windows/prebuilt.json",
            "engine/windows/inputs/Ardia.ico",
            "scripts/build/windows/assemble.ps1",
        ):
            depth = planner.package_depth("windows", [path], push=False)
            self.assertTrue(depth["full"] and depth["build"], path)

    def test_full_scope_lints_only_native_clippy_crates(self):
        scope = planner.plan(workspace_packages(), [], full=True)
        self.assertTrue(scope["run_macos_lint"])
        self.assertEqual(scope["macos_lint_crates_csv"], "app,engine,hotpatch,webkit")

    def test_mixed_local_file_change_keeps_native_inventory_and_warm_features(self):
        packages = workspace_packages()
        portable = "crates/omnibox/src/local_file.rs"
        native = "crates/app/src/shared_folders/macos.rs"
        for land in (False, True):
            scope = planner.plan(packages, [portable, native], changes={native: {"macos"}}, land=land)
            self.assertTrue(scope["run_linux_portable"] and scope["run_macos"])
            self.assertFalse(scope["macos_all_tests"])
            self.assertEqual(scope["macos_lint_crates_csv"], "app")
            self.assertEqual(scope["warm_macos_lint_crates_csv"], scope["main_macos_lint_crates_csv"])
            self.assertNotIn("test-features", scope["warm_macos_lint_crates_csv"].split(","))
            unified = scope["macos_unify_crates_csv"].split(",")
            self.assertIn("app", unified)
            self.assertIn("gpui_macos", unified)
            self.assertNotIn("omnibox", unified)
            self.assertIn("omnibox", scope["linux_crates_csv"].split(","))
            self.assertEqual(scope["macos_crates_csv"].split(","), [
                "app", "browsing", "dev-dylib", "import-readers",
                "omnibox", "state", "sync", "ui", "webkit",
            ])

    def test_macos_inputs_follow_cfg_land_workspace_and_standalone_runs(self):
        native = "crates/app/src/view_mac.rs"
        engine = "crates/engine/src/lib.rs"
        for path in (engine, "crates/webkit/src/lib.rs", "crates/ui/src/lib.rs"):
            paths = [native, path]
            for changes, land, included in (({}, False, False), ({path: {"macos"}}, False, True),
                                            ({}, True, True), ({path: {"windows"}}, True, False)):
                scope = planner.plan(self.packages, paths, changes=changes, land=land)
                self.assertEqual(path.split("/")[1] in scope["macos_unify_crates_csv"].split(","), included)
                self.assertIn("app", scope["macos_unify_crates_csv"].split(","))
        for paths, full in (([native], False), ([native, engine], True), (["Cargo.toml"], False)):
            scope = planner.plan(self.packages, paths, full=full)
            self.assertFalse(scope["macos_all_tests"])
            self.assertIn("app", scope["macos_crates_csv"].split(","))
            if scope["full"]:
                self.assertEqual(scope["macos_crates_csv"].split(","), sorted(p["name"] for p in self.packages.values()))

    def test_macos_only_native_edits_stay_focused_without_running_portable_tests(self):
        packages = workspace_packages()
        for path in (
            "crates/engine/src/macos/ArdiaPiPController+Placement.mm",
            "crates/app/src/view_mac.rs",
            "crates/platform/src/macos/mod.rs",
        ):
            with self.subTest(path=path):
                scope = planner.plan(packages, [path])
                self.assertTrue(scope["run_macos"])
                self.assertFalse(scope["run_linux_portable"])
                self.assertFalse(scope["macos_all_tests"])

    def test_macos_only_builds_the_host_for_direct_stub_edits(self):
        packages = workspace_packages()
        stub = "crates/app-host/src/unsupported.rs"
        for paths in ([], ["crates/app/src/view_mac.rs"], ["crates/ui/src/lib.rs"],
                      ["third_party/gpui/gpui/src/lib.rs"], [stub], [stub, "crates/ui/src/lib.rs"]):
            with self.subTest(paths=paths):
                scope = planner.plan(packages, paths, full=not paths, land=True)
                self.assertTrue(scope["run_macos"])
                for key in ("macos_crates_csv", "macos_unify_crates_csv"):
                    names = scope[key].split(",")
                    self.assertEqual("app-host" in names, stub in paths)
                    if stub not in paths:
                        self.assertIn("app", names)

    def test_non_macos_scopes_keep_the_host_and_skip_the_dev_dylib(self):
        scope = planner.plan(workspace_packages(), [], full=True)
        self.assertIn("dev-dylib", scope["macos_crates_csv"].split(","))
        for key in ("linux_crates_csv", "linux_unify_crates_csv", "windows_test_crates_csv",
                    "windows_unify_crates_csv", "windows_lint_crates_csv", "crates_csv", "main_lint_crates_csv"):
            self.assertIn("app-host", scope[key].split(","), key)
            self.assertNotIn("dev-dylib", scope[key].split(","), key)

    def test_app_only_lint_can_reuse_the_main_package_set_without_expanding_tests(self):
        scope = planner.plan(self.packages, ["crates/app/src/view_mac.rs"])
        self.assertEqual(scope["macos_lint_crates_csv"], "app")
        self.assertEqual(scope["macos_crates_csv"], "app")
        self.assertEqual(scope["main_macos_lint_crates_csv"], "app,engine,hotpatch,webkit")
        self.assertEqual(scope["warm_macos_lint_crates_csv"], scope["main_macos_lint_crates_csv"])

    def test_warm_macos_lint_matches_main_cache_and_never_adds_test_features(self):
        packages = workspace_packages()
        for path in (
            "crates/app/src/view_mac.rs",
            "crates/webkit/src/lib.rs",
            "crates/engine/src/macos/view.mm",
            "crates/hotpatch/src/lib.rs",
        ):
            scope = planner.plan(packages, [path], changes={path: {"macos"}})
            self.assertTrue(scope["run_macos_lint"], path)
            self.assertEqual(scope["warm_macos_lint_crates_csv"], scope["main_macos_lint_crates_csv"], path)
            self.assertNotIn("test-features", scope["warm_macos_lint_crates_csv"].split(","), path)
        empty = planner.plan(packages, ["crates/omnibox/src/lib.rs"])
        self.assertEqual(empty["warm_macos_lint_crates_csv"], "none")

    def test_main_lint_scope_uses_only_current_workspace_members(self):
        del self.packages["crates/webkit"]
        for name in ("gpui", "gpui_macos", "mobile"):
            self.packages[f"crates/{name}"] = {"name": name, "dependencies": []}
        scope = planner.plan(self.packages, ["crates/engine/src/macos/view.mm"])
        self.assertEqual(scope["main_macos_lint_crates_csv"], "app,engine,hotpatch")
        self.assertEqual(scope["main_lint_crates_csv"], "app,engine,hotpatch,ui")

    def test_lint_follows_native_selection_including_reverse_dependencies(self):
        for paths, land, expected in (
            (["crates/engine/src/macos/view.mm"], False, "engine"),
            (["crates/ui/src/window_mac.rs"], False, "app"),
            (["crates/engine/src/lib.rs"], False, "none"),
            (["crates/engine/src/lib.rs"], True, "engine"),
            (["crates/engine/src/windows/view.rs"], True, "none"),
            ([], False, "none"),
        ):
            with self.subTest(paths=paths, land=land):
                scope = planner.plan(self.packages, paths, land=land)
                self.assertEqual(scope["macos_lint_crates_csv"], expected)
                self.assertEqual(scope["run_macos_lint"], expected != "none")

    def test_macos_dispatcher_and_cases_only_select_the_native_app(self):
        for name in ("main.rs", "native_popover_size.rs", "webkit_native.rs"):
            scope = planner.plan(self.packages, [f"crates/app/tests/macos_harnesses/{name}"])
            self.assertTrue(scope["run_macos"])
            self.assertEqual(scope["macos_crates_csv"], "app")
            self.assertFalse(scope["run_linux_portable"] or scope["run_linux_os"])
            self.assertFalse(scope["run_windows_lint"] or scope["run_windows_tests"])

    def test_the_published_engine_is_driven_only_when_an_end_of_its_channel_changes(self):
        packages = workspace_packages()
        for path in (
            "crates/engine-ipc/src/process/windows/pipes.rs", "crates/engine-ipc/tests/real_engine.rs",
            "crates/engine/src/out_of_process.rs", "crates/platform/src/process/unix.rs",
            "engine/chromium/src/chrome/browser/ardia/ac_ipc_host.cc", ".github/workflows/gpui.yml",
        ):
            self.assertTrue(planner.plan(packages, [path])["run_engine_smoke"], path)
        for path in ("crates/ui/src/lib.rs", "crates/platform/src/window.rs", "crates/engine-ipc/README.md", "README.md"):
            self.assertFalse(planner.plan(packages, [path])["run_engine_smoke"], path)
        self.assertTrue(planner.plan(packages, [], full=True)["run_engine_smoke"])

    def test_native_tests_can_run_without_clippy(self):
        del self.packages["crates/app"]
        scope = planner.plan(self.packages, ["crates/ui/src/window_mac.rs"])
        self.assertTrue(scope["run_macos"])
        self.assertFalse(scope["run_macos_lint"])
        self.assertEqual(scope["macos_lint_crates_csv"], "none")

    def test_non_gpui_paths_never_leak_into_shared_or_fallback_builds(self):
        packages = workspace_packages()
        non_gpui = [
            "engine/prebuilt/prebuilt-engines-mac.tsv",
            "engine/prebuilt/linux-x64.tsv",
            "engine/prebuilt/prebuilt-engines-windows.tsv",
            "README.md",
            "spec/dia-spec.md",
            ".agents/guides/desktop.md",
            "apps/ios/Ardia/App.swift",
            "apps/site/src/pages/index.astro",
            "scripts/build/windows/make-installer.ps1",
            "engine/windows/accepted-patches.txt",
            "scripts/build/linux/build.sh",
            "scripts/ci/metal-inputs.test.py",
        ]
        empty = planner.plan(packages, non_gpui)
        self.assertFalse(empty["full"])
        for flag in ("run_lint", "run_linux_clippy", "run_linux_portable", "run_linux_os",
                     "run_macos", "run_macos_lint", "run_macos_bundle", "run_windows_lint", "run_windows_tests"):
            self.assertFalse(empty[flag], flag)
        self.assertEqual(empty["crates"], [])
        self.assertEqual(empty["windows_tests"], "none")

        mac_plus_docs = planner.plan(packages, ["crates/app/src/view_mac.rs", "README.md", "apps/ios/Ardia/App.swift"])
        self.assertTrue(mac_plus_docs["run_macos"] and mac_plus_docs["run_macos_lint"] and mac_plus_docs["run_lint"])
        self.assertFalse(mac_plus_docs["run_linux_portable"] or mac_plus_docs["run_linux_clippy"] or mac_plus_docs["run_windows_tests"])
        self.assertEqual(mac_plus_docs["crates"], ["app", "app-host"])

        win_plus_docs = planner.plan(packages, ["crates/app/src/windows/view.rs", "README.md", "spec/dia-spec.md"])
        self.assertTrue(win_plus_docs["run_windows_tests"] and win_plus_docs["run_windows_lint"] and win_plus_docs["run_lint"])
        self.assertFalse(win_plus_docs["run_linux_portable"] or win_plus_docs["run_linux_clippy"] or win_plus_docs["run_macos"])

    def test_lint_and_windows_action_files_do_not_trigger_full_three_os_builds(self):
        packages = workspace_packages()
        for path in ("rustfmt.toml", "tools/lint-rules/sample.yml", ".config/sgconfig.yml",
                     "tools/checks/lint-patterns.sh", "tools/checks/lint-render-reach.mjs"):
            scope = planner.plan(packages, [path])
            self.assertFalse(scope["full"], path)
            self.assertTrue(scope["run_lint"], path)
            self.assertFalse(scope["run_linux_clippy"], path)
            for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_lint",
                         "run_macos_bundle", "run_windows_lint", "run_windows_tests"):
                self.assertFalse(scope[flag], (path, flag))

        clippy = planner.plan(packages, ["clippy.toml"])
        self.assertFalse(clippy["full"])
        self.assertTrue(clippy["run_lint"] and clippy["run_linux_clippy"])
        self.assertTrue(clippy["run_macos_lint"] and clippy["run_windows_lint"])
        self.assertEqual(clippy["crates_csv"], clippy["main_lint_crates_csv"])
        self.assertEqual(clippy["macos_lint_crates_csv"], clippy["main_macos_lint_crates_csv"])
        self.assertEqual(clippy["windows_lint_crates_csv"], clippy["main_lint_crates_csv"])
        for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_bundle", "run_windows_tests"):
            self.assertFalse(clippy[flag], flag)

        for path in ("rustfmt.toml", "tools/lint-rules/sample.yml", ".config/sgconfig.yml",
                     "tools/checks/lint-patterns.sh", "tools/checks/lint-render-reach.mjs"):
            pushed = planner.plan(packages, [path], land=True)
            self.assertFalse(pushed["full"], path)
            self.assertTrue(pushed["run_lint"], path)
            self.assertFalse(pushed["run_linux_clippy"], path)
            for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_lint",
                         "run_macos_bundle", "run_windows_lint", "run_windows_tests"):
                self.assertFalse(pushed[flag], (path, flag))

        pushed_clippy = planner.plan(packages, ["clippy.toml"], land=True)
        self.assertFalse(pushed_clippy["full"])
        self.assertTrue(pushed_clippy["run_lint"] and pushed_clippy["run_linux_clippy"])
        self.assertTrue(pushed_clippy["run_macos_lint"] and pushed_clippy["run_windows_lint"])
        for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_bundle", "run_windows_tests"):
            self.assertFalse(pushed_clippy[flag], flag)

        for path in ("scripts/check.sh", "scripts/lib/runtime-shaders.sh"):
            pr_checks = planner.plan(packages, [path])
            self.assertFalse(pr_checks["full"], path)
            self.assertTrue(pr_checks["run_lint"] and pr_checks["run_linux_clippy"] and pr_checks["run_macos_lint"], path)
            self.assertEqual(pr_checks["crates_csv"], pr_checks["main_lint_crates_csv"], path)
            self.assertEqual(pr_checks["macos_lint_crates_csv"], pr_checks["main_macos_lint_crates_csv"], path)
            for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_bundle",
                         "run_windows_lint", "run_windows_tests"):
                self.assertFalse(pr_checks[flag], (path, flag))

            land_checks = planner.plan(packages, [path], land=True)
            self.assertFalse(land_checks["full"], path)
            self.assertTrue(
                land_checks["run_lint"] and land_checks["run_linux_clippy"]
                and land_checks["run_macos_lint"] and land_checks["run_macos_bundle"],
                path,
            )
            for flag in ("run_linux_portable", "run_linux_os", "run_macos",
                         "run_windows_lint", "run_windows_tests"):
                self.assertFalse(land_checks[flag], (path, flag))

        mixed_checks = planner.plan(packages, ["scripts/check.sh", "crates/state/src/lib.rs"])
        self.assertFalse(mixed_checks["full"])
        self.assertTrue(
            mixed_checks["run_lint"] and mixed_checks["run_linux_clippy"]
            and mixed_checks["run_linux_portable"] and mixed_checks["run_macos_lint"],
        )
        self.assertEqual(mixed_checks["crates_csv"], mixed_checks["main_lint_crates_csv"])
        self.assertEqual(mixed_checks["macos_lint_crates_csv"], mixed_checks["main_macos_lint_crates_csv"])
        self.assertIn("state", mixed_checks["linux_crates_csv"].split(","))
        for flag in ("run_linux_os", "run_macos", "run_macos_bundle", "run_windows_lint", "run_windows_tests"):
            self.assertFalse(mixed_checks[flag], flag)

        for path in (
            "scripts/build/macos.test.mjs",
            "scripts/build/macos-engine-fallback.test.mjs",
            "scripts/release/archive.sh",
            "scripts/release/archive.test.mjs",
            "scripts/release/premain-dylibs.test.mjs",
            "scripts/release/macos-smoke.test.mjs",
            "scripts/release/gpui-update-carryover.test.mjs",
            "scripts/ci/linux-fixture-scope.mjs",
            "scripts/ci/linux-fixture-scope.test.mjs",
            ".github/workflows/agent-check.yml",
            "scripts/ci/film-tools.sh",
        ):
            self.assertFalse(planner.is_gpui_input(packages, path), path)
            unrelated = planner.plan(packages, [path], land=True)
            for flag in ("run_lint", "run_linux_clippy", "run_linux_portable", "run_linux_os",
                         "run_macos", "run_macos_lint", "run_macos_bundle",
                         "run_windows_lint", "run_windows_tests"):
                self.assertFalse(unrelated[flag], (path, flag))

        premain_pr = planner.plan(packages, ["scripts/release/premain-dylibs.mjs"])
        for flag in ("run_lint", "run_linux_clippy", "run_linux_portable", "run_linux_os",
                     "run_macos", "run_macos_lint", "run_macos_bundle",
                     "run_windows_lint", "run_windows_tests"):
            self.assertFalse(premain_pr[flag], flag)

        premain = planner.plan(packages, ["scripts/release/premain-dylibs.mjs"], land=True)
        self.assertTrue(premain["run_macos_bundle"])
        for flag in ("run_lint", "run_linux_clippy", "run_linux_portable", "run_linux_os",
                     "run_macos", "run_macos_lint", "run_windows_lint", "run_windows_tests"):
            self.assertFalse(premain[flag], flag)

        for helper in ("scripts/lib/current-copy.sh", "scripts/lib/rust-format.sh", "scripts/dev/agent/deadline"):
            helper_pr = planner.plan(packages, [helper])
            self.assertTrue(helper_pr["run_lint"] and helper_pr["run_linux_clippy"] and helper_pr["run_macos_lint"])
            for flag in ("run_linux_portable", "run_linux_os", "run_macos", "run_macos_bundle",
                         "run_windows_lint", "run_windows_tests"):
                self.assertFalse(helper_pr[flag], (helper, flag))
            helper_land = planner.plan(packages, [helper], land=True)
            self.assertTrue(helper_land["run_macos_bundle"], helper)
            for flag in ("run_linux_portable", "run_linux_os", "run_macos",
                         "run_windows_lint", "run_windows_tests"):
                self.assertFalse(helper_land[flag], (helper, flag))

        node24 = planner.plan(packages, ["scripts/ci/linux-node24.sh"])
        self.assertTrue(node24["run_linux_portable"] and node24["run_linux_os"])
        for flag in ("run_macos", "run_macos_lint", "run_macos_bundle", "run_windows_lint", "run_windows_tests"):
            self.assertFalse(node24[flag], flag)

        non_mac_with_rule = planner.plan(
            packages,
            ["crates/app/src/hosted_desktop/mod.rs", "tools/lint-rules/rules/drain-without-watchdog.yml"],
            changes={"crates/app/src/hosted_desktop/mod.rs": {"linux", "windows"}},
            land=True,
        )
        self.assertFalse(non_mac_with_rule["full"])
        self.assertTrue(non_mac_with_rule["run_lint"] and non_mac_with_rule["run_linux_portable"] and non_mac_with_rule["run_linux_os"])
        self.assertTrue(non_mac_with_rule["run_windows_lint"] and non_mac_with_rule["run_windows_tests"])
        for flag in ("run_macos", "run_macos_lint", "run_macos_bundle", "macos_attached", "macos_visual"):
            self.assertFalse(non_mac_with_rule[flag], flag)

        import io
        import json
        import os
        from contextlib import redirect_stdout
        from unittest.mock import patch

        buf = io.StringIO()
        with patch.object(planner, "base_commit_exists", return_value=True), \
                patch.object(planner, "cargo_packages", return_value=packages), \
                patch.object(planner.subprocess, "check_output", return_value=b"tools/lint-rules/rules/sample.yml\0"), \
                patch.object(planner, "code_analysis", return_value=({}, {}, {})), \
                patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push"}, clear=False), \
                patch.object(sys, "argv", ["plan.py", "--base", "deadbeef", "--land", "--push"]), \
                redirect_stdout(buf):
            planner.main()
        pushed_cli = json.loads(buf.getvalue())
        self.assertFalse(pushed_cli["full"])
        self.assertTrue(pushed_cli["run_lint"])
        self.assertFalse(pushed_cli["run_macos"] or pushed_cli["run_windows_tests"] or pushed_cli["run_linux_portable"])

        for path in (".github/actions/rust-env/windows/zstd", ".github/actions/rust-env/windows-cache.sh",
                     ".github/actions/rust-cache-save/windows/zstd"):
            scope = planner.plan(packages, [path])
            self.assertFalse(scope["full"], path)
            self.assertTrue(scope["run_windows_tests"] and scope["run_windows_lint"], path)
            self.assertFalse(scope["run_linux_portable"] or scope["run_macos"], path)

    def test_package_ignored_and_linux_ardiacore_narrowing(self):
        for path in ("crates/engine/README.md", "crates/engine/proofs/src/lib.rs",
                     "scripts/build/linux/smoke-webui.test.mjs", "scripts/build/windows/check.test.ps1",
                     "scripts/build/linux/test_package.py", "test_top.py"):
            for platform in ("linux", "windows"):
                self.assertFalse(planner.package_depth(platform, [path])["build"], (platform, path))
        for path in ("engine/prebuilt/prebuilt-engines-mac.tsv", "engine/prebuilt/prebuilt-engines-windows.tsv",
                     "engine/README.md"):
            self.assertFalse(planner.package_depth("linux", [path])["build"], path)
        for path in ("engine/prebuilt/linux-x64.tsv",
                     "engine/prebuilt/linux-arm64.tsv",
                     "engine/scripts/fetch-engine.sh"):
            self.assertTrue(planner.package_depth("linux", [path])["build"], path)


    def test_single_os_module_files_stay_isolated_from_other_platforms(self):
        packages = workspace_packages()
        mac_file = "crates/app/src/folder_watch/macos.rs"
        win_file = "crates/app/src/folder_watch/windows.rs"
        win_ui = "crates/ui/src/platform/windows.rs"
        mac_scope = planner.plan(
            packages, [mac_file], changes={mac_file: {"macos"}}, file_only={mac_file: "macos"},
        )
        self.assertTrue(mac_scope["run_macos"])
        self.assertFalse(mac_scope["run_linux_portable"] or mac_scope["run_linux_clippy"] or mac_scope["run_linux_os"])
        self.assertFalse(mac_scope["run_windows_tests"] or mac_scope["run_windows_lint"])
        self.assertFalse(mac_scope["macos_all_tests"])

        win_scope = planner.plan(
            packages, [win_file], changes={win_file: {"windows"}}, file_only={win_file: "windows"},
        )
        self.assertTrue(win_scope["run_windows_tests"] and win_scope["run_windows_lint"])
        self.assertFalse(win_scope["run_linux_portable"] or win_scope["run_linux_clippy"] or win_scope["run_macos"])

        mixed = planner.plan(
            packages,
            [win_ui, "crates/app/src/view_mac.rs"],
            changes={win_ui: {"windows"}},
            file_only={win_ui: "windows"},
        )
        self.assertTrue(mixed["run_macos"] and mixed["run_windows_tests"])
        self.assertFalse(mixed["run_linux_portable"])
        self.assertFalse(mixed["macos_visual"])
        self.assertEqual(mixed["macos_crates_csv"], "app")

    def test_code_analysis_promotes_only_strict_single_os_modules(self):
        import subprocess
        import tempfile
        from pathlib import Path
        from unittest.mock import patch

        with tempfile.TemporaryDirectory() as td:
            repo = Path(td)
            git = lambda *args: subprocess.check_output(["git", "-c", "commit.gpgsign=false", *args], cwd=repo, text=True).strip()
            git("init", "-q")
            git("config", "user.email", "ci@example.com")
            git("config", "user.name", "CI")
            (repo / "crates/demo/src").mkdir(parents=True)
            (repo / "crates/demo/Cargo.toml").write_text('[package]\nname = "demo"\nversion = "0.1.0"\n')
            (repo / "crates/demo/src/lib.rs").write_text(
                '#[cfg(target_os = "macos")]\nmod macos;\n'
                '#[cfg(any(target_os = "macos", test))]\nmod shared_test;\n'
                '#[cfg(unix)]\nmod unix_only;\n'
                'mod moved;\n'
                'mod nested_inner;\n'
                'mod leading_inner;\n'
            )
            for name in ("macos.rs", "shared_test.rs", "unix_only.rs", "moved.rs"):
                (repo / "crates/demo/src" / name).write_text("pub fn v() -> u8 { 1 }\n")
            (repo / "crates/demo/src/nested_inner.rs").write_text(
                'pub fn portable() -> u8 { 1 }\nmod native {\n    #![cfg(target_os = "macos")]\n}\n'
            )
            (repo / "crates/demo/src/leading_inner.rs").write_text(
                '#![allow(dead_code)]\n#![cfg(target_os = "macos")]\npub fn v() -> u8 { 1 }\n'
            )
            git("add", ".")
            git("commit", "-q", "-m", "base")
            base = git("rev-parse", "HEAD")

            (repo / "crates/demo/src/lib.rs").write_text(
                '#[cfg(target_os = "macos")]\nmod macos;\n'
                '#[cfg(any(target_os = "macos", test))]\nmod shared_test;\n'
                '#[cfg(unix)]\nmod unix_only;\n'
                '#[cfg(target_os = "macos")]\nmod moved;\n'
                'mod nested_inner;\n'
                'mod leading_inner;\n'
            )
            for name in ("macos.rs", "shared_test.rs", "unix_only.rs", "moved.rs"):
                (repo / "crates/demo/src" / name).write_text("pub fn v() -> u8 { 2 }\n")
            (repo / "crates/demo/src/nested_inner.rs").write_text(
                'pub fn portable() -> u8 { 2 }\nmod native {\n    #![cfg(target_os = "macos")]\n}\n'
            )
            (repo / "crates/demo/src/leading_inner.rs").write_text(
                '#![allow(dead_code)]\n#![cfg(target_os = "macos")]\npub fn v() -> u8 { 2 }\n'
            )
            git("add", ".")
            git("commit", "-q", "-m", "head")

            paths = [
                f"crates/demo/src/{name}"
                for name in ("macos.rs", "shared_test.rs", "unix_only.rs", "moved.rs", "nested_inner.rs", "leading_inner.rs")
            ]
            with patch.object(planner, "ROOT", repo):
                changes, file_only, test_builds = planner.code_analysis(base, paths)
            self.assertEqual(
                file_only,
                {"crates/demo/src/macos.rs": "macos", "crates/demo/src/leading_inner.rs": "macos"},
            )
            self.assertEqual(changes["crates/demo/src/macos.rs"], {"macos"})
            self.assertEqual(changes["crates/demo/src/unix_only.rs"], {"linux", "macos"})
            self.assertNotIn("crates/demo/src/nested_inner.rs", changes)
            self.assertEqual(test_builds, {"crates/demo/src/shared_test.rs": {"linux", "windows"}})

    def commit_files(self, repo, files):
        for path, text in files.items():
            (repo / path).parent.mkdir(parents=True, exist_ok=True)
            (repo / path).write_text(text, encoding="utf-8")
        git = ["git", "-c", "commit.gpgsign=false", "-c", "user.name=CI", "-c", "user.email=ci@example.com"]
        if not (repo / ".git").exists():
            subprocess.run([*git, "init", "-q"], cwd=repo, check=True)
        subprocess.run([*git, "add", "-A"], cwd=repo, check=True)
        subprocess.run([*git, "commit", "-qm", "files"], cwd=repo, check=True)

    def test_one_diff_of_many_files_finds_the_same_hunks_as_one_diff_each(self):
        names = ["src/a.rs", "src/b b/a.rs", "src/caf\u00e9.rs", "src/quote\"d.rs", "src/gone.rs", "src/same.rs", "src/new.rs"]
        with tempfile.TemporaryDirectory() as directory, patch.object(planner, "ROOT", Path(directory)):
            repo = Path(directory)
            self.commit_files(repo, {name: "one\ntwo\nthree\n" for name in names[:-1]})
            (repo / "src/gone.rs").unlink()
            self.commit_files(repo, {
                **{name: "one\ndiff --git a/src/same.rs b/src/same.rs\nthree\n@@ -9 +9 @@\n" for name in names[:4]}, "src/new.rs": "new\n",
            })
            each = {name: planner.diff_hunks("HEAD^", [name])[name] for name in names}
            for size in (2, 200):
                with patch.object(planner, "DIFF_BATCH", size):
                    self.assertEqual(planner.diff_hunks("HEAD^", names), each)
            edited = [("2", "", "2", ""), ("3", "0", "4", "")]
            self.assertEqual(each, {
                **dict.fromkeys(names[:4], edited), "src/gone.rs": [("1", "3", "0", "0")], "src/same.rs": [], "src/new.rs": [("0", "0", "1", "")],
            })

    def test_editing_a_file_lints_it_on_every_os_that_compiles_it_only_for_tests(self):
        packages = workspace_packages()
        tree = {path: oid for path, oid in head_tree().items()
                if path.startswith("crates/") and path.endswith((".rs", "/Cargo.toml"))}
        blobs = planner.read_blobs(tree.values())
        files = {path: blobs[oid] for path, oid in tree.items()}
        builds = {}
        for crate_dir in sorted(crate for crate in packages if f"{crate}/Cargo.toml" in tree and packages[crate]["name"] not in planner.MOBILE_ONLY):
            contents = {path: files[path] for path in planner.crate_sources(crate_dir, tree)}
            builds.update(planner.module_reached_builds("HEAD", crate_dir, tree, contents=contents))
        updater = {path for path in builds if planner.matches(path, planner.LINTED_ON_EVERY_BUILD)}
        test_only = {
            path for path, reached in builds.items()
            if {os_name for os_name, test in reached if test and (os_name, False) not in reached}
        }
        self.assertIn("crates/app/src/updater/desktop/lifecycle_tests.rs", test_only)
        self.assertIn(frozenset((os_name, True) for os_name in planner.ALL_OS), {builds[path] for path in test_only - updater})
        broke_main = {"crates/app/src/updater/desktop/mod.rs", "crates/app/src/updater_progress/desktop.rs"}
        self.assertLessEqual(broke_main, updater & test_only)
        edited = sorted(updater | test_only)
        crates = {planner.crate_dir_for(path, tree) for path in edited}
        with tempfile.TemporaryDirectory() as directory, patch.object(planner, "ROOT", Path(directory)):
            self.commit_files(Path(directory), {path: text for path, text in files.items() if planner.crate_dir_for(path, tree) in crates})
            self.commit_files(Path(directory), {path: files[path] + "\n" for path in edited})
            changes, file_only, test_builds = planner.code_analysis("HEAD^", edited)

        def scope(*paths, land=False):
            return planner.plan(packages, list(paths), changes=changes, file_only=file_only, test_builds=test_builds, land=land)

        for path in edited:
            compiled = planner.build_platforms(builds[path])
            crate = packages[planner.crate_dir_for(path, tree)]["name"]
            with self.subTest(path=path):
                planned = scope(path)
                if "macos" not in compiled:
                    self.assertFalse(planned["run_macos_lint"])
                elif crate in planner.MACOS_CLIPPY_CRATES:
                    self.assertIn(crate, planned["macos_lint_crates_csv"].split(","))
                self.assertEqual(planned["run_windows_lint"], "windows" in compiled)
                if "windows" in compiled:
                    self.assertIn(crate, planned["windows_lint_crates_csv"].split(","))
        windows_backend = "crates/app/src/updater/desktop/windows.rs"
        self.assertFalse(scope(windows_backend, "crates/app/src/linux_update_kind.rs")["run_macos_lint"])
        for path in broke_main:
            pull_request = scope(windows_backend, "crates/app/src/linux_update_kind.rs", path)
            self.assertIn("app", pull_request["macos_lint_crates_csv"].split(","), path)
            self.assertTrue(scope(path, land=True)["run_macos"], path)

    def test_editing_an_item_other_systems_compile_only_for_tests_lints_it_there(self):
        source = "crates/app/src"
        lib = (
            '#[cfg(windows)]\nmod native;\n'
            '#[cfg(any(windows, test))]\nfn shared() -> u8 { 1 }\n'
            '#[cfg(windows)]\nfn alone() -> u8 { 2 }\n'
            '#[cfg(test)]\nmod inline { fn portable() -> u8 { 4 } }\n'
        )
        native = '#[cfg(any(windows, test))]\nfn shared() -> u8 { 1 }\n'
        for path, before, after, shipped, expected in (
            ("lib.rs", "{ 1 }", "{ 3 }", {"windows"}, {"linux", "macos"}),
            ("lib.rs", "{ 2 }", "{ 3 }", {"windows"}, set()),
            ("lib.rs", "{ 4 }", "{ 3 }", set(), set()),
            ("native.rs", "{ 1 }", "{ 3 }", {"windows"}, set()),
        ):
            files = {f"{source}/lib.rs": lib, f"{source}/native.rs": native, "crates/app/Cargo.toml": '[package]\nname = "app"\n'}
            edited = f"{source}/{path}"
            with self.subTest(path=path, before=before), tempfile.TemporaryDirectory() as directory:
                with patch.object(planner, "ROOT", Path(directory)):
                    self.commit_files(Path(directory), files)
                    self.commit_files(Path(directory), {edited: files[edited].replace(before, after)})
                    changes, file_only, test_builds = planner.code_analysis("HEAD^", [edited])
                self.assertEqual(changes.get(edited, set()), shipped)
                self.assertEqual(test_builds.get(edited, set()), expected)
                planned = planner.plan(self.packages, [edited], changes=changes, file_only=file_only, test_builds=test_builds)
                self.assertEqual(planned["macos_lint_crates_csv"], "app" if expected else "none")
                self.assertEqual(planned["run_windows_lint"], bool(shipped))

    def test_the_shared_private_window_commands_keep_their_windows_checks_and_gain_the_mac_tests(self):
        private = "crates/app/src/control_ops/windows/private.rs"
        packages = workspace_packages()
        self.assertIsNone(planner.platform_path(private))
        self.assertEqual(planner.package_cfg_candidates("windows", [private]), [private])
        self.assertEqual(planner.package_depth("windows", [private]), {"full": False, "build": True})
        for land in (False, True):
            scope = planner.plan(packages, [private], land=land)
            self.assertTrue(scope["run_linux_portable"] and scope["run_windows_lint"] and scope["run_windows_tests"])
            for key in ("windows_lint_crates_csv", "windows_test_crates_csv"):
                self.assertIn("app", scope[key].split(","), key)
            self.assertEqual(scope["run_macos"], land)
        self.assertIn("app", scope["macos_crates_csv"].split(","))

    def test_paths_named_after_one_os_are_compiled_by_no_other(self):
        tree = head_tree()
        named = [path for path in tree if path.startswith("crates/") and "/src/" in path and path.endswith(".rs") and planner.platform_path(path)]
        reached = {}
        for crate_dir in {planner.crate_dir_for(path, tree) for path in named}:
            reached.update(head_modules(crate_dir))
        for path in named:
            self.assertLessEqual(reached.get(path, frozenset()), {planner.platform_path(path)}, path)

    def test_sources_another_crate_includes_start_the_jobs_that_compile_them(self):
        tree = head_tree()
        packages = workspace_packages()
        sources = [
            path for path in tree
            if path.startswith(("crates/", "third_party/")) and path.endswith(".rs") and "/proofs/" not in path
        ]
        blobs = planner.read_blobs(tree[path] for path in sources)
        jobs = {
            "linux": ("run_linux_portable", "linux_crates_csv"),
            "macos": ("run_macos", "macos_crates_csv"),
            "windows": ("run_windows_tests", "windows_test_crates_csv"),
        }
        shared = set()
        for path in sources:
            owner = planner.crate_dir_for(path, tree)
            for included in re.findall(r'(?:#\[(?:cfg_attr\([^\]]*,\s*)?path\s*=|\binclude(?:_str|_bytes)?!\s*\()\s*"([^"]+)"', blobs[tree[path]]):
                target = planner.os.path.normpath(f"{Path(path).parent.as_posix()}/{included}")
                if target not in tree or planner.crate_dir_for(target, tree) == owner:
                    continue
                shared.add((path, target))
                platform = planner.platform_path(path)
                with self.subTest(source=path, includes=target):
                    if target.endswith(".rs"):
                        self.assertIn(planner.platform_path(target), (None, platform))
                    platform = platform or planner.platform_path(target)
                    if platform:
                        runs, crates = jobs[platform]
                        plan = planner.plan(packages, [target], land=True)
                        self.assertTrue(plan[runs])
                        self.assertIn(packages[owner]["name"], plan[crates].split(","))
                    if platform == "macos" and target.startswith("crates/"):
                        self.assertTrue(planner.plan(packages, [target])["run_macos_lint"])
        included = {target for _, target in shared}
        self.assertIn("crates/engine/proofs/occlusion.rs", included)
        self.assertIn("third_party/gpui/gpui/src/fast/rounded_clip_fixtures.rs", included)


if __name__ == "__main__":
    unittest.main()
